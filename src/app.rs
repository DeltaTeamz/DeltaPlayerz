use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};
use std::sync::mpsc::Sender;
use std::sync::{Arc, atomic::{AtomicU64, Ordering}};

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL};
use windows::Win32::System::Threading::SetEvent;
use windows::Win32::UI::Shell::{
    FileOpenDialog, IFileOpenDialog, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, IsIconic, IsWindowVisible, SetForegroundWindow, ShowWindow, SW_HIDE,
    SW_RESTORE, SW_SHOW,
};

use crate::artwork::ArtCache;
use crate::audio::handle_from_raw;
use crate::discord::{self, DiscordHandle, Presence};
use crate::hotkeys::{self, Registration};
use crate::playlist::Playlist;
use crate::settings::{Action, RepeatMode, Settings};
use crate::state::{Command, SharedView as ViewHandle};
use crate::{settings_ui, tray};

pub const PLAYLIST_ROWS: usize = 8;

/// Audio file extensions that the folder scan accepts.
const AUDIO_EXTS: [&str; 8] = ["mp3", "wav", "flac", "aac", "m4a", "ogg", "wma", "opus"];

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

pub fn is_audio(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| AUDIO_EXTS.iter().any(|ext| e.eq_ignore_ascii_case(ext)))
        .unwrap_or(false)
}

/// UI-side application state shared by the main window and the settings window.
pub struct App {
    pub main_hwnd: Cell<isize>,
    pub settings_hwnd: Cell<isize>,
    pub sender: Sender<Command>,
    pub wake: isize,
    pub view: ViewHandle,
    pub playlist: RefCell<Playlist>,
    pub settings: RefCell<Settings>,
    pub hotkey_status: RefCell<Vec<Registration>>,
    pub drag_progress: Cell<bool>,
    pub drag_volume: Cell<bool>,
    pub preview_ms: Cell<Option<u64>>,
    pub quitting: Cell<bool>,
    pub tray_added: Cell<bool>,
    pub tray_tip: RefCell<String>,
    discord: RefCell<Option<DiscordHandle>>,
    folder: RefCell<Option<std::sync::mpsc::Receiver<(PathBuf, Vec<PathBuf>)>>>,
    scan_generation: Arc<AtomicU64>,
    /// Last presence sent, so position ticks do not send the same data again.
    pub last_discord: RefCell<Option<Presence>>,
    /// Stable Discord start/end timestamps for the current play run.
    pub discord_time: Cell<Option<(u64, u64)>>,
    /// Album artwork cache (big art plus visible row thumbnails).
    pub art: RefCell<ArtCache>,
    /// Time of the last "restart current track" press for the Previous action.
    pub prev_press: Cell<Option<Instant>>,
    pub held_volume: Cell<Option<Action>>,
}

impl App {
    pub fn new(sender: Sender<Command>, wake: isize, view: ViewHandle, settings: Settings) -> Rc<Self> {
        view.lock().unwrap_or_else(|e| e.into_inner()).volume = settings.volume;
        view.lock().unwrap_or_else(|e| e.into_inner()).muted = settings.muted;
        Rc::new(Self {
            main_hwnd: Cell::new(0),
            settings_hwnd: Cell::new(0),
            sender,
            wake,
            view,
            playlist: RefCell::new(Playlist::new(PLAYLIST_ROWS)),
            settings: RefCell::new(settings),
            hotkey_status: RefCell::new(Vec::new()),
            drag_progress: Cell::new(false),
            drag_volume: Cell::new(false),
            preview_ms: Cell::new(None),
            quitting: Cell::new(false),
            tray_added: Cell::new(false),
            tray_tip: RefCell::new(String::new()),
            discord: RefCell::new(None),
            folder: RefCell::new(None),
            scan_generation: Arc::new(AtomicU64::new(0)),
            last_discord: RefCell::new(None),
            discord_time: Cell::new(None),
            art: RefCell::new(ArtCache::new()),
            prev_press: Cell::new(None),
            held_volume: Cell::new(None),
        })
    }

    pub fn main_hwnd(&self) -> HWND {
        HWND(self.main_hwnd.get() as *mut c_void)
    }

    pub fn send(&self, cmd: Command) {
        if self.sender.send(cmd).is_ok() {
            unsafe {
                let _ = SetEvent(handle_from_raw(self.wake));
            }
        }
    }

    pub fn invalidate(&self) {
        unsafe {
            let hwnd = self.main_hwnd();
            if !hwnd.0.is_null() {
                let _ = InvalidateRect(hwnd, None, false);
            }
        }
    }

    // ----- settings ---------------------------------------------------------

