use std::path::PathBuf;

/// Actions that can be bound to a global hotkey.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    PlayPause,
    Previous,
    Next,
    VolumeDown,
    VolumeUp,
    Repeat,
    ToggleWindow,
}

/// All actions in hotkey ID order (ID = index + 1).
pub const ACTIONS: [Action; 7] = [
    Action::PlayPause,
    Action::Previous,
    Action::Next,
    Action::VolumeDown,
    Action::VolumeUp,
    Action::Repeat,
    Action::ToggleWindow,
];

/// Repeat mode: off, repeat all songs, repeat the current song.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RepeatMode {
    Off = 0,
    All = 1,
    One = 2,
}

impl RepeatMode {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => RepeatMode::All,
            2 => RepeatMode::One,
            _ => RepeatMode::Off,
        }
    }

    pub fn next(self) -> Self {
        match self {
            RepeatMode::Off => RepeatMode::All,
            RepeatMode::All => RepeatMode::One,
            RepeatMode::One => RepeatMode::Off,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            RepeatMode::Off => "Off",
            RepeatMode::All => "All",
            RepeatMode::One => "One",
        }
    }
}

impl Action {
    pub fn label(self) -> &'static str {
        match self {
            Action::PlayPause => "Play / Pause",
            Action::Previous => "Previous track",
            Action::Next => "Next track",
            Action::VolumeDown => "Volume down",
            Action::VolumeUp => "Volume up",
            Action::Repeat => "Repeat mode",
            Action::ToggleWindow => "Show / hide window",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Action::PlayPause => "play_pause",
            Action::Previous => "previous",
            Action::Next => "next",
            Action::VolumeDown => "volume_down",
            Action::VolumeUp => "volume_up",
            Action::Repeat => "repeat",
            Action::ToggleWindow => "toggle_window",
        }
    }

    pub fn index(self) -> usize {
        ACTIONS.iter().position(|&a| a == self).unwrap_or(0)
    }
}

/// A global hotkey: modifier keys plus one virtual key. `vk == 0` means disabled.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Hotkey {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    pub vk: u16,
}

impl Hotkey {
    pub const NONE: Hotkey = Hotkey {
        ctrl: false,
        alt: false,
        shift: false,
        win: false,
        vk: 0,
    };

    pub fn is_none(&self) -> bool {
        self.vk == 0
    }

    /// Modifier bits for RegisterHotKey (MOD_ALT, MOD_CONTROL, MOD_SHIFT, MOD_WIN).
    pub fn mods(&self) -> u32 {
        let mut m = 0u32;
        if self.alt {
            m |= 0x1;
        }
        if self.ctrl {
            m |= 0x2;
        }
        if self.shift {
            m |= 0x4;
        }
        if self.win {
            m |= 0x8;
        }
        m
    }

    pub fn format(&self) -> String {
        if self.is_none() {
            return "None".into();
        }
        let mut s = String::new();
        if self.ctrl {
            s.push_str("Ctrl+");
        }
        if self.alt {
            s.push_str("Alt+");
        }
        if self.shift {
            s.push_str("Shift+");
        }
        if self.win {
            s.push_str("Win+");
        }
        s.push_str(&vk_name(self.vk));
        s
    }

    pub fn parse(s: &str) -> Option<Hotkey> {
        let s = s.trim();
        if s.is_empty() || s.eq_ignore_ascii_case("none") {
            return Some(Hotkey::NONE);
        }
        let mut hk = Hotkey::NONE;
        let mut parts = s
            .split('+')
            .map(|p| p.trim())
            .filter(|p| !p.is_empty())
            .peekable();
        while let Some(tok) = parts.next() {
            if parts.peek().is_some() {
                match tok.to_ascii_lowercase().as_str() {
                    "ctrl" | "control" => hk.ctrl = true,
                    "alt" => hk.alt = true,
                    "shift" => hk.shift = true,
                    "win" => hk.win = true,
                    _ => return None,
                }
            } else {
                hk.vk = vk_from_name(tok)?;
            }
        }
        Some(hk)
    }
}

