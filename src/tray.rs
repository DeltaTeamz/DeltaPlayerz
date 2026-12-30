use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_WARNING, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, LoadIconW, PostMessageW,
    SetForegroundWindow, TrackPopupMenu, IDI_APPLICATION, MENU_ITEM_FLAGS, MF_STRING, TPM_RIGHTBUTTON,
    WM_APP, WM_NULL,
};

/// Message sent to the main window for tray icon events. lparam is the event.
pub const WM_APP_TRAY: u32 = WM_APP + 2;

pub const MENU_SHOW: usize = 1001;
pub const MENU_PLAY_PAUSE: usize = 1002;
pub const MENU_PREVIOUS: usize = 1003;
pub const MENU_NEXT: usize = 1004;
pub const MENU_EXIT: usize = 1005;

fn icon_data(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut nid = NOTIFYICONDATAW::default();
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = 1;
    nid
}

fn set_tip_text(nid: &mut NOTIFYICONDATAW, tip: &str) {
    let w: Vec<u16> = tip.encode_utf16().take(nid.szTip.len() - 1).collect();
    nid.szTip[..w.len()].copy_from_slice(&w);
    nid.szTip[w.len()] = 0;
}

pub unsafe fn add(hwnd: HWND) -> bool {
    let mut nid = icon_data(hwnd);
    nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    nid.uCallbackMessage = WM_APP_TRAY;
    nid.hIcon = LoadIconW(None, IDI_APPLICATION).unwrap_or_default();
    set_tip_text(&mut nid, "DeltaPlayerz");
    Shell_NotifyIconW(NIM_ADD, &nid).as_bool()
}

/// Re-add the icon after Explorer restarts and loses notification icons.
pub unsafe fn recreate(hwnd: HWND) -> bool {
    remove(hwnd);
    add(hwnd)
}

pub unsafe fn remove(hwnd: HWND) {
    let nid = icon_data(hwnd);
    let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
}

pub unsafe fn set_tip(hwnd: HWND, tip: &str) {
    let mut nid = icon_data(hwnd);
    nid.uFlags = NIF_TIP;
    set_tip_text(&mut nid, tip);
    let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
}

fn set_text(buf: &mut [u16], text: &str) {
    let w: Vec<u16> = text.encode_utf16().take(buf.len() - 1).collect();
    buf[..w.len()].copy_from_slice(&w);
    buf[w.len()] = 0;
}

/// Show a tray balloon message (used for hotkey conflicts).
pub unsafe fn notify(hwnd: HWND, title: &str, text: &str) {
    let mut nid = icon_data(hwnd);
    nid.uFlags = NIF_INFO;
    set_text(&mut nid.szInfoTitle, title);
    set_text(&mut nid.szInfo, text);
    nid.dwInfoFlags = NIIF_WARNING;
    let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
}

/// Show the tray context menu at the cursor.
pub unsafe fn show_menu(hwnd: HWND) {
    let Ok(menu) = CreatePopupMenu() else {
        return;
    };
    let _ = AppendMenuW(menu, MF_STRING, MENU_SHOW, PCWSTR(wide("Show DeltaPlayerz").as_ptr()));
    let _ = AppendMenuW(menu, MF_STRING, MENU_PLAY_PAUSE, PCWSTR(wide("Play / Pause").as_ptr()));
    let _ = AppendMenuW(menu, MF_STRING, MENU_PREVIOUS, PCWSTR(wide("Previous track").as_ptr()));
    let _ = AppendMenuW(menu, MF_STRING, MENU_NEXT, PCWSTR(wide("Next track").as_ptr()));
    let _ = AppendMenuW(menu, MENU_ITEM_FLAGS(0x800), 0, PCWSTR::null()); // separator
    let _ = AppendMenuW(menu, MF_STRING, MENU_EXIT, PCWSTR(wide("Exit").as_ptr()));

    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    // Required so the menu closes when the user clicks elsewhere.
    let _ = SetForegroundWindow(hwnd);
    let _ = TrackPopupMenu(menu, TPM_RIGHTBUTTON, pt.x, pt.y, 0, hwnd, None);
    let _ = PostMessageW(hwnd, WM_NULL, None, None);
    let _ = DestroyMenu(menu);
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}