    pub fn save_settings(&self) {
        self.settings.borrow().save();
    }

    pub fn change_settings(&self, f: impl FnOnce(&mut Settings)) {
        {
            let mut s = self.settings.borrow_mut();
            f(&mut s);
        }
        self.save_settings();
    }

    /// Unregister all global hotkeys for a moment (while a key is captured in
    /// Settings). Pressing a bound key then reaches the Settings window as a
    /// normal key press and does not run its action.
    pub fn suspend_hotkeys(&self) {
        let hwnd = self.main_hwnd();
        if !hwnd.0.is_null() {
            unsafe {
                hotkeys::unregister_all(hwnd);
            }
        }
    }

    /// Unregister and register all global hotkeys. Store the result per action.
    pub fn apply_hotkeys(&self) {
        let hwnd = self.main_hwnd();
        if hwnd.0.is_null() {
            return;
        }
        let hotkeys = self.settings.borrow().hotkeys;
        let status = unsafe { hotkeys::apply(hwnd, &hotkeys) };
        *self.hotkey_status.borrow_mut() = status;
        unsafe {
            settings_ui::refresh(self);
        }
    }

    pub fn update_discord(&self) {
        if !self.settings.borrow().discord_enabled {
            self.discord.borrow_mut().take();
            self.last_discord.borrow_mut().take();
            self.discord_time.set(None);
            return;
        }
        let mut presence = {
            let view = self.view.lock().unwrap_or_else(|e| e.into_inner());
            discord::presence_for(&view, &self.settings.borrow())
        };
        // Keep the Discord start/end stable while a track plays normally.
        // A seek (a jump of more than 3 seconds) or a new track replaces it.
        if let (Some(start), Some(end)) = (presence.start_unix, presence.end_unix) {
            let (start, end) = match self.discord_time.get() {
                Some((s, e)) if (s as i64 - start as i64).abs() <= 3 => (s, e),
                _ => (start, end),
            };
            self.discord_time.set(Some((start, end)));
            presence.start_unix = Some(start);
            presence.end_unix = Some(end);
        } else {
            self.discord_time.set(None);
        }
        let mut last = self.last_discord.borrow_mut();
        if last.as_ref() == Some(&presence) {
            return;
        }
        *last = Some(presence.clone());
        self.discord.borrow_mut().get_or_insert_with(DiscordHandle::spawn).update(presence);
    }

    // ----- playback ---------------------------------------------------------

    pub fn play_index(&self, i: usize) {
        // A manual track change cancels the "press Previous twice" restart state.
        let same_track = self.playlist.borrow().current == Some(i);
        if !same_track {
            self.prev_press.set(None);
        }
        let path = {
            let mut pl = self.playlist.borrow_mut();
            let Some(p) = pl.items.get(i).cloned() else {
                return;
            };
            pl.current = Some(i);
            pl.ensure_visible(i);
            p
        };
        // A new track gets a new Discord timestamp.
        self.discord_time.set(None);
        self.send(Command::Open(path));
        self.invalidate();
    }

    pub fn toggle_play(&self) {
        let (has_track, track_empty) = {
            let v = self.view.lock().unwrap_or_else(|e| e.into_inner());
            (!v.track.is_empty(), v.track.is_empty())
        };
        if has_track {
            self.send(Command::TogglePlay);
        } else if track_empty {
            let i = {
                let pl = self.playlist.borrow();
                pl.current.or(if pl.len() > 0 { Some(0) } else { None })
            };
            match i {
                Some(i) => self.play_index(i),
                None => self.open_folder_dialog(),
            }
        }
    }

    pub fn play_next(&self) {
        self.prev_press.set(None);
        let mut i = self.playlist.borrow().next_index();
        if i.is_none()
            && RepeatMode::from_u8(self.settings.borrow().repeat) == RepeatMode::All
            && self.playlist.borrow().len() > 0
        {
            i = Some(0);
        }
        if let Some(i) = i {
            self.play_index(i);
        }
    }

    pub fn play_prev(&self, restart_first: bool) {
        if !restart_first {
            self.prev_press.set(None);
            let i = self.playlist.borrow().prev_index();
            if let Some(i) = i {
                self.play_index(i);
            }
            return;
        }
        let now = Instant::now();
        // First press restarts the current song. Press again within 5 seconds
        // to move to the previous track instead.
        let restart = match self.prev_press.get() {
            Some(t) if now.duration_since(t) < Duration::from_secs(5) => false,
            _ => true,
        };
        if restart {
            self.prev_press.set(Some(now));
            let current = self.playlist.borrow().current;
            if let Some(i) = current {
                self.play_index(i);
            }
        } else {
            self.prev_press.set(None);
            let i = self.playlist.borrow().prev_index();
            if let Some(i) = i {
                self.play_index(i);
            }
        }
    }

