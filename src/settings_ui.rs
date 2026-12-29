use std::cell::Cell;
use std::ffi::c_void;
use std::rc::Rc;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateSolidBrush, DeleteObject, GetStockObject, SetBkColor, SetTextColor, UpdateWindow,
    DEFAULT_GUI_FONT, HDC, HBRUSH, HGDIOBJ,
};

use crate::controls;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, SetFocus, VK_BACK, VK_CONTROL, VK_DELETE, VK_ESCAPE, VK_LWIN, VK_MENU, VK_RWIN,
    VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::HMENU;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::app::App;
use crate::hotkeys::Registration;
use crate::settings::{Action, Hotkey, ACTIONS};

const CLIENT_W: i32 = 580;
const CLIENT_H: i32 = 510;

const ID_MIN_TRAY: i32 = 101;
const ID_CLOSE_TRAY: i32 = 102;
const ID_DISCORD_ENABLE: i32 = 111;
const ID_DISCORD_TITLE: i32 = 112;
const ID_DISCORD_ARTIST: i32 = 113;
const ID_DISCORD_PROGRESS: i32 = 114;
const ID_DISCORD_PRIVACY: i32 = 115;
const ID_HOTKEY_RESET: i32 = 150;
const ID_ADD_FOLDER: i32 = 160;
const ID_DONE: i32 = 1;
const ID_HOTKEY_BASE: i32 = 200;
const ID_STATUS_BASE: i32 = 300;

const WS_CHILD_VISIBLE: u32 = WS_CHILD.0 | WS_VISIBLE.0;
const BS_AUTOCHECKBOX: u32 = 0x3;
const BS_PUSHBUTTON: u32 = 0x0;

struct SettingsUi {
    app: Rc<App>,
    capturing: Cell<Option<usize>>,
    bg_brush: HBRUSH,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn class_name() -> Vec<u16> {
    wide("DeltaPlayerzSettings")
}

pub unsafe fn open(app: &Rc<App>) {
    let existing = HWND(app.settings_hwnd.get() as *mut c_void);
    if !existing.0.is_null() {
        let _ = ShowWindow(existing, SW_SHOW);
        let _ = SetForegroundWindow(existing);
        refresh(app);
        return;
    }

    let bg_brush = CreateSolidBrush(controls::BG);
    let instance = match GetModuleHandleW(None) {
        Ok(i) => i,
        Err(_) => return,
    };
    let class = class_name();
    let wc = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(settings_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: HINSTANCE(instance.0),
        hIcon: HICON(std::ptr::null_mut()),
        hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
        hbrBackground: bg_brush,
        lpszMenuName: PCWSTR::null(),
        lpszClassName: PCWSTR(class.as_ptr()),
    };
    RegisterClassW(&wc);

    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU;
    let mut rc = RECT {
        left: 0,
        top: 0,
        right: CLIENT_W,
        bottom: CLIENT_H,
    };
    let _ = AdjustWindowRectEx(&mut rc, style, false, WINDOW_EX_STYLE(0));
    let title = wide("Settings - DeltaPlayerz");
    let hwnd = match CreateWindowExW(
        WINDOW_EX_STYLE(0),
        PCWSTR(class.as_ptr()),
        PCWSTR(title.as_ptr()),
        style,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        rc.right - rc.left,
        rc.bottom - rc.top,
        None,
        None,
        HINSTANCE(instance.0),
        None,
    ) {
        Ok(h) => h,
        Err(_) => return,
    };
    if hwnd.0.is_null() {
        return;
    }

    let ui = Box::new(SettingsUi {
        app: app.clone(),
        capturing: Cell::new(None),
        bg_brush,
    });
    SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(ui) as isize);
    app.settings_hwnd.set(hwnd.0 as isize);

    populate(hwnd, app);
    refresh(app);
    let _ = ShowWindow(hwnd, SW_SHOW);
    let _ = UpdateWindow(hwnd);
}

unsafe fn add_control(
    parent: HWND,
    class: &str,
    label: &str,
    style: u32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    id: i32,
) -> HWND {
    let class_w = wide(class);
    let label_w = wide(label);
    let instance = GetModuleHandleW(None).unwrap_or_default();
    let hwnd = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        PCWSTR(class_w.as_ptr()),
        PCWSTR(label_w.as_ptr()),
        WINDOW_STYLE(WS_CHILD_VISIBLE | style),
        x,
        y,
        w,
        h,
        parent,
        HMENU(id as usize as *mut c_void),
        HINSTANCE(instance.0),
        None,
    )
    .unwrap_or_default();
    if !hwnd.0.is_null() {
        let font = GetStockObject(DEFAULT_GUI_FONT);
        SendMessageW(hwnd, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
    }
    hwnd
}

