use std::ffi::c_void;

use windows::core::Result;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
use windows::Win32::System::Com::{CoTaskMemFree, STGM_READ};
use windows::Win32::System::Threading::CreateEventW;

/// WASAPI shared-mode render stream with event-driven buffer refill.
///
/// AUTOCONVERTPCM lets the Windows audio engine convert the decoded PCM to the
/// device mix format. That avoids a separate resampler in our code.
struct Event(HANDLE);

impl Drop for Event {
    fn drop(&mut self) {
        unsafe { let _ = CloseHandle(self.0); }
    }
}

pub struct AudioOutput {
    client: IAudioClient,
    render: IAudioRenderClient,
    event: Event,
    buffer_frames: u32,
    block_align: u32,
}

impl AudioOutput {
    pub unsafe fn start(format: &WAVEFORMATEX, device_id: Option<&str>) -> Result<Self> {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let device = if let Some(id) = device_id.filter(|s| !s.is_empty()) {
            let w: Vec<u16> = id.encode_utf16().chain(Some(0)).collect();
            enumerator.GetDevice(windows::core::PCWSTR(w.as_ptr()))
                .or_else(|_| enumerator.GetDefaultAudioEndpoint(eRender, eConsole))?
        } else {
            enumerator.GetDefaultAudioEndpoint(eRender, eConsole)?
        };
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;

        let event = Event(CreateEventW(None, false, false, None)?);

        let flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK
            | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
            | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            flags,
            0,
            0,
            format as *const WAVEFORMATEX,
            None,
        )?;
        client.SetEventHandle(event.0)?;

        let buffer_frames = client.GetBufferSize()?;
        let render: IAudioRenderClient = client.GetService()?;
        client.Start()?;

        Ok(Self {
            client,
            render,
            event,
            buffer_frames,
            block_align: format.nBlockAlign as u32,
        })
    }

    /// Event that WASAPI signals when the render buffer has free space.
    pub fn event(&self) -> HANDLE {
        self.event.0
    }

    pub fn block_align(&self) -> u32 {
        self.block_align
    }

    pub unsafe fn padding(&self) -> Result<u32> {
        self.client.GetCurrentPadding()
    }

    pub fn available(&self, padding: u32) -> u32 {
        self.buffer_frames.saturating_sub(padding)
    }

    /// Memory for `frames` frames of PCM output. Call `release` after writing.
    pub unsafe fn buffer(&self, frames: u32) -> Result<(*mut u8, usize)> {
        let ptr = self.render.GetBuffer(frames)?;
        Ok((ptr, frames as usize * self.block_align as usize))
    }

    pub unsafe fn release(&self, frames: u32) -> Result<()> {
        self.render.ReleaseBuffer(frames, 0)
    }

    pub fn reset(&self) -> Result<()> {
        self.pause()?;
        unsafe { self.client.Reset() }
    }

    /// Pause: stop the stream but keep the buffered data.
    pub fn pause(&self) -> Result<()> {
        unsafe { self.client.Stop() }
    }

    /// Resume after a pause.
    pub fn resume(&self) -> Result<()> {
        unsafe { self.client.Start() }
    }
}

impl Drop for AudioOutput {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();

        }
    }
}

/// Raw handle conversion used to pass a HANDLE through an `isize`.
pub fn handle_from_raw(raw: isize) -> HANDLE {
    HANDLE(raw as *mut c_void)
}

/// Enumerate active render endpoints. The empty ID is always Windows default.
pub fn output_devices() -> Vec<(String, String)> {
    unsafe {
        let Ok(enumerator): Result<IMMDeviceEnumerator> = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) else { return Vec::new() };
        let Ok(collection) = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) else { return Vec::new() };
        let mut result = vec![(String::new(), "Windows default output".to_string())];
        let Ok(count) = collection.GetCount() else { return result };
        for i in 0..count {
            let Ok(device) = collection.Item(i) else { continue };
            let Ok(id) = device.GetId() else { continue };
            let id_text = id.to_string().unwrap_or_default();
            CoTaskMemFree(Some(id.0 as *const _));
            let name = device.OpenPropertyStore(STGM_READ).ok()
                .and_then(|store| store.GetValue(&windows::Win32::UI::Shell::PropertiesSystem::PROPERTYKEY { fmtid: windows::core::GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 14 }).ok())
                .and_then(|pv| windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc(&pv).ok())
                .and_then(|p| { let s = p.to_string().ok(); CoTaskMemFree(Some(p.0 as *const _)); s })
                .unwrap_or_else(|| "Audio output".to_string());
            result.push((id_text, name));
        }
        result
    }
}
