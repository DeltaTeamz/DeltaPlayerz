use std::cell::Cell;
use std::ffi::c_void;
use std::rc::Rc;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWINDOWATTRIBUTE};
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, ODS_SELECTED, ODS_FOCUS};

use crate::controls;
use crate::audio;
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

const CLIENT_W: i32 = 620;
const CLIENT_H: i32 = 670;

const ID_MIN_TRAY: i32 = 101;
const ID_CLOSE_TRAY: i32 = 102;
const ID_DISCORD_ENABLE: i32 = 111;
const ID_DISCORD_TITLE: i32 = 112;
const ID_DISCORD_ARTIST: i32 = 113;
const ID_DISCORD_PROGRESS: i32 = 114;
const ID_DISCORD_PRIVACY: i32 = 115;
const ID_DISCORD_STATUS_MODE: i32 = 116;
const ID_DISCORD_CARD_MODE: i32 = 117;
const ID_HOTKEY_RESET: i32 = 150;
const ID_ADD_FOLDER: i32 = 160;
const ID_OUTPUT_DEVICE: i32 = 161;
const ID_DONE: i32 = 1;
const ID_HOTKEY_BASE: i32 = 200;
const ID_STATUS_BASE: i32 = 300;

const WS_CHILD_VISIBLE: u32 = WS_CHILD.0 | WS_VISIBLE.0;
const BS_AUTOCHECKBOX: u32 = 0x3;
const BS_PUSHBUTTON: u32 = 0xB; // BS_OWNERDRAW

struct SettingsUi {
    app: Rc<App>,
    capturing: Cell<Option<usize>>,
    bg_brush: HBRUSH,
    body: HFONT,
    heading: HFONT,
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
    let dark: i32 = 1;
    let _ = DwmSetWindowAttribute(hwnd, DWMWINDOWATTRIBUTE(20), &dark as *const _ as *const c_void, std::mem::size_of_val(&dark) as u32);
    if hwnd.0.is_null() {
        return;
    }

