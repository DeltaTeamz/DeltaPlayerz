use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::windows::io::AsRawHandle;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Pipes::PeekNamedPipe;

use crate::settings::Settings;
use crate::state::{PlaybackStatus, View};

/// Discord application (client) ID for DeltaPlayerz.
///
/// To use a different application, set the DELTAPLAYERZ_DISCORD_APP_ID
/// environment variable.
const DEFAULT_APP_ID: &str = "1587214248017141963";

/// While connected, wake up this often to answer Discord PING frames and to
/// notice a closed pipe. When Discord is absent the thread sleeps until the
/// next presence change, so there is no polling.
const CONNECTED_DRAIN: Duration = Duration::from_secs(15);
/// Wait at least this long between connection attempts after a failure.
const RETRY_AFTER: Duration = Duration::from_secs(10);

/// A snapshot of what should be shown on Discord.
#[derive(Clone, PartialEq, Debug)]
pub struct Presence {
    pub active: bool,
    pub playing: bool,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub status_mode: u8,
    pub card_title: Option<String>,
    /// Unix time when the song started (for the elapsed time display).
    pub start_unix: Option<u64>,
    /// Unix time when the song ends (for the total duration display).
    pub end_unix: Option<u64>,
}

impl Presence {
    fn inactive() -> Self {
        Self {
            active: false,
            playing: false,
            title: None,
            artist: None,
            status_mode: 0,
            card_title: None,
            start_unix: None,
            end_unix: None,
        }
    }
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Build the presence from the current view and settings.
/// Local file paths never leave the process.
pub fn presence_for(view: &View, settings: &Settings) -> Presence {
    if !settings.discord_enabled {
        return Presence::inactive();
    }
    let playing = matches!(view.status, PlaybackStatus::Playing);
    let paused = matches!(view.status, PlaybackStatus::Paused);
    if view.track.is_empty() || !(playing || paused) {
        return Presence::inactive();
    }
    let privacy = settings.discord_privacy;
    let title = if !privacy && settings.discord_show_title {
        Some(view.track.clone())
    } else {
        None
    };
    let artist = if !privacy && settings.discord_show_artist && !view.artist.is_empty() {
        Some(view.artist.clone())
    } else {
        None
    };
    // Discord gets start and end timestamps and draws the progress and the
    // total duration by itself. The UI keeps the start value stable while a
    // track plays normally, so position ticks do not send new data.
    let (start_unix, end_unix) = if playing
        && settings.discord_show_progress
        && !privacy
        && view.duration_ms > 0
    {
        let now = unix_now();
        let pos_s = view.position_ms.min(view.duration_ms) / 1000;
        let dur_s = (view.duration_ms + 999) / 1000;
        let start = now.saturating_sub(pos_s);
        (Some(start), Some(start + dur_s))
    } else {
        (None, None)
    };
    Presence {
        active: true,
        playing,
        title,
        artist,
        status_mode: settings.discord_status_mode,
        card_title: if privacy { None } else { match settings.discord_card_mode {
            1 if !view.track.is_empty() => Some(view.track.clone()),
            2 if !view.artist.is_empty() => Some(view.artist.clone()),
            _ => None,
        } },
        start_unix,
        end_unix,
    }
}

pub struct DiscordHandle {
    tx: Option<Sender<Presence>>,
    join: Option<JoinHandle<()>>,
}

impl DiscordHandle {
    pub fn spawn() -> Self {
        let (tx, rx) = mpsc::channel();
        let join = thread::Builder::new()
            .name("discord".into())
            .spawn(move || worker(rx))
            .ok();
        Self {
            tx: Some(tx),
            join,
        }
    }

    pub fn update(&self, presence: Presence) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(presence);
        }
    }
}

