# DeltaPlayerz

**Status: experimental. Not ready for daily use yet.**

DeltaPlayerz is a small, portable local music player for Windows 10 and Windows 11.
The goal is one native `.exe` with no installer: fast start, low memory and low CPU, with only the `windows` crate as a dependency (Win32, Media Foundation, WASAPI).
It plays music from a folder and adds album artwork, a tray icon, global hotkeys and optional Discord Rich Presence.

## Build

```sh
cargo build --release
```

Output: `target/release/deltaplayerz.exe`.
