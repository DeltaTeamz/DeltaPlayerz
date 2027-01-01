use std::ffi::c_void;
use std::sync::mpsc::{channel, Receiver, Sender};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

pub const WM_ART: u32 = WM_APP + 5;
type Request = (PathBuf, i32);
type Batch = Vec<(Request, Bitmap)>;

// An unselected bitmap is transferred once and freed even if the window exits.
struct Bitmap(isize);
impl Drop for Bitmap {
    fn drop(&mut self) {
        if self.0 != 0 { free(Some(HBITMAP(self.0 as *mut _))); }
    }
}

struct Loader {
    requests: Sender<Vec<Request>>,
    results: Receiver<Batch>,
}

impl Loader {
    fn new(hwnd: isize) -> Self {
        let (requests, rx) = channel::<Vec<Request>>();
        let (tx, results) = channel();
        std::thread::spawn(move || unsafe {
            if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() { return; }
            while let Ok(batch) = rx.recv() {
                let ready: Batch = batch.into_iter().map(|(path, size)| {
                    let bmp = load_bitmap(&path, size).unwrap_or_default();
                    ((path, size), Bitmap(bmp.0 as isize))
                }).collect();
                if tx.send(ready).is_err() { break; }
                let _ = PostMessageW(HWND(hwnd as *mut _), WM_ART, WPARAM(0), LPARAM(0));
            }
            CoUninitialize();
        });
        Self { requests, results }
    }
}
use std::mem::size_of;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use windows::core::PCWSTR;
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    AlphaBlend, CreateCompatibleDC, DeleteDC, DeleteObject, GetObjectW, SelectObject, BITMAP,
    BLENDFUNCTION, HBITMAP, HDC, HGDIOBJ, AC_SRC_ALPHA, AC_SRC_OVER,
};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF, SIIGBF_BIGGERSIZEOK,
    SIIGBF_THUMBNAILONLY,
};

/// Size requested for the big "now playing" artwork.
const BIG_PX: i32 = 220;
/// Size requested for the small list thumbnails.
const THUMB_PX: i32 = 48;
/// Maximum number of list thumbnails kept in memory.
const THUMB_CACHE_MAX: usize = 64;

/// Album artwork loaded lazily through the Windows shell thumbnail provider.
/// It reads embedded cover art from MP3 (APIC), FLAC (PICTURE), MP4 (covr),
/// Ogg and WMA files, so no image decoder is added to the app.
///
/// Only the current track and the visible list rows ask for artwork. Bitmaps
/// are small (24 px rows, 150 px big art) and the cache is bounded.
pub struct ArtCache {
    loader: Option<Loader>,
    busy: bool,
    missing: Vec<Request>,
    big: Option<(PathBuf, Option<HBITMAP>)>,
    thumbs: Vec<(PathBuf, Option<HBITMAP>)>,
}

impl ArtCache {
    pub fn new() -> Self {
        Self {
            loader: None,
            busy: false,
            missing: Vec::new(),
            big: None,
            thumbs: Vec::new(),
        }
    }

    /// Free every bitmap (called when the song list is replaced).
    pub fn clear(&mut self) {
        self.loader = None;
        self.busy = false;
        self.missing.clear();
        if let Some((_, art)) = self.big.take() {
            free(art);
        }
        for (_, art) in self.thumbs.drain(..) {
            free(art);
        }
    }

    /// Big artwork for the current track. `None` when the file has no art.
    pub fn big(&mut self, path: Option<&Path>) -> Option<HBITMAP> {
        let path = path?;
        if let Some((p, art)) = &self.big {
            if p.as_path() == path {
                return *art;
            }
        }
        if !self.busy { self.missing.push((path.to_owned(), BIG_PX)); }
        None
    }

    /// Small thumbnail for one list row. `None` when the file has no art.
    pub fn thumb(&mut self, path: &Path) -> Option<HBITMAP> {
        if let Some(index) = self.thumbs.iter().position(|(p, _)| p.as_path() == path) {
            // Touch the entry so the bounded cache behaves as LRU rather than
            // evicting a frequently visible thumbnail merely because it loaded first.
            let entry = self.thumbs.remove(index);
            self.thumbs.push(entry);
            return self.thumbs.last().map(|(_, art)| *art).unwrap_or(None);
        }
        if !self.busy { self.missing.push((path.to_owned(), THUMB_PX)); }
        None
    }

    // At most one visible screenful can be in flight, even during fast scrolling.
    pub fn submit(&mut self, hwnd: isize) {
        if self.missing.is_empty() { return; }
        let loader = self.loader.get_or_insert_with(|| Loader::new(hwnd));
        self.busy = loader.requests.send(std::mem::take(&mut self.missing)).is_ok();
    }

    pub fn finish(&mut self) {
        let Some(batch) = self.loader.as_ref().and_then(|l| l.results.try_recv().ok()) else { return };
        self.busy = false;
        for ((path, size), mut bitmap) in batch {
            let raw = std::mem::take(&mut bitmap.0);
            let art = (raw != 0).then_some(HBITMAP(raw as *mut _));
            if size == BIG_PX {
                if let Some((_, old)) = self.big.replace((path, art)) { free(old); }
            } else {
                if self.thumbs.len() >= THUMB_CACHE_MAX { free(self.thumbs.remove(0).1); }
                self.thumbs.push((path, art));
            }
        }
    }
}

impl Drop for ArtCache {
    fn drop(&mut self) {
        self.clear();
    }
}

fn free(art: Option<HBITMAP>) {
    if let Some(b) = art {
        unsafe {
            let _ = DeleteObject(HGDIOBJ(b.0));
        }
    }
}

unsafe fn load_bitmap(path: &Path, size: i32) -> Option<HBITMAP> {
    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    wide.push(0);
    let factory: IShellItemImageFactory =
        SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None).ok()?;
    let flags = SIIGBF(SIIGBF_THUMBNAILONLY.0 | SIIGBF_BIGGERSIZEOK.0);
    factory.GetImage(SIZE { cx: size, cy: size }, flags).ok()
}

/// Draw a shell bitmap (32-bit, premultiplied BGRA) scaled into the target
/// rectangle. Does nothing when the bitmap is missing.
pub unsafe fn draw(hdc: HDC, bmp: HBITMAP, x: i32, y: i32, w: i32, h: i32) {
    let mem = CreateCompatibleDC(hdc);
    if mem.0.is_null() {
        return;
    }
    let old = SelectObject(mem, HGDIOBJ(bmp.0));
    let mut bm = BITMAP::default();
    let got = GetObjectW(
        HGDIOBJ(bmp.0),
        size_of::<BITMAP>() as i32,
        Some(&mut bm as *mut _ as *mut c_void),
    );
    if got != 0 && bm.bmWidth > 0 && bm.bmHeight > 0 {
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let _ = AlphaBlend(
            hdc,
            x,
            y,
            w,
            h,
            mem,
            0,
            0,
            bm.bmWidth,
            bm.bmHeight,
            blend,
        );
    }
    SelectObject(mem, old);
    let _ = DeleteDC(mem);
}
