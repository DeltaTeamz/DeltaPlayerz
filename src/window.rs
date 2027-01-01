use std::ffi::c_void;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWINDOWATTRIBUTE};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyState, ReleaseCapture, SetCapture, VK_CONTROL, VK_MEDIA_NEXT_TRACK, VK_MEDIA_PLAY_PAUSE,
    VK_MEDIA_PREV_TRACK, VK_MEDIA_STOP, VK_O, VK_SPACE,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::app::App;
use crate::artwork;
use crate::controls::{self, rgb};
use crate::settings::{Settings, ACTIONS};
use crate::state::{Command, PlaybackStatus, SharedView, View, WM_APP_STATUS};
use crate::tray::WM_APP_TRAY;
use crate::{hotkeys, playback, settings_ui, tray};

const CLIENT_W: i32 = 560;
const CLIENT_H: i32 = 552;

// Layout (client coordinates).
const BTN_SETTINGS: RECT = RECT { left: 448, top: 10, right: 540, bottom: 42 };
// Big "now playing" artwork at the left of the player area.
const ART_LEFT: i32 = 20;
const ART_TOP: i32 = 50;
const ART_SIZE: i32 = 150;
// Track info, progress and transport to the right of the artwork.
const INFO_LEFT: i32 = 180;
const INFO_RIGHT: i32 = 540;
const PROGRESS_X0: i32 = 180;
const PROGRESS_X1: i32 = 540;
const PROGRESS_Y: i32 = 124;
const PROGRESS_HIT: RECT = RECT { left: 180, top: 110, right: 540, bottom: 140 };
const BTN_PREV: RECT = RECT { left: 220, top: 158, right: 290, bottom: 194 };
const BTN_PLAY: RECT = RECT { left: 296, top: 158, right: 378, bottom: 194 };
const BTN_NEXT: RECT = RECT { left: 384, top: 158, right: 440, bottom: 194 };
const BTN_REPEAT: RECT = RECT { left: 446, top: 158, right: 540, bottom: 194 };
// Volume row and Add folder button.
const VOL_X0: i32 = 78;
const VOL_X1: i32 = 280;
const VOL_Y: i32 = 220;
const VOL_HIT: RECT = RECT { left: 78, top: 204, right: 280, bottom: 236 };
const BTN_MUTE: RECT = RECT { left: 342, top: 204, right: 414, bottom: 236 };
const VOLUME_TIMER: usize = 9001;
// Song list.
const LIST_LEFT: i32 = 20;
const LIST_RIGHT: i32 = 540;
const LIST_TOP: i32 = 268;
const ROW_H: i32 = 34;
const THUMB: i32 = 24;
static PAINTING: AtomicBool = AtomicBool::new(false);
static mut TASKBAR_CREATED: u32 = 0;

const VISIBLE_ROWS: usize = 8;
const LIST_BOTTOM: i32 = LIST_TOP + ROW_H * VISIBLE_ROWS as i32;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

struct UiState {
    app: Rc<App>,
    font_title: HFONT,
    font_track: HFONT,
    font_body: HFONT,
    font_button: HFONT,
    font_art: HFONT,
}

unsafe fn state_of(hwnd: HWND) -> *mut UiState {
    GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut UiState
}

