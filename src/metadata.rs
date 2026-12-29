use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows::core::{GUID, PCWSTR};
use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::PropertiesSystem::{
    IPropertyStore, PROPERTYKEY, SHGetPropertyStoreFromParsingName,
};

pub struct Meta {
    pub title: String,
    pub artist: String,
}

const fn key(fmtid: u128, pid: u32) -> PROPERTYKEY {
    PROPERTYKEY {
        fmtid: GUID::from_u128(fmtid),
        pid,
    }
}

// System.Title
const PKEY_TITLE: PROPERTYKEY = key(0xf29f85e0_4ff9_1068_ab91_08002b27b3d9, 2);
// System.Music.Artist
const PKEY_ARTIST: PROPERTYKEY = key(0x56a3372e_ce9c_11d2_9f0e_006097c686f6, 2);

/// Read title and artist tags with the Windows shell property store.
/// This reads the file header only; nothing is cached.
pub unsafe fn read(path: &Path) -> Meta {
    let mut empty = Meta {
        title: String::new(),
        artist: String::new(),
    };
    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    wide.push(0);

    let store: IPropertyStore =
        match SHGetPropertyStoreFromParsingName(PCWSTR(wide.as_ptr()), None, Default::default()) {
            Ok(s) => s,
            Err(_) => return empty,
        };
    empty.title = value(&store, &PKEY_TITLE).unwrap_or_default();
    empty.artist = value(&store, &PKEY_ARTIST).unwrap_or_default();
    empty
}

unsafe fn value(store: &IPropertyStore, key: &PROPERTYKEY) -> Option<String> {
    let pv = store.GetValue(key).ok()?;
    let p = PropVariantToStringAlloc(&pv).ok()?;
    let s = p.to_string().ok();
    CoTaskMemFree(Some(p.0 as *const _));
    s.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}
