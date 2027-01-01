use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use windows::Win32::UI::WindowsAndMessaging::WM_APP;

/// Message the audio thread posts to the window after it changes the view.
pub const WM_PROGRESS: u32 = WM_APP + 3;
pub const WM_FOLDER: u32 = WM_APP + 4;
pub const WM_APP_STATUS: u32 = WM_APP + 1;

#[derive(Clone, PartialEq)]
pub enum PlaybackStatus {
    Stopped,
    Playing,
    Paused,
    Error(String),
}

#[derive(Clone)]
pub struct View {
    /// Track title shown in the window. Empty when no track is loaded.
    pub track: String,
    /// Track artist. Empty when unknown.
    pub artist: String,
    pub status: PlaybackStatus,
    pub duration_ms: u64,
    pub position_ms: u64,
    /// Volume 0.0..=1.0. Owned by the UI thread.
    pub volume: f32,
    /// Mute flag. Owned by the UI thread.
    pub muted: bool,
    /// True after the track reached its end (used to go to the next track).
    pub ended: bool,
}

pub type SharedView = Arc<Mutex<View>>;

/// Commands from the UI thread to the audio thread.
pub enum Command {
    Open(PathBuf),
    TogglePlay,
    Stop,
    /// Seek to a position in milliseconds.
    Seek(u64),
    /// Set the playback volume, 0.0..=1.0.
    SetVolume(f32),
    SetMuted(bool),
    SetOutput(String),
    Quit,
}