pub unsafe fn run() -> Result<(), String> {
    let instance = GetModuleHandleW(None).map_err(|e| e.message())?;
    let cursor = LoadCursorW(None, IDC_ARROW).map_err(|e| e.message())?;
    let bg_brush = CreateSolidBrush(controls::BG);

    let class_name = wide("DeltaPlayerzWindow");
    let wc = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(wnd_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: HINSTANCE(instance.0),
        hIcon: HICON(std::ptr::null_mut()),
        hCursor: cursor,
        hbrBackground: bg_brush,
        lpszMenuName: PCWSTR::null(),
        lpszClassName: PCWSTR(class_name.as_ptr()),
    };
    if RegisterClassW(&wc) == 0 {
        return Err("Could not register the window class".into());
    }

    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
    let ex_style = WINDOW_EX_STYLE(0);
    let mut rc = RECT {
        left: 0,
        top: 0,
        right: CLIENT_W,
        bottom: CLIENT_H,
    };
    AdjustWindowRectEx(&mut rc, style, false, ex_style).map_err(|e| e.message())?;

    let title = wide("DeltaPlayerz");
    let hwnd = CreateWindowExW(
        ex_style,
        PCWSTR(class_name.as_ptr()),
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
    )
    .map_err(|e| e.message())?;
    let dark: i32 = 1;
    let _ = DwmSetWindowAttribute(hwnd, DWMWINDOWATTRIBUTE(20), &dark as *const _ as *const c_void, std::mem::size_of_val(&dark) as u32);
    TASKBAR_CREATED = RegisterWindowMessageW(PCWSTR(wide("TaskbarCreated").as_ptr()));

    let settings = Settings::load();
    let view: SharedView = Arc::new(Mutex::new(View {
        track: String::new(),
        artist: String::new(),
        status: PlaybackStatus::Stopped,
        duration_ms: 0,
        position_ms: 0,
        volume: settings.volume,
        muted: settings.muted,
        ended: false,
    }));
    let worker = playback::spawn(hwnd, view.clone(), settings.volume, settings.muted, settings.output_device_id.clone());
    let app = App::new(worker.sender.clone(), worker.wake_raw(), view, settings);

    let face = wide("Segoe UI");
    let make_font = |height: i32, weight: i32| -> HFONT {
        CreateFontW(
            height,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET.0 as u32,
            0,
            0,
            CLEARTYPE_QUALITY.0 as u32,
            0,
            PCWSTR(face.as_ptr()),
        )
    };
    let state = Box::new(UiState {
        app: app.clone(),
        font_title: make_font(-22, FW_SEMIBOLD.0 as i32),
        font_track: make_font(-18, FW_SEMIBOLD.0 as i32),
        font_body: make_font(-16, 400),
        font_button: make_font(-16, FW_SEMIBOLD.0 as i32),
        font_art: make_font(-64, 400),
    });
    SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(state) as isize);
    app.main_hwnd.set(hwnd.0 as isize);

    let _ = ShowWindow(hwnd, SW_SHOW);
    let _ = UpdateWindow(hwnd);

    // Tray icon, hotkeys, and optional paths from the command line.
    app.tray_added.set(tray::add(hwnd));
    app.apply_hotkeys();
    // Tell the user when another application already owns a default hotkey.
    let conflicts: Vec<String> = {
        let status = app.hotkey_status.borrow();
        let settings = app.settings.borrow();
        ACTIONS
            .iter()
            .enumerate()
            .filter(|(i, _)| {
                matches!(status.get(*i), Some(hotkeys::Registration::Conflict))
            })
            .map(|(i, a)| format!("{} ({})", a.label(), settings.hotkeys[i].format()))
            .collect()
    };
    if !conflicts.is_empty() {
        tray::notify(
            hwnd,
            "DeltaPlayerz: hotkey in use",
            &format!("Another app already uses: {}", conflicts.join(", ")),
        );
    }
    let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let had_args = !args.is_empty();
    if let Some(dir) = args.iter().find(|p| p.is_dir()) {
        // A folder argument loads all songs in it.
        app.load_folder(dir);
    } else {
        let files: Vec<PathBuf> = args.into_iter().filter(|p| p.is_file()).collect();
        if !files.is_empty() {
            let first = app.playlist.borrow_mut().add(files);
            if let Some(i) = first {
                app.play_index(i);
            }
        }
    }

    // Reopen the last chosen music folder when the app starts without args.
    if !had_args {
        let folder = app.settings.borrow().music_folder.clone();
        if !folder.is_empty() {
            let path = PathBuf::from(&folder);
            app.load_folder(&path);
        }
    }



    let mut msg = MSG::default();
    while GetMessageW(&mut msg, None, 0, 0).as_bool() {
        if settings_ui::handle_capture(&app, &msg) {
            continue;
        }
        let _ = TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }

    drop(app);
    drop(worker);
    let _ = DeleteObject(HGDIOBJ(bg_brush.0));
    Ok(())
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let state = state_of(hwnd);
    let app: Option<&App> = if state.is_null() {
        None
    } else {
        Some(&(*state).app)
    };

    match msg {
        m if m == TASKBAR_CREATED => {
            if let Some(app) = app {
                if !app.tray_added.get() || tray::recreate(hwnd) {
                    app.tray_added.set(true);
                    app.update_tray_tip();
                }
            }
            LRESULT(0)
        }
        artwork::WM_ART => {
            if let Some(app) = app {
                app.art.borrow_mut().finish();
                app.invalidate();
            }
            LRESULT(0)
        }
        crate::state::WM_FOLDER => {
            if let Some(app) = app { app.finish_folder(); }
            LRESULT(0)
        }
        crate::state::WM_PROGRESS => {
            if IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool() {
                let _ = InvalidateRect(hwnd, Some(&PROGRESS_REGION), false);
            }
            LRESULT(0)
        }
        WM_APP_STATUS => {
            if let Some(app) = app {
                app.on_view_changed();
            }
            LRESULT(0)
        }
        WM_APP_TRAY => {
            let event = (lparam.0 & 0xFFFF) as u32;
            if let Some(app) = app {
                if event == WM_LBUTTONUP || event == WM_LBUTTONDBLCLK {
                    app.show_main();
                } else if event == WM_RBUTTONUP || event == WM_CONTEXTMENU {
                    tray::show_menu(hwnd);
                }
            }
            LRESULT(0)
        }
        WM_HOTKEY => {
            let id = wparam.0 as i32;
            if let Some(app) = app {
                // IDs 1..=ACTIONS.len() are the primary bindings; IDs from
                // ALT_ID_BASE are the NumLock-off alternates of Numpad bindings.
                let idx = if (1..=ACTIONS.len() as i32).contains(&id) {
                    Some((id - 1) as usize)
                } else if (hotkeys::ALT_ID_BASE..hotkeys::ALT_ID_BASE + ACTIONS.len() as i32)
                    .contains(&id)
                {
                    Some((id - hotkeys::ALT_ID_BASE) as usize)
                } else {
                    None
                };
                if let Some(idx) = idx {
                    if matches!(ACTIONS[idx], crate::settings::Action::VolumeDown | crate::settings::Action::VolumeUp) {
                        app.held_volume.set(Some(ACTIONS[idx]));
                        let _ = SetTimer(hwnd, VOLUME_TIMER, 50, None);
                    }
                    app.run_action(ACTIONS[idx]);
                }
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as usize;
            if let Some(app) = app {
                match id {
                    tray::MENU_SHOW => app.show_main(),
                    tray::MENU_PLAY_PAUSE => app.toggle_play(),
                    tray::MENU_PREVIOUS => app.play_prev(true),
                    tray::MENU_NEXT => app.play_next(),
                    tray::MENU_EXIT => app.exit(),
                    _ => {}
                }
            }
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == VOLUME_TIMER => {
            if let Some(action) = app.and_then(|a| a.held_volume.get()) {
                let hotkey = app.unwrap().settings.borrow().hotkeys[action.index()];
                if GetAsyncKeyState(hotkey.vk as i32) < 0 {
                    app.unwrap().run_action(action);
                } else {
                    let _ = KillTimer(hwnd, VOLUME_TIMER);
                    app.unwrap().held_volume.set(None);
                }
            }
            LRESULT(0)
        }
        WM_APPCOMMAND => {
            if let Some(app) = app {
                let cmd = ((lparam.0 >> 16) & 0x0FFF) as i32;
                match cmd {
                    11 => app.play_next(),        // APPCOMMAND_MEDIA_NEXTTRACK
                    12 => app.play_prev(true),        // APPCOMMAND_MEDIA_PREVIOUSTRACK
                    13 => app.stop(),             // APPCOMMAND_MEDIA_STOP
                    14 => app.toggle_play(),      // APPCOMMAND_MEDIA_PLAY_PAUSE
                    _ => return DefWindowProcW(hwnd, msg, wparam, lparam),
                }
                return LRESULT(1);
            }
            LRESULT(0)
        }
        WM_ERASEBKGND => {
            // Painting fills the whole client area, so skip the default erase
            // to avoid flicker on repaint.
            LRESULT(1)
        }
        WM_PAINT => {
            paint(hwnd);
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if let Some(app) = app {
                let vk = wparam.0 as u16;
                if vk == VK_SPACE.0 {
                    app.toggle_play();
                } else if vk == VK_O.0 && GetKeyState(VK_CONTROL.0 as i32) < 0 {
                    app.open_folder_dialog();
                } else if vk == VK_MEDIA_PLAY_PAUSE.0 {
                    app.toggle_play();
                } else if vk == VK_MEDIA_NEXT_TRACK.0 {
                    app.play_next();
                } else if vk == VK_MEDIA_PREV_TRACK.0 {
                    app.play_prev(true);
                } else if vk == VK_MEDIA_STOP.0 {
                    app.stop();
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            if let Some(app) = app {
                let pt = point_from_lparam(lparam);
                if PtInRect(&PROGRESS_HIT, pt).as_bool() {
                    let duration = app.view.lock().unwrap_or_else(|e| e.into_inner()).duration_ms;
                    if duration > 0 {
                        app.drag_progress.set(true);
                        app.preview_ms.set(Some(x_to_ms(pt.x, duration)));
                        SetCapture(hwnd);
                        let _ = InvalidateRect(hwnd, Some(&PROGRESS_REGION), false);
                    }
                } else if PtInRect(&VOL_HIT, pt).as_bool() {
                    app.drag_volume.set(true);
                    SetCapture(hwnd);
                    app.set_volume(x_to_volume(pt.x));
                }
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            if let Some(app) = app {
                let pt = point_from_lparam(lparam);
                if app.drag_progress.get() {
                    let duration = app.view.lock().unwrap_or_else(|e| e.into_inner()).duration_ms;
                    if duration > 0 {
                        app.preview_ms.set(Some(x_to_ms(pt.x, duration)));
                        let _ = InvalidateRect(hwnd, Some(&PROGRESS_REGION), false);
                    }
                } else if app.drag_volume.get() {
                    app.set_volume(x_to_volume(pt.x));
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if let Some(app) = app {
                let pt = point_from_lparam(lparam);
                if app.drag_progress.get() {
                    app.drag_progress.set(false);
                    let _ = ReleaseCapture();
                    if let Some(ms) = app.preview_ms.take() {
                        app.send(Command::Seek(ms));
                    }
                    app.invalidate();
                } else if app.drag_volume.get() {
                    app.drag_volume.set(false);
                    let _ = ReleaseCapture();
                    app.commit_volume();
                } else if !state.is_null() {
                    handle_click(&(*state).app, pt);
                }
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            if let Some(app) = app {
                let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as i32;
                let lines = delta / 120;
                if lines != 0 {
                    app.playlist.borrow_mut().scroll_by(-lines);
                    app.invalidate();
                }
            }
            LRESULT(0)
        }
        WM_SYSCOMMAND => {
            // With "Minimize to tray" on, the minimize button hides the window
            // to the tray instead of minimizing it to the taskbar.
            let cmd = wparam.0 & 0xFFF0;
            if cmd == SC_MINIMIZE as usize {
                if let Some(app) = app {
                    if app.tray_added.get() && app.settings.borrow().minimize_to_tray {
                        app.hide_to_tray();
                        return LRESULT(0);
                    }
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_CLOSE => {
            if let Some(app) = app {
                app.request_close();
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            if let Some(app) = app {
                if app.tray_added.get() {
                    tray::remove(hwnd);
                    app.tray_added.set(false);
                }
                let settings = HWND(app.settings_hwnd.get() as *mut c_void);
                if !settings.0.is_null() {
                    let _ = DestroyWindow(settings);
                    app.settings_hwnd.set(0);
                }
            }
            let ptr = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) as *mut UiState;
            if !ptr.is_null() {
                let state = Box::from_raw(ptr);
                let _ = DeleteObject(HGDIOBJ(state.font_title.0));
                let _ = DeleteObject(HGDIOBJ(state.font_track.0));
                let _ = DeleteObject(HGDIOBJ(state.font_body.0));
                let _ = DeleteObject(HGDIOBJ(state.font_button.0));
                let _ = DeleteObject(HGDIOBJ(state.font_art.0));
                drop(state);
            }
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn point_from_lparam(lparam: LPARAM) -> POINT {
    let x = (lparam.0 & 0xFFFF) as i16 as i32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
    POINT { x, y }
}

unsafe fn handle_click(app: &Rc<App>, pt: POINT) {
    if PtInRect(&BTN_SETTINGS, pt).as_bool() {
        settings_ui::open(app);
    } else if PtInRect(&BTN_PREV, pt).as_bool() {
        app.play_prev(true);
    } else if PtInRect(&BTN_PLAY, pt).as_bool() {
        app.toggle_play();
    } else if PtInRect(&BTN_NEXT, pt).as_bool() {
        app.play_next();
    } else if PtInRect(&BTN_REPEAT, pt).as_bool() {
        app.cycle_repeat();
    } else if PtInRect(&BTN_MUTE, pt).as_bool() {
        app.toggle_mute();
    } else if pt.y >= LIST_TOP && pt.y < LIST_BOTTOM && pt.x >= LIST_LEFT && pt.x <= LIST_RIGHT {
        let row = ((pt.y - LIST_TOP) / ROW_H) as usize;
        let (index, len) = {
            let pl = app.playlist.borrow();
            (pl.scroll + row, pl.len())
        };
        if index < len {
            app.play_index(index);
        }
    }
}

fn x_to_ms(x: i32, duration_ms: u64) -> u64 {
    let x = x.clamp(PROGRESS_X0, PROGRESS_X1);
    let frac = (x - PROGRESS_X0) as f64 / (PROGRESS_X1 - PROGRESS_X0) as f64;
    (frac * duration_ms as f64).round() as u64
}

fn x_to_volume(x: i32) -> f32 {
    let x = x.clamp(VOL_X0, VOL_X1);
    (x - VOL_X0) as f32 / (VOL_X1 - VOL_X0) as f32
}

fn format_time(ms: u64) -> String {
    let total = ms / 1000;
    format!("{}:{:02}", total / 60, total % 60)
}

const PROGRESS_REGION: RECT = RECT { left: 173, top: 111, right: 548, bottom: 152 };

unsafe fn draw_progress(hdc: HDC, state: &UiState, position: u64, duration: u64) {
    let app = &state.app;
    // Progress bar and times.
    SelectObject(hdc, HGDIOBJ(state.font_body.0));
    let show_pos = app.preview_ms.get().unwrap_or(position);
    let frac = if duration > 0 {
        (show_pos.min(duration) as f64 / duration as f64) as f32
    } else {
        0.0
    };
    controls::slider(hdc, PROGRESS_X0, PROGRESS_X1, PROGRESS_Y, frac, duration > 0);

    let r = RECT {
        left: INFO_LEFT,
        top: 130,
        right: 350,
        bottom: 150,
    };
    controls::text(
        hdc,
        &format_time(show_pos),
        r,
        controls::TEXT_DIM,
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    let r = RECT {
        left: 350,
        top: 130,
        right: INFO_RIGHT,
        bottom: 150,
    };
    controls::text(
        hdc,
        &format_time(duration),
        r,
        controls::TEXT_DIM,
        DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );

}

unsafe fn paint(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let hdc_screen = BeginPaint(hwnd, &mut ps);
    if PAINTING.swap(true, Ordering::SeqCst) {
        let _ = EndPaint(hwnd, &ps);
        return;
    }
    let state_ptr = state_of(hwnd);
    if state_ptr.is_null() {
        PAINTING.store(false, Ordering::SeqCst);
        let _ = EndPaint(hwnd, &ps);
        return;
    }
    let state = &*state_ptr;
    let app = &state.app;

    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    let progress_only = ps.rcPaint == PROGRESS_REGION;
    if progress_only { rc = PROGRESS_REGION; }
    let memdc = CreateCompatibleDC(hdc_screen);
    let bmp = CreateCompatibleBitmap(hdc_screen, (rc.right - rc.left).max(1), (rc.bottom - rc.top).max(1));
    let oldbmp = SelectObject(memdc, HGDIOBJ(bmp.0));
    let hdc = memdc;
    let _ = SetViewportOrgEx(hdc, -rc.left, -rc.top, None);
    controls::fill(hdc, &rc, controls::BG);
    SetBkMode(hdc, TRANSPARENT);

    if progress_only {
        let (pos, duration) = {
            let v = app.view.lock().unwrap_or_else(|e| e.into_inner());
            (v.position_ms, v.duration_ms)
        };
        draw_progress(hdc, state, pos, duration);
    } else {
        paint_full(hdc, state);
        app.art.borrow_mut().submit(app.main_hwnd.get());
    }
    let _ = BitBlt(hdc_screen, rc.left, rc.top, rc.right-rc.left, rc.bottom-rc.top,
        memdc, rc.left, rc.top, SRCCOPY);
    SelectObject(memdc, oldbmp);
    let _ = DeleteObject(HGDIOBJ(bmp.0));
    let _ = DeleteDC(memdc);
    let _ = EndPaint(hwnd, &ps);
    PAINTING.store(false, Ordering::SeqCst);
}

unsafe fn paint_full(hdc: HDC, state: &UiState) {
    let app = &state.app;
    let view = app.view.lock().unwrap_or_else(|e| e.into_inner()).clone();

    // Header: app name, status, settings button.
    let old_font = SelectObject(hdc, HGDIOBJ(state.font_title.0));
    let r = RECT {
        left: 20,
        top: 10,
        right: 300,
        bottom: 42,
    };
    controls::text(
        hdc,
        "DeltaPlayerz",
        r,
        controls::TEXT,
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );

    SelectObject(hdc, HGDIOBJ(state.font_body.0));
    let (status_text, status_color): (String, COLORREF) = match &view.status {
        PlaybackStatus::Stopped => ("Stopped".to_string(), rgb(150, 150, 158)),
        PlaybackStatus::Playing => ("Playing".to_string(), rgb(110, 210, 140)),
        PlaybackStatus::Paused => ("Paused".to_string(), rgb(230, 190, 90)),
        PlaybackStatus::Error(_) => ("Error".to_string(), rgb(240, 120, 120)),
    };
    let r = RECT {
        left: 200,
        top: 14,
        right: 438,
        bottom: 38,
    };
    controls::text(
        hdc,
        &status_text,
        r,
        status_color,
        DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
    );
    controls::button(hdc, &BTN_SETTINGS, "Settings", state.font_button, false);

    // Big artwork: embedded cover of the current song, or a music note box.
    // Loading artwork can pump Windows messages, so another paint can run
    // inside it. Never hold an art or playlist borrow across the load: use
    // try_borrow_mut and fall back to the placeholder while a load is busy.
    let current_path: Option<PathBuf> = {
        let pl = app.playlist.borrow();
        pl.current.and_then(|i| pl.items.get(i).cloned())
    };
    let big_bmp = app
        .art
        .try_borrow_mut()
        .ok()
        .and_then(|mut a| a.big(current_path.as_deref()));
    let art_rect = RECT {
        left: ART_LEFT,
        top: ART_TOP,
        right: ART_LEFT + ART_SIZE,
        bottom: ART_TOP + ART_SIZE,
    };
    match big_bmp {
        Some(b) => artwork::draw(hdc, b, ART_LEFT, ART_TOP, ART_SIZE, ART_SIZE),
        None => {
            controls::fill(hdc, &art_rect, controls::TRACK_BG);
            SelectObject(hdc, HGDIOBJ(state.font_art.0));
            controls::text(
                hdc,
                "♪",
                art_rect,
                controls::TEXT_FAINT,
                DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
            );
        }
    }

    // Track title and artist.
    SelectObject(hdc, HGDIOBJ(state.font_track.0));
    if view.track.is_empty() {
        let r = RECT {
            left: INFO_LEFT,
            top: 54,
            right: INFO_RIGHT,
            bottom: 80,
        };
        controls::text(
            hdc,
            "No track loaded",
            r,
            controls::TEXT_FAINT,
            DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
    } else {
        let r = RECT {
            left: INFO_LEFT,
            top: 52,
            right: INFO_RIGHT,
            bottom: 78,
        };
        controls::text(
            hdc,
            &view.track,
            r,
            controls::TEXT,
            DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
        let (artist, artist_color) = match &view.status {
            PlaybackStatus::Error(m) => (m.clone(), rgb(240, 140, 140)),
            _ if !view.artist.is_empty() => (view.artist.clone(), controls::TEXT_DIM),
            _ => ("Unknown artist".to_string(), controls::TEXT_DIM),
        };
        let r = RECT {
            left: INFO_LEFT,
            top: 78,
            right: INFO_RIGHT,
            bottom: 100,
        };
        controls::text(
            hdc,
            &artist,
            r,
            artist_color,
            DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
    }

    draw_progress(hdc, state, view.position_ms, view.duration_ms);

    // Transport buttons.
    let play_label = match view.status {
        PlaybackStatus::Playing => "Pause",
        _ => "Play",
    };
    controls::button(hdc, &BTN_PREV, "Prev", state.font_button, false);
    controls::button(hdc, &BTN_PLAY, play_label, state.font_button, true);
    controls::button(hdc, &BTN_NEXT, "Next", state.font_button, false);
    let repeat_label = format!("Repeat: {}", app.repeat_mode().label());
    controls::button(hdc, &BTN_REPEAT, &repeat_label, state.font_button, false);

    // Volume row and Add folder.
    let r = RECT {
        left: 20,
        top: 206,
        right: 74,
        bottom: 234,
    };
    controls::text(
        hdc,
        "Volume",
        r,
        controls::TEXT_DIM,
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    controls::slider(hdc, VOL_X0, VOL_X1, VOL_Y, view.volume, true);
    let vol_text = if view.muted {
        "Muted".to_string()
    } else {
        format!("{}%", (view.volume * 100.0).round() as i32)
    };
    let r = RECT {
        left: 292,
        top: 206,
        right: 340,
        bottom: 234,
    };
    controls::text(
        hdc,
        &vol_text,
        r,
        controls::TEXT_DIM,
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    let mute_label = if view.muted { "Unmute" } else { "Mute" };
    controls::button(hdc, &BTN_MUTE, mute_label, state.font_button, false);

    // Song list.
    let r = RECT {
        left: 20,
        top: 242,
        right: 200,
        bottom: 264,
    };
    controls::text(
        hdc,
        "Songs",
        r,
        controls::TEXT,
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    {
        // Snapshot what the list needs; no playlist borrow stays alive while
        // shell artwork loads can pump messages.
        let (count, scroll, current, rows): (usize, usize, Option<usize>, Vec<(usize, String, PathBuf)>) = {
            let pl = app.playlist.borrow();
            let rows = (0..VISIBLE_ROWS)
                .filter_map(|row| {
                    let idx = pl.scroll + row;
                    pl.items.get(idx).map(|p| {
                        let name = p
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        (idx, name, p.clone())
                    })
                })
                .collect();
            (pl.len(), pl.scroll, pl.current, rows)
        };
        let label = format!("{} track{}", count, if count == 1 { "" } else { "s" });
        let r = RECT {
            left: 300,
            top: 242,
            right: 540,
            bottom: 264,
        };
        controls::text(
            hdc,
            &label,
            r,
            controls::TEXT_FAINT,
            DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
        );

        if count == 0 {
            let r = RECT {
                left: 20,
                top: LIST_TOP + 8,
                right: 540,
                bottom: LIST_TOP + 34,
            };
            controls::text(
                hdc,
                "No songs yet. Use Ctrl+O or the Settings folder picker to load music.",
                r,
                controls::TEXT_FAINT,
                DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
            );
        }

        SelectObject(hdc, HGDIOBJ(state.font_body.0));
        for (row, (idx, name, path)) in rows.iter().enumerate() {
            let top = LIST_TOP + row as i32 * ROW_H;
            let row_rect = RECT {
                left: LIST_LEFT,
                top,
                right: LIST_RIGHT,
                bottom: top + ROW_H,
            };
            let is_current = current == Some(*idx);
            if is_current {
                controls::rounded(hdc, &row_rect, controls::ROW_CURRENT, 12);
            }
            // Small artwork thumbnail, or a music note placeholder.
            let th = RECT {
                left: LIST_LEFT + 6,
                top: top + (ROW_H - THUMB) / 2,
                right: LIST_LEFT + 6 + THUMB,
                bottom: top + (ROW_H - THUMB) / 2 + THUMB,
            };
            let thumb = app
                .art
                .try_borrow_mut()
                .ok()
                .and_then(|mut a| a.thumb(path));
            if let Some(b) = thumb {
                artwork::draw(hdc, b, th.left, th.top, THUMB, THUMB);
            } else {
                controls::fill(hdc, &th, controls::TRACK_BG);
                controls::text(
                    hdc,
                    "♪",
                    th,
                    controls::TEXT_FAINT,
                    DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
                );
            }
            let name_rect = RECT {
                left: LIST_LEFT + 6 + THUMB + 8,
                top,
                right: LIST_RIGHT - 8,
                bottom: top + ROW_H,
            };
            controls::text(
                hdc,
                name,
                name_rect,
                if is_current { controls::TEXT } else { rgb(206, 206, 214) },
                DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
        }

        // Scrollbar.
        if count > VISIBLE_ROWS {
            let track = RECT {
                left: 546,
                top: LIST_TOP,
                right: 550,
                bottom: LIST_BOTTOM,
            };
            controls::fill(hdc, &track, controls::TRACK_BG);
            let area_h = (LIST_BOTTOM - LIST_TOP) as f32;
            let thumb_h = (area_h * VISIBLE_ROWS as f32 / count as f32).max(20.0);
            let max_scroll = (count - VISIBLE_ROWS) as f32;
            let thumb_top =
                LIST_TOP as f32 + (area_h - thumb_h) * (scroll as f32 / max_scroll.max(1.0));
            let thumb = RECT {
                left: 546,
                top: thumb_top.round() as i32,
                right: 550,
                bottom: (thumb_top + thumb_h).round() as i32,
            };
            controls::fill(hdc, &thumb, rgb(90, 90, 100));
        }
    }

    SelectObject(hdc, old_font);
}