unsafe fn checkbox(parent: HWND, label: &str, x: i32, y: i32, w: i32, id: i32) {
    add_control(parent, "BUTTON", label, BS_AUTOCHECKBOX | WS_TABSTOP.0, x, y, w, 22, id);
}

unsafe fn push_button(parent: HWND, label: &str, x: i32, y: i32, w: i32, h: i32, id: i32) {
    add_control(parent, "BUTTON", label, BS_PUSHBUTTON | WS_TABSTOP.0, x, y, w, h, id);
}

unsafe fn static_text(parent: HWND, label: &str, x: i32, y: i32, w: i32, h: i32) {
    add_control(parent, "STATIC", label, 0, x, y, w, h, 0);
}

unsafe fn group_box(parent: HWND, label: &str, x: i32, y: i32, w: i32, h: i32) {
    add_control(parent, "BUTTON", label, 0x7 /* BS_GROUPBOX */, x, y, w, h, 0);
}

unsafe fn populate(hwnd: HWND, app: &Rc<App>) {
    // General
    checkbox(hwnd, "Minimize to tray", 16, 16, 300, ID_MIN_TRAY);
    checkbox(hwnd, "Close to tray", 16, 42, 300, ID_CLOSE_TRAY);

    // Discord Rich Presence
    group_box(hwnd, "Discord Rich Presence", 12, 76, CLIENT_W - 24, 122);
    checkbox(hwnd, "Enable Discord Rich Presence", 28, 100, 400, ID_DISCORD_ENABLE);
    checkbox(hwnd, "Show song title", 28, 124, 260, ID_DISCORD_TITLE);
    checkbox(hwnd, "Show artist", 300, 124, 240, ID_DISCORD_ARTIST);
    checkbox(hwnd, "Show playback progress", 28, 148, 260, ID_DISCORD_PROGRESS);
    checkbox(hwnd, "Privacy mode (hide the current song)", 28, 172, 420, ID_DISCORD_PRIVACY);

    // Add / change music folder (top right).
    let folder_label = if app.settings.borrow().music_folder.is_empty() {
        "Add folder".to_string()
    } else {
        "Change Music Folder".to_string()
    };
    push_button(hwnd, &folder_label, CLIENT_W - 136, 16, 120, 25, ID_ADD_FOLDER);

    // Hotkeys
    static_text(hwnd, "Global hotkeys", 16, 212, 200, 20);
    static_text(
        hwnd,
        "Click a binding, then press the keys. Esc cancels. Delete disables. Numpad keys also work with NumLock off.",
        16,
        234,
        CLIENT_W - 32,
        20,
    );
    for (i, action) in ACTIONS.iter().enumerate() {
        let y = 258 + i as i32 * 25;
        static_text(hwnd, action.label(), 16, y + 3, 150, 20);
        push_button(hwnd, "None", 170, y, 200, 22, ID_HOTKEY_BASE + i as i32);
        add_control(hwnd, "STATIC", "", 0, 380, y + 3, 190, 20, ID_STATUS_BASE + i as i32);
    }

    let buttons_y = CLIENT_H - 36;
    push_button(hwnd, "Reset hotkeys to defaults", 170, buttons_y, 200, 25, ID_HOTKEY_RESET);
    push_button(hwnd, "Done", CLIENT_W - 110, buttons_y, 94, 25, ID_DONE);
}

fn set_text(hwnd: HWND, text: &str) {
    if hwnd.0.is_null() {
        return;
    }
    let w = wide(text);
    unsafe {
        let _ = SetWindowTextW(hwnd, PCWSTR(w.as_ptr()));
    }
}

fn set_check(hwnd: HWND, id: i32, on: bool) {
    unsafe {
        if let Ok(c) = GetDlgItem(hwnd, id) {
            SendMessageW(c, BM_SETCHECK, WPARAM(if on { 1 } else { 0 }), LPARAM(0));
        }
    }
}

fn get_check(hwnd: HWND, id: i32) -> bool {
    unsafe {
        match GetDlgItem(hwnd, id) {
            Ok(c) => SendMessageW(c, BM_GETCHECK, WPARAM(0), LPARAM(0)).0 & 1 != 0,
            Err(_) => false,
        }
    }
}

