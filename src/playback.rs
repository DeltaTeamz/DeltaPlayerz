use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};

use windows::core::Result;
use windows::Win32::Foundation::{
    CloseHandle, HANDLE, HWND, LPARAM, WAIT_EVENT, WAIT_OBJECT_0, WPARAM,
};
use windows::Win32::Media::MediaFoundation::{MFShutdown, MFStartup, MFSTARTUP_LITE, MF_VERSION};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
use windows::Win32::System::Threading::{
    CreateEventW, SetEvent, WaitForMultipleObjects, INFINITE,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::audio::{handle_from_raw, AudioOutput};
use crate::decoder::Decoder;
use crate::metadata;
use crate::state::{Command, PlaybackStatus, SharedView, View, WM_APP_STATUS};

/// Owns the audio thread and the channel to it.
pub struct Worker {
    pub sender: Sender<Command>,
    wake: HANDLE,
    join: Option<JoinHandle<()>>,
}

impl Worker {
    pub fn wake_raw(&self) -> isize {
        self.wake.0 as isize
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.sender.send(Command::Quit);
        unsafe {
            let _ = SetEvent(self.wake);
        }
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
        unsafe {
            let _ = CloseHandle(self.wake);
        }
    }
}

pub fn spawn(hwnd: HWND, view: SharedView, volume: f32, muted: bool, output_device: String) -> Worker {
    let (sender, receiver) = mpsc::channel();
    let wake = unsafe { CreateEventW(None, false, false, None) }.expect("wake event");
    let wake_raw = wake.0 as isize;
    let hwnd_raw = hwnd.0 as isize;

    let join = thread::Builder::new()
        .name("audio".into())
        .spawn(move || unsafe {
            audio_thread(receiver, wake_raw, hwnd_raw, view, volume, muted, output_device);
        })
        .expect("audio thread");

    Worker {
        sender,
        wake,
        join: Some(join),
    }
}

unsafe fn set_status(view: &SharedView, hwnd: HWND, update: impl FnOnce(&mut View)) {
    {
        let mut v = view.lock().unwrap_or_else(|e| e.into_inner());
        update(&mut v);
    }
    let _ = PostMessageW(hwnd, WM_APP_STATUS, WPARAM(0), LPARAM(0));
}

/// One opened file: decoder plus audio output plus leftover PCM bytes.
struct Player {
    decoder: Decoder,
    audio: AudioOutput,
    pending: Vec<u8>,
    pos: usize,
    eof: bool,
    /// Timeline position (in frames) where the current audio stream started.
    base_frames: u64,
    /// Frames written to the current audio stream.
    written_frames: u64,
}

impl Player {
    unsafe fn open(path: &Path, device_id: Option<&str>) -> Result<Self> {
        let decoder = Decoder::open(path)?;
        let audio = AudioOutput::start(&decoder.wave_format(), device_id)?;
        Ok(Self {
            decoder,
            audio,
            pending: Vec::with_capacity(16 * 1024),
            pos: 0,
            eof: false,
            base_frames: 0,
            written_frames: 0,
        })
    }

    fn sample_rate(&self) -> u64 {
        self.decoder.format.sample_rate.max(1) as u64
    }

    /// Current playback position in milliseconds, from the frames the device
    /// has consumed (written frames minus frames still in the buffer).
    unsafe fn position_ms(&self) -> u64 {
        let padding = self.audio.padding().unwrap_or(0) as u64;
        let played = self.base_frames + self.written_frames.saturating_sub(padding);
        played * 1000 / self.sample_rate()
    }

    /// Fill free space in the WASAPI buffer from decoded PCM.
    /// Returns `true` when playback reached the end and the buffer is empty.
    unsafe fn pump(&mut self, gain: f32) -> Result<bool> {
        let padding = self.audio.padding()?;

        if self.eof && self.pos >= self.pending.len() {
            return Ok(padding == 0);
        }

        let avail = self.audio.available(padding);
        if avail == 0 {
            return Ok(false);
        }

        // Prepare PCM before acquiring WASAPI memory. Keep unplayed bytes
        // between events and compact only when another sample is needed.
        let align = self.audio.block_align() as usize;
        let wanted = avail as usize * align;
        if !self.eof && self.pending.len() - self.pos < wanted {
            let remaining = self.pending.len() - self.pos;
            self.pending.copy_within(self.pos.., 0);
            self.pending.truncate(remaining);
            self.pos = 0;
            while self.pending.len() < wanted {
                let before = self.pending.len();
                self.eof = self.decoder.decode(&mut self.pending)?;
                if self.eof || self.pending.len() == before { break; }
            }
        }
        let frames = (wanted.min(self.pending.len() - self.pos) / align) as u32;
        if frames == 0 {
            if self.eof { self.pos = self.pending.len(); }
            return Ok(self.eof && padding == 0);
        }
        let (ptr, len) = self.audio.buffer(frames)?;
        let dst = std::slice::from_raw_parts_mut(ptr, len);
        if gain == 0.0 {
            dst.fill(0);
        } else {
            dst.copy_from_slice(&self.pending[self.pos..self.pos + len]);
            if gain < 0.999 { scale_pcm(dst, gain); }
        }
        self.pos += len;
        self.audio.release(frames)?;
        self.written_frames += frames as u64;

        Ok(false)
    }

    /// Seek to a position in milliseconds. The WASAPI client is recreated so
    /// the old buffered audio is dropped.
    unsafe fn seek(&mut self, ms: u64, keep_playing: bool) -> Result<()> {
        let target = if self.decoder.duration_ms > 0 {
            ms.min(self.decoder.duration_ms)
        } else {
            ms
        };
        self.decoder.seek(target)?;
        self.audio.reset()?;
        if keep_playing { self.audio.resume()?; }
        self.pending.clear();
        self.pos = 0;
        self.eof = false;
        self.base_frames = target * self.sample_rate() / 1000;
        self.written_frames = 0;
        Ok(())
    }
}

fn scale_pcm(dst: &mut [u8], gain: f32) {
    for chunk in dst.chunks_exact_mut(2) {
        let s = i16::from_le_bytes([chunk[0], chunk[1]]);
        let v = ((s as f32) * gain).clamp(i16::MIN as f32, i16::MAX as f32) as i16;
        let b = v.to_le_bytes();
        chunk[0] = b[0];
        chunk[1] = b[1];
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

fn file_stem(path: &Path) -> String {
    path.file_stem()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| file_name(path))
}

fn open_error(e: &windows::core::Error) -> String {
    const MISSING_CODEC: i32 = 0xC00D_5210u32 as i32; // MF_E_TOPO_CODEC_NOT_FOUND
    const UNSUPPORTED_STREAM: i32 = 0xC00D_36C4u32 as i32; // MF_E_UNSUPPORTED_BYTESTREAM_TYPE
    if e.code().0 == MISSING_CODEC || e.code().0 == UNSUPPORTED_STREAM {
        "This audio format is not supported on this PC. The codec may be missing.".to_string()
    } else {
        format!("Could not open file: {}", e.message())
    }
}

unsafe fn load_player(
    path: &Path,
    player: &mut Option<Player>,
    playing: &mut bool,
    view: &SharedView,
    hwnd: HWND,
    output_device: &str,
) {
    *player = None;
    *playing = false;

    match Player::open(path, (!output_device.is_empty()).then_some(output_device)) {
        Ok(pl) => {
            let duration = pl.decoder.duration_ms;
            *player = Some(pl);
            *playing = true;
            // Title and artist come from the file tags. Fall back to the file name.
            let meta = metadata::read(path);
            let title = if meta.title.is_empty() {
                file_stem(path)
            } else {
                meta.title
            };
            let artist = meta.artist;
            set_status(view, hwnd, move |v| {
                v.track = title;
                v.artist = artist;
                v.status = PlaybackStatus::Playing;
                v.duration_ms = duration;
                v.position_ms = 0;
                v.ended = false;
            });
        }
        Err(e) => {
            let message = open_error(&e);
            let title = file_stem(path);
            set_status(view, hwnd, move |v| {
                v.track = title;
                v.artist = String::new();
                v.status = PlaybackStatus::Error(message);
                v.duration_ms = 0;
                v.position_ms = 0;
                v.ended = false;
            });
        }
    }
}

unsafe fn audio_thread(
    receiver: Receiver<Command>,
    wake_raw: isize,
    hwnd_raw: isize,
    view: SharedView,
    mut volume: f32,
    mut muted: bool,
    mut output_device: String,
) {
    let wake = handle_from_raw(wake_raw);
    let hwnd = HWND(hwnd_raw as *mut c_void);

    if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
        set_status(&view, hwnd, |v| v.status = PlaybackStatus::Error("Audio initialization failed".into()));
        return;
    }
    // A player opened without music needs no Media Foundation session.
    let mut media_started = false;

    let mut player: Option<Player> = None;
    let mut path: Option<PathBuf> = None;
    let mut playing = false;
    let mut last_posted: u64 = 0;
    let mut last_check = std::time::Instant::now();
    let mut device_retries: u8 = 0;

    'main: loop {
        // Wait for a UI command or, when playing, for WASAPI buffer space.
        let mut handles = [wake, wake];
        let count = match (&player, playing) {
            (Some(p), true) => {
                handles[1] = p.audio.event();
                2
            }
            _ => 1,
        };
        let wait = WaitForMultipleObjects(&handles[..count], false, INFINITE);

        if wait == WAIT_OBJECT_0 {
            loop {
                match receiver.try_recv() {
                    Ok(Command::Open(p)) => {
                        if !media_started {
                            if MFStartup(MF_VERSION, MFSTARTUP_LITE).is_err() {
                                set_status(&view, hwnd, |v| {
                                    v.status = PlaybackStatus::Error("Media Foundation could not start".into());
                                });
                                continue;
                            }
                            media_started = true;
                        }
                        path = Some(p.clone());
                        last_posted = 0;
                        load_player(&p, &mut player, &mut playing, &view, hwnd, &output_device);
                    }
                    Ok(Command::SetVolume(v)) => {
                        volume = v.clamp(0.0, 1.0);
                    }
                    Ok(Command::SetMuted(m)) => {
                        muted = m;
                    }
                    Ok(Command::SetOutput(id)) => {
                        output_device = id;
                        if let Some(p) = path.clone() {
                            load_player(&p, &mut player, &mut playing, &view, hwnd, &output_device);
                        }
                    }
                    Ok(Command::Stop) => {
                        player = None;
                        playing = false;
                        last_posted = 0;
                        if path.is_some() {
                            set_status(&view, hwnd, |v| {
                                v.status = PlaybackStatus::Stopped;
                                v.position_ms = 0;
                                v.ended = false;
                            });
                        }
                    }
                    Ok(Command::Seek(ms)) => {
                        if let Some(pl) = player.as_mut() {
                            match pl.seek(ms, playing) {
                                Ok(()) => {
                                    let pos = pl.position_ms();
                                    last_posted = pos;
                                    set_status(&view, hwnd, move |v| {
                                        v.position_ms = pos;
                                        v.ended = false;
                                    });
                                }
                                Err(e) => {
                                    player = None;
                                    playing = false;
                                    let message = format!("Playback error: {}", e.message());
                                    set_status(&view, hwnd, move |v| {
                                        v.status = PlaybackStatus::Error(message);
                                        v.ended = false;
                                    });
                                }
                            }
                        }
                    }
                    Ok(Command::TogglePlay) => {
                        let mut reopen = true;
                        if let Some(pl) = player.as_mut() {
                            if !pl.eof {
                                reopen = false;
                                if playing {
                                    let _ = pl.audio.pause();
                                    playing = false;
                                    let pos = pl.position_ms();
                                    last_posted = pos;
                                    set_status(&view, hwnd, move |v| {
                                        v.status = PlaybackStatus::Paused;
                                        v.position_ms = pos;
                                        v.ended = false;
                                    });
                                } else {
                                    match pl.audio.resume() {
                                        Ok(()) => {
                                            playing = true;
                                            set_status(&view, hwnd, |v| {
                                                v.status = PlaybackStatus::Playing;
                                                v.ended = false;
                                            });
                                        }
                                        Err(e) => {
                                            let message =
                                                format!("Playback error: {}", e.message());
                                            set_status(&view, hwnd, move |v| {
                                                v.status = PlaybackStatus::Error(message);
                                            });
                                        }
                                    }
                                }
                            }
                        }

                        if reopen {
                            if let Some(p) = path.clone() {
                                last_posted = 0;
                                load_player(&p, &mut player, &mut playing, &view, hwnd, &output_device);
                            }
                        }
                    }
                    Ok(Command::Quit) => break 'main,
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => break 'main,
                }
            }
        } else if wait == WAIT_EVENT(WAIT_OBJECT_0.0 + 1) {
            let gain = if muted { 0.0 } else { volume };
            if let Some(pl) = player.as_mut() {
                match pl.pump(gain) {
                    Ok(true) => {
                        let _ = pl.audio.pause();
                        pl.eof = true;
                        playing = false;
                        let end_pos = pl.position_ms();
                        let dur = pl.decoder.duration_ms;
                        let pos = if dur > 0 { dur.max(end_pos) } else { end_pos };
                        last_posted = pos;
                        set_status(&view, hwnd, move |v| {
                            v.status = PlaybackStatus::Stopped;
                            v.position_ms = pos;
                            v.ended = true;
                        });
                    }
                    Ok(false) => {
                        device_retries = 0;
                        // Sample the position at most 4 times per second instead
                        // of on every WASAPI event.
                        if last_check.elapsed() >= std::time::Duration::from_millis(250) {
                            last_check = std::time::Instant::now();
                            let pos = pl.position_ms();
                            if pos != last_posted {
                                last_posted = pos;
                                view.lock().unwrap_or_else(|e| e.into_inner()).position_ms = pos;
                                let _ = PostMessageW(hwnd, crate::state::WM_PROGRESS, WPARAM(0), LPARAM(0));
                            }
                        }
                    }
                    Err(e) => {
                        player = None;
                        if let Some(p) = path.clone() {
                            if device_retries < 3 {
                                device_retries += 1;
                                // The endpoint may be changing. Retry a few times
                                // without creating a polling thread or busy loop.
                                thread::sleep(std::time::Duration::from_millis(150));
                                load_player(&p, &mut player, &mut playing, &view, hwnd, &output_device);
                                continue;
                            }
                        }
                        playing = false;
                        let message = format!("Playback error: {}", e.message());
                        set_status(&view, hwnd, move |v| {
                            v.status = PlaybackStatus::Error(message);
                            v.ended = false;
                        });
                    }
                }
            }
        } else {
            // Unexpected wait failure: do not spin.
            thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    drop(player);
    if media_started { let _ = MFShutdown(); }
    CoUninitialize();
}

#[cfg(test)]
mod tests {
    use super::scale_pcm;

    #[test]
    fn volume_scales_signed_pcm() {
        let mut samples = [0, 128, 0, 0, 254, 127];
        scale_pcm(&mut samples, 0.5);
        assert_eq!(samples, [0, 192, 0, 0, 255, 63]);
    }
}
