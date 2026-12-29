use std::ffi::c_void;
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
    big: Option<(PathBuf, Option<HBITMAP>)>,
    thumbs: Vec<(PathBuf, Option<HBITMAP>)>,
}

impl ArtCache {
    pub fn new() -> Self {
        Self {
            big: None,
            thumbs: Vec::new(),
        }
    }

    /// Free every bitmap (called when the song list is replaced).
    pub fn clear(&mut self) {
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
        if let Some((_, old)) = self.big.take() {
            free(old);
        }
        let art = unsafe { load_bitmap(path, BIG_PX) };
        self.big = Some((path.to_path_buf(), art));
        art
    }

    /// Small thumbnail for one list row. `None` when the file has no art.
    pub fn thumb(&mut self, path: &Path) -> Option<HBITMAP> {
        if let Some((_, art)) = self.thumbs.iter().find(|(p, _)| p.as_path() == path) {
            return *art;
        }
        if self.thumbs.len() >= THUMB_CACHE_MAX {
            let (_, old) = self.thumbs.remove(0);
            free(old);
        }
        let art = unsafe { load_bitmap(path, THUMB_PX) };
        self.thumbs.push((path.to_path_buf(), art));
        art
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