impl Drop for DiscordHandle {
    fn drop(&mut self) {
        self.tx = None;
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

fn worker(rx: Receiver<Presence>) {
    let mut conn: Option<Conn> = None;
    let mut last_sent: Option<Presence> = None;
    let mut last_attempt: Option<Instant> = None;

    loop {
        // Event driven: block until the UI sends a new presence. Only while a
        // connection is open, use a slow timer to answer PING frames.
        let desired = if conn.is_some() {
            match rx.recv_timeout(CONNECTED_DRAIN) {
                Ok(mut p) => {
                    // Collapse rapid track/seek updates. Discord only needs the
                    // newest state and stale writes can otherwise lag behind.
                    for newer in rx.try_iter() { p = newer; }
                    Some(p)
                },
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => break,
            }
        } else {
            match rx.recv() {
                Ok(mut p) => {
                    for newer in rx.try_iter() { p = newer; }
                    Some(p)
                },
                Err(_) => break,
            }
        };

        if let Some(c) = conn.as_mut() {
            if !drain(c) {
                conn = None;
                last_sent = None;
            }
        }

        let Some(desired) = desired else {
            continue;
        };

        if conn.is_none() && desired.active {
            let ready = last_attempt.map_or(true, |t| t.elapsed() >= RETRY_AFTER);
            if ready {
                last_attempt = Some(Instant::now());
                if let Some(c) = connect() {
                    conn = Some(c);
                    last_sent = None;
                }
            }
        }

        if let Some(c) = conn.as_mut() {
            if last_sent.as_ref() != Some(&desired) {
                if send_presence(c, &desired).is_ok() {
                    last_sent = Some(desired);
                } else {
                    conn = None;
                    last_sent = None;
                }
            }
        }
    }
    // Closing the pipe clears the presence on Discord.
    drop(conn);
}

struct Conn {
    file: File,
}

fn app_id() -> String {
    std::env::var("DELTAPLAYERZ_DISCORD_APP_ID")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_APP_ID.to_string())
        .trim()
        .to_string()
}

fn connect() -> Option<Conn> {
    let id = app_id();
    if id.is_empty() {
        return None;
    }
    for i in 0..10 {
        // Same path format as the Discord RPC documentation.
        let path = format!(r"\\?\pipe\discord-ipc-{i}");
        let Ok(mut file) = OpenOptions::new().read(true).write(true).open(&path) else {
            continue;
        };
        let handshake = format!(r#"{{"v":1,"client_id":"{}"}}"#, id);
        if write_frame(&mut file, 0, &handshake).is_ok() {
            return Some(Conn { file });
        }
    }
    None
}

fn write_frame(file: &mut File, opcode: u32, payload: &str) -> std::io::Result<()> {
    let mut buf = Vec::with_capacity(8 + payload.len());
    buf.extend_from_slice(&opcode.to_le_bytes());
    buf.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    buf.extend_from_slice(payload.as_bytes());
    file.write_all(&buf)?;
    file.flush()
}

/// Read all complete frames that are waiting. Returns false when the pipe closed.
fn drain(conn: &mut Conn) -> bool {
    loop {
        let handle = HANDLE(conn.file.as_raw_handle() as *mut std::ffi::c_void);
        let mut avail: u32 = 0;
        if unsafe { PeekNamedPipe(handle, None, 0, None, Some(&mut avail), None) }.is_err() {
            return false;
        }
        if avail < 8 {
            return true;
        }
        let mut header = [0u8; 8];
        if conn.file.read_exact(&mut header).is_err() {
            return false;
        }
        let len = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
        if len > 1024 * 1024 {
            return false;
        }
        let mut body = vec![0u8; len];
        if conn.file.read_exact(&mut body).is_err() {
            return false;
        }
        let opcode = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
        if opcode == 3 {
            // PING from Discord: answer with PONG and the same payload.
            if write_frame(&mut conn.file, 4, &String::from_utf8_lossy(&body)).is_err() {
                return false;
            }
        }
        // Other frames (READY, responses) need no action.
    }
}

fn send_presence(conn: &mut Conn, p: &Presence) -> std::io::Result<()> {
    let nonce = format!("dp-{}-{}", std::process::id(), unix_now());
    let activity = activity_json(p);
    let payload = match activity {
        Some(a) => format!(
            r#"{{"cmd":"SET_ACTIVITY","args":{{"pid":{},"activity":{}}},"nonce":"{}"}}"#,
            std::process::id(),
            a,
            nonce
        ),
        None => format!(
            r#"{{"cmd":"SET_ACTIVITY","args":{{"pid":{},"activity":null}},"nonce":"{}"}}"#,
            std::process::id(),
            nonce
        ),
    };
    write_frame(&mut conn.file, 1, &payload)
}

fn activity_json(p: &Presence) -> Option<String> {
    if !p.active {
        return None;
    }
    // Type 2 is "Listening", the right type for a music player.
    let mut fields: Vec<String> = vec!["\"type\":2".to_string()];
    if let Some(name) = &p.card_title {
        fields.push(format!("\"name\":\"{}\"", escape(name)));
    }
    let status = if p.playing { "Playing" } else { "Paused" };
    let shown = if p.status_mode == 1 { p.title.as_ref() } else { p.artist.as_ref() };
    let other = if p.status_mode == 1 { p.artist.as_ref() } else { p.title.as_ref() };
    match (shown, other) {
        (Some(t), Some(a)) => {
            fields.push(format!("\"details\":\"{}\"", escape(&clamp_text(t))));
            let state = if p.playing {
                format!("by {a}")
            } else {
                format!("Paused - by {a}")
            };
            fields.push(format!("\"state\":\"{}\"", escape(&clamp_text(&state))));
        }
        (Some(t), None) => {
            fields.push(format!("\"details\":\"{}\"", escape(&clamp_text(t))));
            if !p.playing {
                fields.push(format!("\"state\":\"{}\"", status));
            }
        }
        (None, Some(a)) => {
            fields.push(format!(
                "\"details\":\"{}\"",
                escape(&clamp_text(&format!("by {a}")))
            ));
            fields.push(format!("\"state\":\"{}\"", status));
        }
        (None, None) => {
            let text = if p.playing {
                "Playing music"
            } else {
                "Paused"
            };
            fields.push(format!("\"details\":\"{}\"", text));
        }
    }
    match (p.start_unix, p.end_unix) {
        (Some(start), Some(end)) => fields.push(format!(
            "\"timestamps\":{{\"start\":{start},\"end\":{end}}}"
        )),
        (Some(start), None) => fields.push(format!("\"timestamps\":{{\"start\":{start}}}")),
        _ => {}
    }
    Some(format!("{{{}}}", fields.join(",")))
}

/// Discord wants details and state to be 2 to 128 characters long.
fn clamp_text(s: &str) -> String {
    let mut out: String = s.chars().take(128).collect();
    while out.chars().count() < 2 {
        out.push(' ');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_modes_choose_listening_text_and_card_title() {
        let mut p = Presence {
            active: true,
            playing: true,
            title: Some("Song".into()),
            artist: Some("Artist".into()),
            status_mode: 1,
            card_title: Some("Artist".into()),
            start_unix: None,
            end_unix: None,
        };
        let json = activity_json(&p).unwrap();
        assert!(json.contains("\"details\":\"Song\""));
        assert!(json.contains("\"name\":\"Artist\""));
        p.status_mode = 0;
        assert!(activity_json(&p).unwrap().contains("\"details\":\"Artist\""));
    }
}

fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}