fn vk_from_name(name: &str) -> Option<u16> {
    let lower = name.to_ascii_lowercase();
    if lower.len() == 1 {
        let c = lower.as_bytes()[0];
        if c.is_ascii_alphabetic() {
            return Some(c.to_ascii_uppercase() as u16);
        }
        if c.is_ascii_digit() {
            return Some(c as u16);
        }
    }
    if let Some(rest) = lower.strip_prefix("numpad") {
        if rest.len() == 1 && rest.as_bytes()[0].is_ascii_digit() {
            return Some(0x60 + (rest.as_bytes()[0] - b'0') as u16);
        }
        return match rest {
            "multiply" | "mul" | "*" => Some(0x6A),
            "add" | "plus" | "+" => Some(0x6B),
            "subtract" | "minus" | "-" => Some(0x6D),
            "decimal" | "dot" | "." => Some(0x6E),
            "divide" | "slash" | "/" => Some(0x6F),
            _ => None,
        };
    }
    // Fallback names used for keys without a friendly name, e.g. "VK_90".
    if let Some(hex) = lower.strip_prefix("vk_") {
        if let Ok(vk) = u16::from_str_radix(hex, 16) {
            if vk != 0 {
                return Some(vk);
            }
        }
    }
    let upper = name.to_ascii_uppercase();
    if upper.starts_with('F') && upper.len() <= 3 {
        if let Ok(n) = upper[1..].parse::<u16>() {
            if (1..=24).contains(&n) {
                return Some(0x70 + n - 1);
            }
        }
    }
    Some(match lower.as_str() {
        "space" => 0x20,
        "tab" => 0x09,
        "enter" | "return" => 0x0D,
        "esc" | "escape" => 0x1B,
        "backspace" => 0x08,
        "delete" | "del" => 0x2E,
        "insert" | "ins" => 0x2D,
        "home" => 0x24,
        "end" => 0x23,
        "pageup" | "pgup" => 0x21,
        "pagedown" | "pgdn" => 0x22,
        "up" => 0x26,
        "down" => 0x28,
        "left" => 0x25,
        "right" => 0x27,
        "minus" => 0xBD,
        "equal" => 0xBB,
        "comma" => 0xBC,
        "period" => 0xBE,
        "slash" => 0xBF,
        "backslash" => 0xDC,
        "semicolon" => 0xBA,
        "quote" => 0xDE,
        "bracketleft" => 0xDB,
        "bracketright" => 0xDD,
        "backquote" => 0xC0,
        "pause" => 0x13,
        "printscreen" => 0x2C,
        "medianext" => 0xB0,
        "mediaprev" => 0xB1,
        "mediastop" => 0xB2,
        "mediaplaypause" => 0xB3,
        _ => return None,
    })
}

pub fn vk_name(vk: u16) -> String {
    if (0x60..=0x69).contains(&vk) {
        return format!("Numpad{}", vk - 0x60);
    }
    if (0x30..=0x39).contains(&vk) || (0x41..=0x5A).contains(&vk) {
        return ((vk as u8) as char).to_string();
    }
    if (0x70..=0x87).contains(&vk) {
        return format!("F{}", vk - 0x70 + 1);
    }
    match vk {
        0x20 => "Space",
        0x09 => "Tab",
        0x0D => "Enter",
        0x1B => "Esc",
        0x08 => "Backspace",
        0x2E => "Delete",
        0x2D => "Insert",
        0x24 => "Home",
        0x23 => "End",
        0x21 => "PageUp",
        0x22 => "PageDown",
        0x26 => "Up",
        0x28 => "Down",
        0x25 => "Left",
        0x27 => "Right",
        0x6A => "NumpadMultiply",
        0x6B => "NumpadAdd",
        0x6D => "NumpadSubtract",
        0x6E => "NumpadDecimal",
        0x6F => "NumpadDivide",
        0xBD => "Minus",
        0xBB => "Equal",
        0xBC => "Comma",
        0xBE => "Period",
        0xBF => "Slash",
        0xDC => "Backslash",
        0xBA => "Semicolon",
        0xDE => "Quote",
        0xDB => "BracketLeft",
        0xDD => "BracketRight",
        0xC0 => "Backquote",
        0x13 => "Pause",
        0x14 => "CapsLock",
        0x2C => "PrintScreen",
        0x90 => "NumLock",
        0x91 => "ScrollLock",
        0xB0 => "MediaNext",
        0xB1 => "MediaPrev",
        0xB2 => "MediaStop",
        0xB3 => "MediaPlayPause",
        _ => return format!("VK_{vk:02X}"),
    }
    .to_string()
}

#[derive(Clone)]
pub struct Settings {
    pub minimize_to_tray: bool,
    pub close_to_tray: bool,
    pub volume: f32,
    pub muted: bool,
    pub discord_enabled: bool,
    pub discord_show_title: bool,
    pub discord_show_artist: bool,
    pub discord_show_progress: bool,
    pub discord_privacy: bool,
    pub discord_status_mode: u8,
    pub discord_card_mode: u8,
    pub repeat: u8,
    pub hotkeys: [Hotkey; 7],
    /// Last folder chosen with "Add folder" / "Change Music Folder".
    pub music_folder: String,
    pub output_device_id: String,
}