    pub fn stop(&self) {
        self.send(Command::Stop);
    }

    /// Cycle repeat mode: Off -> All -> One -> Off.
    pub fn cycle_repeat(&self) {
        let mut s = self.settings.borrow_mut();
        s.repeat = RepeatMode::from_u8(s.repeat).next() as u8;
        drop(s);
        self.save_settings();
        self.invalidate();
    }

    pub fn repeat_mode(&self) -> RepeatMode {
        RepeatMode::from_u8(self.settings.borrow().repeat)
    }

    pub fn set_volume(&self, v: f32) {
        let v = v.clamp(0.0, 1.0);
        let mut unmute = false;
        {
            let mut view = self.view.lock().unwrap_or_else(|e| e.into_inner());
            view.volume = v;
            if view.muted && v > 0.0 {
                view.muted = false;
                unmute = true;
            }
        }
        if unmute {
            self.send(Command::SetMuted(false));
        }
        self.send(Command::SetVolume(v));
        self.settings.borrow_mut().volume = v;
        if unmute {
            self.settings.borrow_mut().muted = false;
        }
        self.invalidate();
    }

    pub fn commit_volume(&self) {
        self.save_settings();
    }

    pub fn toggle_mute(&self) {
        let muted = {
            let mut view = self.view.lock().unwrap_or_else(|e| e.into_inner());
            view.muted = !view.muted;
            view.muted
        };
        self.send(Command::SetMuted(muted));
        self.change_settings(|s| s.muted = muted);
        self.invalidate();
    }

    pub fn volume_step(&self, delta: f32) {
        let cur = {
            let v = self.view.lock().unwrap_or_else(|e| e.into_inner());
            v.volume
        };
        self.set_volume(cur + delta);
        self.commit_volume();
    }

    pub fn run_action(&self, action: Action) {
        match action {
            Action::PlayPause => self.toggle_play(),
            Action::Previous => self.play_prev(true),
            Action::Next => self.play_next(),
            Action::VolumeDown => self.volume_step(-0.01),
            Action::VolumeUp => self.volume_step(0.01),
            Action::Repeat => self.cycle_repeat(),
            Action::ToggleWindow => self.toggle_main_window(),
        }
    }

    // ----- window and tray --------------------------------------------------

    pub fn hide_to_tray(&self) {
        let hwnd = self.main_hwnd();
        if !hwnd.0.is_null() {
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
        }
    }

    pub fn show_main(&self) {
        let hwnd = self.main_hwnd();
        if !hwnd.0.is_null() {
            unsafe {
                if IsIconic(hwnd).as_bool() {
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                } else {
                    let _ = ShowWindow(hwnd, SW_SHOW);
                }
                let _ = SetForegroundWindow(hwnd);
            }
        }
    }