/// Sync every control with the stored settings and hotkey status.
pub unsafe fn refresh(app: &App) {
    let sh = HWND(app.settings_hwnd.get() as *mut c_void);
    if sh.0.is_null() {
        return;
    }
    let s = app.settings.borrow().clone();
    set_check(sh, ID_MIN_TRAY, s.minimize_to_tray);
    set_check(sh, ID_CLOSE_TRAY, s.close_to_tray);
    set_check(sh, ID_DISCORD_ENABLE, s.discord_enabled);
    set_check(sh, ID_DISCORD_TITLE, s.discord_show_title);
    set_check(sh, ID_DISCORD_ARTIST, s.discord_show_artist);
    set_check(sh, ID_DISCORD_PROGRESS, s.discord_show_progress);
    set_check(sh, ID_DISCORD_PRIVACY, s.discord_privacy);

    let capturing = {
        let ptr = GetWindowLongPtrW(sh, GWLP_USERDATA) as *const SettingsUi;
        if ptr.is_null() {
            None
        } else {
            (*ptr).capturing.get()
        }
    };
    let status = app.hotkey_status.borrow();
    for (i, action) in ACTIONS.iter().enumerate() {
        let bind = get_dlg(sh, ID_HOTKEY_BASE + i as i32);
        let label = if capturing == Some(i) {
            "Press keys...".to_string()
        } else {
            s.hotkeys[i].format()
        };
        set_text(bind, &label);
        let text = match status.get(i) {
            Some(Registration::Duplicate(other)) => format!("Duplicate of {}", other.label()),
            Some(r) => r.status_text().to_string(),
            None => String::new(),
        };
        let stat = get_dlg(sh, ID_STATUS_BASE + i as i32);
        set_text(stat, &text);
        let _ = action;
    }
}

unsafe fn get_dlg(parent: HWND, id: i32) -> HWND {
    GetDlgItem(parent, id).unwrap_or_default()
}

unsafe fn ui_of(hwnd: HWND) -> *const SettingsUi {
    GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const SettingsUi
}

