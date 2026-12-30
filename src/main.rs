#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod artwork;
mod audio;
mod controls;
mod decoder;
mod discord;
mod hotkeys;
mod metadata;
mod playback;
mod playlist;
mod settings;
mod settings_ui;
mod state;
mod tray;
mod window;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK, MB_ICONINFORMATION};

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn main() {
    unsafe {
        let mutex_name = wide("Local\\DeltaPlayerz.SingleInstance");
        let mutex = CreateMutexW(None, false, PCWSTR(mutex_name.as_ptr())).ok();
        if let Some(handle) = mutex {
            if windows::Win32::Foundation::GetLastError() == ERROR_ALREADY_EXISTS {
                let text = wide("DeltaPlayerz is already running.");
                let title = wide("DeltaPlayerz");
                let _ = MessageBoxW(None, PCWSTR(text.as_ptr()), PCWSTR(title.as_ptr()), MB_OK | MB_ICONINFORMATION);
                let _ = CloseHandle(handle);
                return;
            }
        }
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        if let Err(err) = window::run() {
            let msg = wide(&format!("DeltaPlayerz could not start:\n{err}"));
            let title = wide("DeltaPlayerz");
            MessageBoxW(
                None,
                PCWSTR(msg.as_ptr()),
                PCWSTR(title.as_ptr()),
                MB_OK | MB_ICONERROR,
            );
        }
        CoUninitialize();
    }
}