    let face = wide("Segoe UI");
    let font = |size, weight| CreateFontW(size, 0, 0, 0, weight, 0, 0, 0,
        DEFAULT_CHARSET.0 as u32, 0, 0, CLEARTYPE_QUALITY.0 as u32, 0, PCWSTR(face.as_ptr()));
    let ui = Box::new(SettingsUi {
        app: app.clone(),
        capturing: Cell::new(None),
        bg_brush,
        body: font(-15, 400),
        heading: font(-19, 600),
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
        let font = (*ui_of(parent)).body;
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

unsafe fn heading(hwnd: HWND, text: &str, y: i32) {
    let title = add_control(hwnd, "STATIC", text, 0, 24, y, 320, 26, 0);
    SendMessageW(title, WM_SETFONT, WPARAM((*ui_of(hwnd)).heading.0 as usize), LPARAM(1));
}

unsafe fn populate(hwnd: HWND, app: &Rc<App>) {
    heading(hwnd, "Playback && tray", 17);
    checkbox(hwnd, "Minimize to tray", 24, 50, 177, ID_MIN_TRAY);
    checkbox(hwnd, "Close to tray", 212, 50, 166, ID_CLOSE_TRAY);
    let folder_button = if app.settings.borrow().music_folder.trim().is_empty() {
        "Add Music Folder"
    } else {
        "Change Music Player"
    };
    push_button(hwnd, folder_button, 402, 28, 194, 36, ID_ADD_FOLDER);
    static_text(hwnd, "Audio output", 24, 78, 110, 22);
    let output_name = audio::output_devices().into_iter()
        .find(|(id, _)| *id == app.settings.borrow().output_device_id)
        .map(|(_, name)| name)
        .unwrap_or_else(|| "Windows default output".to_string());
    push_button(hwnd, &output_name, 150, 74, 446, 34, ID_OUTPUT_DEVICE);

    heading(hwnd, "Discord Rich Presence", 128);
    checkbox(hwnd, "Enable presence", 24, 162, 186, ID_DISCORD_ENABLE);
    checkbox(hwnd, "Privacy mode", 222, 162, 180, ID_DISCORD_PRIVACY);
    checkbox(hwnd, "Show title", 24, 191, 180, ID_DISCORD_TITLE);
    checkbox(hwnd, "Show artist", 222, 191, 170, ID_DISCORD_ARTIST);
    checkbox(hwnd, "Show progress", 410, 191, 186, ID_DISCORD_PROGRESS);
    static_text(hwnd, "Listening to", 24, 218, 120, 22);
    push_button(hwnd, "Artist", 150, 215, 120, 28, ID_DISCORD_STATUS_MODE);
    static_text(hwnd, "Card title", 300, 218, 90, 22);
    push_button(hwnd, "DeltaPlayerz", 396, 215, 170, 28, ID_DISCORD_CARD_MODE);

    heading(hwnd, "Global hotkeys", 260);
    static_text(hwnd, "Select a shortcut and press keys. Esc cancels. Delete clears.", 24, 290, 572, 24);
    for (i, action) in ACTIONS.iter().enumerate() {
        let y = 322 + i as i32 * 38;
        static_text(hwnd, action.label(), 24, y + 6, 164, 24);
        push_button(hwnd, "None", 193, y, 186, 32, ID_HOTKEY_BASE + i as i32);
        add_control(hwnd, "STATIC", "", 0, 396, y + 6, 210, 24, ID_STATUS_BASE + i as i32);
    }
    push_button(hwnd, "Reset shortcuts", 24, 603, 164, 34, ID_HOTKEY_RESET);
    push_button(hwnd, "Done", 480, 603, 116, 34, ID_DONE);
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
    let folder_button = if s.music_folder.trim().is_empty() {
        "Add Music Folder"
    } else {
        "Change Music Player"
    };
    set_text(get_dlg(sh, ID_ADD_FOLDER), folder_button);
    let output_name = audio::output_devices().into_iter()
        .find(|(id, _)| *id == s.output_device_id)
        .map(|(_, name)| name)
        .unwrap_or_else(|| "Windows default output".to_string());
    set_text(get_dlg(sh, ID_OUTPUT_DEVICE), &output_name);
    set_check(sh, ID_MIN_TRAY, s.minimize_to_tray);
    set_check(sh, ID_CLOSE_TRAY, s.close_to_tray);
    set_check(sh, ID_DISCORD_ENABLE, s.discord_enabled);
    set_check(sh, ID_DISCORD_TITLE, s.discord_show_title);
    set_check(sh, ID_DISCORD_ARTIST, s.discord_show_artist);
    set_check(sh, ID_DISCORD_PROGRESS, s.discord_show_progress);
    set_check(sh, ID_DISCORD_PRIVACY, s.discord_privacy);
    set_text(get_dlg(sh, ID_DISCORD_STATUS_MODE), if s.discord_status_mode == 1 { "Song" } else { "Artist" });
    set_text(get_dlg(sh, ID_DISCORD_CARD_MODE), match s.discord_card_mode { 1 => "Song", 2 => "Artist", _ => "DeltaPlayerz" });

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
        WM_DRAWITEM if wparam.0 != 0 && !ui_of(hwnd).is_null() => {
            let item = &*(lparam.0 as *const DRAWITEMSTRUCT);
            let ui = &*ui_of(hwnd);
            let mut buf = [0u16; 100];
            let len = GetWindowTextW(item.hwndItem, &mut buf);
            let label = String::from_utf16_lossy(&buf[..len as usize]);
            let active = item.CtlID == ID_DONE as u32 ||
                ui.capturing.get().is_some_and(|i| item.CtlID == ID_HOTKEY_BASE as u32 + i as u32);
            let dc = item.hDC;
            controls::fill(dc, &item.rcItem, controls::BG);
            SetBkMode(dc, TRANSPARENT);
            controls::button(dc, &item.rcItem, &label, ui.body, active ^ (item.itemState.0 & ODS_SELECTED.0 != 0));
            if item.itemState.0 & ODS_FOCUS.0 != 0 {
                let _ = DrawFocusRect(dc, &item.rcItem);
            }
            LRESULT(1)
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
            let ptr = ui_of(hwnd);
            if !ptr.is_null() {
                let ui = &*ptr;
                let hdc = HDC(wparam.0 as *mut c_void);
                let id = GetDlgCtrlID(HWND(lparam.0 as *mut _));
                SetTextColor(hdc, if id >= ID_STATUS_BASE { controls::rgb(247, 183, 115) } else { controls::TEXT });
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
                handle_command(hwnd, ui, app, id, (wparam.0 >> 16) as u16);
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
                let _ = DeleteObject(HGDIOBJ(ui.body.0));
                let _ = DeleteObject(HGDIOBJ(ui.heading.0));
                ui.app.settings_hwnd.set(0);
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn handle_command(hwnd: HWND, ui: &SettingsUi, app: &Rc<App>, id: i32, _notify: u16) {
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
        ID_DISCORD_STATUS_MODE => {
            app.change_settings(|s| s.discord_status_mode = (s.discord_status_mode + 1) % 2);
            app.update_discord();
            refresh(app);
        }
        ID_DISCORD_CARD_MODE => {
            app.change_settings(|s| s.discord_card_mode = (s.discord_card_mode + 1) % 3);
            app.update_discord();
            refresh(app);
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
        }
        ID_OUTPUT_DEVICE => {
            let devices = audio::output_devices();
            let current = app.settings.borrow().output_device_id.clone();
            let index = devices.iter().position(|(id, _)| *id == current).unwrap_or(0);
            let next = (index + 1) % devices.len().max(1);
            if let Some((id, _)) = devices.get(next) {
                app.change_settings(|s| s.output_device_id = id.clone());
                app.send(crate::state::Command::SetOutput(id.clone()));
                refresh(app);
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