unsafe extern "system" fn settings_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
            let ptr = ui_of(hwnd);
            if !ptr.is_null() {
                let ui = &*ptr;
                let hdc = HDC(wparam.0 as *mut c_void);
                SetTextColor(hdc, controls::TEXT);
                SetBkColor(hdc, controls::BG);
                return LRESULT(ui.bg_brush.0 as isize);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            let ptr = ui_of(hwnd);
            if !ptr.is_null() {
                let ui = &*ptr;
                let app = &ui.app;
                handle_command(hwnd, ui, app, id);
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            let ptr = ui_of(hwnd);
            if !ptr.is_null() {
                let ui = &*ptr;
                if ui.capturing.get().is_some() {
                    ui.capturing.set(None);
                    ui.app.apply_hotkeys();
                }
            }
            let _ = ShowWindow(hwnd, SW_HIDE);
            LRESULT(0)
        }
        WM_ACTIVATE => {
            // Clicking another window cancels the capture and restores hotkeys,
            // so they never stay suspended when Settings loses focus.
            let ptr = ui_of(hwnd);
            if !ptr.is_null() {
                let ui = &*ptr;
                if (wparam.0 & 0xFFFF) == 0 && ui.capturing.get().is_some() {
                    ui.capturing.set(None);
                    ui.app.apply_hotkeys();
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_DESTROY => {
            let ptr = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) as *mut SettingsUi;
            if !ptr.is_null() {
                let ui = Box::from_raw(ptr);
                let _ = DeleteObject(HGDIOBJ(ui.bg_brush.0));
                ui.app.settings_hwnd.set(0);
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn handle_command(hwnd: HWND, ui: &SettingsUi, app: &Rc<App>, id: i32) {
    match id {
        ID_MIN_TRAY => {
            let on = get_check(hwnd, id);
            app.change_settings(|s| s.minimize_to_tray = on);
        }
        ID_CLOSE_TRAY => {
            let on = get_check(hwnd, id);
            app.change_settings(|s| s.close_to_tray = on);
        }
        ID_DISCORD_ENABLE => {
            let on = get_check(hwnd, id);
            app.change_settings(|s| s.discord_enabled = on);
            app.update_discord();
        }
        ID_DISCORD_TITLE => {
            let on = get_check(hwnd, id);
            app.change_settings(|s| s.discord_show_title = on);
            app.update_discord();
        }
        ID_DISCORD_ARTIST => {
            let on = get_check(hwnd, id);
            app.change_settings(|s| s.discord_show_artist = on);
            app.update_discord();
        }
        ID_DISCORD_PROGRESS => {
            let on = get_check(hwnd, id);
            app.change_settings(|s| s.discord_show_progress = on);
            app.update_discord();
        }
        ID_DISCORD_PRIVACY => {
            let on = get_check(hwnd, id);
            app.change_settings(|s| s.discord_privacy = on);
            app.update_discord();
        }
        ID_HOTKEY_RESET => {
            ui.capturing.set(None);
            app.change_settings(|s| s.hotkeys = crate::settings::Settings::default().hotkeys);
            app.apply_hotkeys();
        }
        ID_ADD_FOLDER => {
            if ui.capturing.get().is_some() {
                ui.capturing.set(None);
                app.apply_hotkeys();
            }
            app.open_folder_dialog();
            let label = if app.settings.borrow().music_folder.is_empty() {
                "Add folder"
            } else {
                "Change Music Folder"
            };
            if let Ok(b) = GetDlgItem(hwnd, ID_ADD_FOLDER) {
                let w = wide(label);
                let _ = SetWindowTextW(b, PCWSTR(w.as_ptr()));
            }
        }
        id if (ID_HOTKEY_BASE..ID_HOTKEY_BASE + ACTIONS.len() as i32).contains(&id) => {
            let idx = (id - ID_HOTKEY_BASE) as usize;
            ui.capturing.set(Some(idx));
            // Suspend global hotkeys while binding, so a bound key (for example
            // Numpad 3) reaches this window as a key press and runs no action.
            app.suspend_hotkeys();
            let btn = get_dlg(hwnd, id);
            if !btn.0.is_null() {
                let _ = SetFocus(btn);
            }
            refresh(app);
        }
        ID_DONE | 2 => {
            if ui.capturing.get().is_some() {
                ui.capturing.set(None);
                app.apply_hotkeys();
            }
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
        _ => {}
    }
}

/// Map the physical scan code of a numpad key to its virtual key. This makes
/// capture give Numpad 0-9 and Numpad Decimal even when NumLock is off (Windows
/// then sends navigation keys such as End or Delete). Extended keys (the
/// separate navigation cluster and Numpad Divide) return None.
fn numpad_vk(scan: u16, extended: bool) -> Option<u16> {
    if extended {
        return None;
    }
    Some(match scan {
        0x52 => 0x60, // Numpad 0
        0x4F => 0x61, // Numpad 1
        0x50 => 0x62, // Numpad 2
        0x51 => 0x63, // Numpad 3
        0x4B => 0x64, // Numpad 4
        0x4C => 0x65, // Numpad 5
        0x4D => 0x66, // Numpad 6
        0x47 => 0x67, // Numpad 7
        0x48 => 0x68, // Numpad 8
        0x49 => 0x69, // Numpad 9
        0x53 => 0x6E, // Numpad Decimal (sends Delete when NumLock is off)
        0x37 => 0x6A, // Numpad Multiply
        0x4A => 0x6D, // Numpad Subtract
        0x4E => 0x6B, // Numpad Add
        _ => return None,
    })
}

/// Called from the message loop before dispatch. Returns true when the key
/// press was used for hotkey capture and must not be dispatched.
pub fn handle_capture(app: &Rc<App>, msg: &MSG) -> bool {
    let sh_raw = app.settings_hwnd.get();
    if sh_raw == 0 {
        return false;
    }
    if msg.message != WM_KEYDOWN && msg.message != WM_SYSKEYDOWN && msg.message != WM_HOTKEY {
        return false;
    }
    unsafe {
        let sh = HWND(sh_raw as *mut c_void);
        let ptr = ui_of(sh);
        if ptr.is_null() {
            return false;
        }
        let ui = &*ptr;
        let Some(idx) = ui.capturing.get() else {
            return false;
        };

        // While a binding is captured, swallow WM_HOTKEY so the pressed key
        // does not run its action (for example Numpad 5 must not mute).
        if msg.message == WM_HOTKEY {
            return true;
        }
        if msg.hwnd != sh && !IsChild(sh, msg.hwnd).as_bool() {
            return false;
        }

        let raw_vk = msg.wParam.0 as u16;
        // Pure modifier keys and lock keys (NumLock, CapsLock, ScrollLock) keep
        // the capture open. Switch NumLock freely while binding a numpad key.
        if matches!(raw_vk, 0x10 | 0x11 | 0x12 | 0x5B | 0x5C | 0x14 | 0x90 | 0x91) {
            return true;
        }
        if raw_vk == VK_ESCAPE.0 {
            ui.capturing.set(None);
            app.apply_hotkeys();
            return true;
        }
        let scan = ((msg.lParam.0 >> 16) & 0xFF) as u16;
        let extended = (msg.lParam.0 & (1 << 24)) != 0;
        let vk = numpad_vk(scan, extended).unwrap_or(raw_vk);
        let hk = if vk == VK_DELETE.0 || vk == VK_BACK.0 {
            Hotkey::NONE
        } else {
            Hotkey {
                ctrl: GetKeyState(VK_CONTROL.0 as i32) < 0,
                alt: GetKeyState(VK_MENU.0 as i32) < 0,
                shift: GetKeyState(VK_SHIFT.0 as i32) < 0,
                win: GetKeyState(VK_LWIN.0 as i32) < 0 || GetKeyState(VK_RWIN.0 as i32) < 0,
                vk,
            }
        };
        ui.capturing.set(None);
        app.change_settings(|s| s.hotkeys[idx] = hk);
        app.apply_hotkeys();
        true
    }
}

/// Small helper used by tests and README examples: readable text of a binding.
#[allow(dead_code)]
pub fn describe(action: Action) -> String {
    action.label().to_string()
}