    /// Bring the main window up, or hide it to the tray when it is already
    /// visible. Bound to the "Show / hide window" hotkey.
    pub fn toggle_main_window(&self) {
        let hwnd = self.main_hwnd();
        if hwnd.0.is_null() {
            return;
        }
        unsafe {
            let visible = IsWindowVisible(hwnd).as_bool();
            if visible && !IsIconic(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_HIDE);
            } else {
                self.show_main();
            }
        }
    }

    /// Close request from the window or from the tray menu.
    pub fn request_close(&self) {
        if self.tray_added.get() && self.settings.borrow().close_to_tray {
            self.hide_to_tray();
        } else {
            self.exit();
        }
    }

    pub fn exit(&self) {
        self.quitting.set(true);
        self.send(Command::Quit);
        let hwnd = self.main_hwnd();
        if !hwnd.0.is_null() {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        }
    }

    pub fn update_tray_tip(&self) {
        if !self.tray_added.get() {
            return;
        }
        let hwnd = self.main_hwnd();
        if hwnd.0.is_null() {
            return;
        }
        let track = {
            let v = self.view.lock().unwrap_or_else(|e| e.into_inner());
            v.track.clone()
        };
        let tip = if track.is_empty() {
            "DeltaPlayerz".to_string()
        } else {
            format!("DeltaPlayerz - {track}")
        };
        // Only call the shell when the tooltip text really changed.
        if *self.tray_tip.borrow() == tip {
            return;
        }
        *self.tray_tip.borrow_mut() = tip.clone();
        unsafe {
            tray::set_tip(hwnd, &tip);
        }
    }

    /// Called from the main window on WM_APP_STATUS (the audio thread changed
    /// the view).
    pub fn on_view_changed(&self) {
        // Advance when a track ended, according to the repeat mode.
        let mut advance = None;
        {
            let mut v = self.view.lock().unwrap_or_else(|e| e.into_inner());
            if v.ended {
                v.ended = false;
                let pl = self.playlist.borrow();
                let len = pl.items.len();
                let repeat = self.repeat_mode();
                advance = match pl.current {
                    Some(i) if len > 0 => match repeat {
                        RepeatMode::One => Some(i),
                        RepeatMode::All => Some((i + 1) % len),
                        RepeatMode::Off => {
                            if i + 1 < len {
                                Some(i + 1)
                            } else {
                                None
                            }
                        }
                    },
                    None if len > 0 => Some(0),
                    _ => None,
                };
            }
        }
        if let Some(i) = advance {
            self.play_index(i);
        }
        self.update_tray_tip();
        self.update_discord();
        self.invalidate();
    }

    // ----- folder loading ---------------------------------------------------

    /// Show the native folder picker and load every song in that folder (and
    /// its subfolders) as the new song list. The first song starts playing.
    pub fn open_folder_dialog(&self) {
        let dir = unsafe { pick_folder(self.main_hwnd()) };
        if let Some(dir) = dir {
            self.load_folder(&dir);
        }
    }

    /// Replace the song list with all audio files under `dir`, sorted by path.
    pub fn load_folder(&self, dir: &Path) {
        let generation = self.scan_generation.fetch_add(1, Ordering::Relaxed) + 1;
        let scan_generation = Arc::clone(&self.scan_generation);
        let (tx, rx) = std::sync::mpsc::channel();
        *self.folder.borrow_mut() = Some(rx);
        let dir = dir.to_owned();
        let hwnd = self.main_hwnd.get();
        std::thread::spawn(move || {
            let mut paths = Vec::new();
            collect_audio(&dir, &mut paths, 0, &scan_generation, generation);
            if scan_generation.load(Ordering::Relaxed) != generation { return; }
            paths.sort_by_cached_key(|p| p.to_string_lossy().to_lowercase());
            // Replacing the receiver discards results from superseded scans.
            if tx.send((dir, paths)).is_ok() {
                unsafe {
                    use windows::Win32::Foundation::{LPARAM, WPARAM};
                    let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                        HWND(hwnd as *mut _), crate::state::WM_FOLDER, WPARAM(0), LPARAM(0));
                }
            }
        });
    }

    pub fn finish_folder(&self) {
        let result = self.folder.borrow().as_ref().and_then(|rx| rx.try_recv().ok());
        let Some((dir, paths)) = result else { return };
        self.folder.borrow_mut().take();
        if paths.is_empty() { return; }
        self.art.borrow_mut().clear();
        self.playlist.borrow_mut().replace(paths);
        self.play_index(0);
        if self.settings.borrow().music_folder != dir.to_string_lossy() {
            self.change_settings(|s| s.music_folder = dir.to_string_lossy().into_owned());
        }
        self.invalidate();
    }
}

fn collect_audio(dir: &Path, out: &mut Vec<PathBuf>, depth: u32, generation: &AtomicU64, expected: u64) {
    if generation.load(Ordering::Relaxed) != expected { return; }
    if depth > 16 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        let p = entry.path();
        if ft.is_dir() {
            collect_audio(&p, out, depth + 1, generation, expected);
        } else if ft.is_file() && is_audio(&p) {
            out.push(p);
        }
    }
}

unsafe fn pick_folder(hwnd: HWND) -> Option<PathBuf> {
    let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL).ok()?;
    let opts = dialog.GetOptions().ok()?;
    dialog
        .SetOptions(opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)
        .ok()?;
    let title = wide("Select folder");
    let _ = dialog.SetTitle(PCWSTR(title.as_ptr()));
    if dialog.Show(hwnd).is_err() {
        return None;
    }
    let item = dialog.GetResult().ok()?;
    let name: PWSTR = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
    let s = name.to_string().ok()?;
    CoTaskMemFree(Some(name.0 as *const c_void));
    Some(PathBuf::from(s))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_filter_ignores_case() {
        assert!(is_audio(Path::new("track.FlAc")));
        assert!(!is_audio(Path::new("track.mp3.txt")));
    }

    #[test]
    fn numpad_bindings_round_trip() {
        use crate::settings::Hotkey;
        for n in 0..10 {
            let key = Hotkey::parse(&format!("Ctrl+Numpad{n}")).unwrap();
            assert_eq!(key.vk, 0x60 + n);
            assert!(Hotkey::parse(&key.format()) == Some(key));
        }
    }
}