impl Default for Settings {
    fn default() -> Self {
        let mut hotkeys = [Hotkey::NONE; 7];
        let key = |vk: u16| Hotkey {
            ctrl: false,
            alt: false,
            shift: false,
            win: false,
            vk,
        };
        // Numpad digits keep their old keys. Numpad Add (show / hide window)
        // sends the same key with NumLock on or off.
        let defaults: [(Action, u16); 7] = [
            (Action::PlayPause, 0x60),      // Numpad 0
            (Action::Previous, 0x61),       // Numpad 1
            (Action::Next, 0x63),           // Numpad 3
            (Action::VolumeDown, 0x64),     // Numpad 4
            (Action::VolumeUp, 0x66),       // Numpad 6
            (Action::Repeat, 0x69),         // Numpad 9
            (Action::ToggleWindow, 0x6B),   // Numpad Add
        ];
        for (action, vk) in defaults {
            hotkeys[action.index()] = key(vk);
        }
        Self {
            minimize_to_tray: false,
            close_to_tray: false,
            volume: 1.0,
            muted: false,
            discord_enabled: false,
            discord_show_title: true,
            discord_show_artist: true,
            discord_show_progress: true,
            discord_privacy: false,
            discord_status_mode: 0,
            discord_card_mode: 0,
            repeat: 0,
            hotkeys,
            music_folder: String::new(),
            output_device_id: String::new(),
        }
    }
}

/// Portable settings file, kept next to the executable.
fn portable_path() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|d| d.join("DeltaPlayerz.settings.txt")))
}

/// Old per-user location, used only when the app folder is read-only.
fn legacy_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .map(|d| PathBuf::from(d).join("DeltaPlayerz").join("settings.txt"))
}

fn write_file(p: &PathBuf, text: &str) -> bool {
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    std::fs::write(p, text).is_ok()
}

impl Settings {
    pub fn load() -> Self {
        let mut s = Settings::default();
        let portable = portable_path().filter(|p| p.is_file());
        let legacy = legacy_path().filter(|p| p.is_file());
        let Some(p) = portable.or(legacy) else {
            return s;
        };
        let Ok(text) = std::fs::read_to_string(p) else {
            return s;
        };
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let (k, v) = (k.trim(), v.trim());
            let b = |v: &str| v == "1" || v.eq_ignore_ascii_case("true");
            match k {
                "minimize_to_tray" => s.minimize_to_tray = b(v),
                "close_to_tray" => s.close_to_tray = b(v),
                "volume" => {
                    if let Ok(x) = v.parse::<f32>() {
                        s.volume = x.clamp(0.0, 1.0);
                    }
                }
                "muted" => s.muted = b(v),
                "discord_enabled" => s.discord_enabled = b(v),
                "discord_show_title" => s.discord_show_title = b(v),
                "discord_show_artist" => s.discord_show_artist = b(v),
                "discord_show_progress" => s.discord_show_progress = b(v),
                "discord_privacy" => s.discord_privacy = b(v),
                "discord_status_mode" => if let Ok(x) = v.parse::<u8>() { s.discord_status_mode = x.min(1); },
                "discord_card_mode" => if let Ok(x) = v.parse::<u8>() { s.discord_card_mode = x.min(2); },
                "repeat" => {
                    if let Ok(x) = v.parse::<u8>() {
                        s.repeat = x.min(2);
                    }
                }
                "music_folder" => s.music_folder = v.to_string(),
                "output_device_id" => s.output_device_id = v.to_string(),
                _ if k.starts_with("hotkey.") => {
                    let key = &k["hotkey.".len()..];
                    if let Some(act) = ACTIONS.iter().find(|a| a.key() == key) {
                        if let Some(hk) = Hotkey::parse(v) {
                            s.hotkeys[act.index()] = hk;
                        }
                    }
                }
                _ => {}
            }
        }
        s
    }

    pub fn save(&self) {
        let mut out = String::new();
        out.push_str("# DeltaPlayerz settings\n");
        out.push_str(&format!("minimize_to_tray={}\n", self.minimize_to_tray as u8));
        out.push_str(&format!("close_to_tray={}\n", self.close_to_tray as u8));
        out.push_str(&format!("volume={:.3}\n", self.volume));
        out.push_str(&format!("muted={}\n", self.muted as u8));
        out.push_str(&format!("discord_enabled={}\n", self.discord_enabled as u8));
        out.push_str(&format!("discord_show_title={}\n", self.discord_show_title as u8));
        out.push_str(&format!("discord_show_artist={}\n", self.discord_show_artist as u8));
        out.push_str(&format!("discord_show_progress={}\n", self.discord_show_progress as u8));
        out.push_str(&format!("discord_privacy={}\n", self.discord_privacy as u8));
        out.push_str(&format!("discord_status_mode={}\n", self.discord_status_mode.min(1)));
        out.push_str(&format!("discord_card_mode={}\n", self.discord_card_mode.min(2)));
        out.push_str(&format!("repeat={}\n", self.repeat.min(2)));
        out.push_str(&format!("music_folder={}\n", self.music_folder));
        out.push_str(&format!("output_device_id={}\n", self.output_device_id));
        for a in ACTIONS {
            out.push_str(&format!("hotkey.{}={}\n", a.key(), self.hotkeys[a.index()].format()));
        }
        // Portable: the file lives next to the exe. If that folder is not
        // writable (for example Program Files), use the old per-user path.
        if let Some(p) = portable_path() {
            if write_file(&p, &out) {
                return;
            }
        }
        if let Some(p) = legacy_path() {
            write_file(&p, &out);
        }
    }
}
