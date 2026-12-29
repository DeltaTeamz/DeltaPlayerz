use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS,
};

use crate::settings::{Action, Hotkey, ACTIONS};

const MOD_NOREPEAT: u32 = 0x4000;

#[derive(Clone, PartialEq, Debug)]
pub enum Registration {
    Registered,
    Disabled,
    Duplicate(Action),
    Conflict,
}

impl Registration {
    /// Short text for the settings window. Empty when all is well.
    pub fn status_text(&self) -> &'static str {
        match self {
            Registration::Registered => "",
            Registration::Disabled => "Disabled",
            Registration::Duplicate(_) => "Duplicate binding",
            Registration::Conflict => "In use by another app",
        }
    }
}

/// Hotkey IDs sent in WM_HOTKEY. Primary IDs are 1..=ACTIONS.len(), one per
/// action. Alternate IDs (NumLock off) start at 65, one per action.
pub const ALT_ID_BASE: i32 = 65;

/// The virtual key that the numpad sends for the same physical key while
/// NumLock is off. Windows sends navigation keys instead of VK_NUMPAD0..9.
fn numlock_off_vk(vk: u16) -> Option<u16> {
    Some(match vk {
        0x60 => 0x2D, // Numpad 0 -> Insert
        0x61 => 0x23, // Numpad 1 -> End
        0x62 => 0x28, // Numpad 2 -> Down
        0x63 => 0x22, // Numpad 3 -> Page Down
        0x65 => 0x0C, // Numpad 5 -> Clear
        // Numpad 4 -> Left and Numpad 6 -> Right are intentionally omitted:
        // registering them would make the normal Left/Right arrow keys trigger
        // hotkeys whenever a Numpad 4/6 binding is used.
        0x67 => 0x24, // Numpad 7 -> Home
        0x68 => 0x26, // Numpad 8 -> Up
        0x69 => 0x21, // Numpad 9 -> Page Up
        0x6E => 0x2E, // Numpad Decimal -> Delete
        _ => return None,
    })
}

/// Keys that only switch a lock state. They cannot be bound as hotkeys and
/// must not end a key capture (the user may press NumLock while binding).
fn is_lock_key(vk: u16) -> bool {
    matches!(vk, 0x14 | 0x90 | 0x91) // Caps Lock, Num Lock, Scroll Lock
}

/// Unregister every DeltaPlayerz hotkey. Used while a key is captured in the
/// Settings window, so a bound key reaches the Settings window as a normal
/// key press and does not run its action.
pub unsafe fn unregister_all(hwnd: HWND) {
    for i in 0..ACTIONS.len() as i32 {
        let _ = UnregisterHotKey(hwnd, i + 1);
        let _ = UnregisterHotKey(hwnd, ALT_ID_BASE + i);
    }
}

/// Unregister all old hotkeys and register the given bindings.
///
/// A Numpad digit binding also gets an alternate registration for the key
/// Windows sends while NumLock is off, so the hotkey keeps working. The
/// alternate is skipped when another binding already owns that key.
pub unsafe fn apply(hwnd: HWND, hotkeys: &[Hotkey]) -> Vec<Registration> {
    unregister_all(hwnd);

    let mut result: Vec<Registration> = vec![Registration::Disabled; hotkeys.len()];
    for (i, hk) in hotkeys.iter().enumerate() {
        if hk.is_none() || is_lock_key(hk.vk) {
            continue;
        }
        // Duplicate inside DeltaPlayerz: the first binding wins.
        if let Some(j) = hotkeys[..i].iter().position(|h| h == hk) {
            result[i] = Registration::Duplicate(ACTIONS[j]);
            continue;
        }
        let mods = HOT_KEY_MODIFIERS(hk.mods() | MOD_NOREPEAT);
        match RegisterHotKey(hwnd, i as i32 + 1, mods, hk.vk as u32) {
            Ok(()) => result[i] = Registration::Registered,
            // The key is already registered by another application.
            Err(_) => result[i] = Registration::Conflict,
        }
    }

    // Second pass: NumLock-off alternates. Failure here is not an error,
    // because the primary binding still works with NumLock on.
    for (i, hk) in hotkeys.iter().enumerate() {
        if result[i] != Registration::Registered {
            continue;
        }
        if let Some(alt_vk) = numlock_off_vk(hk.vk) {
            let mods = HOT_KEY_MODIFIERS(hk.mods() | MOD_NOREPEAT);
            let _ = RegisterHotKey(hwnd, ALT_ID_BASE + i as i32, mods, alt_vk as u32);
        }
    }
    result
}
