use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows::core::{GUID, Interface, IUnknown, PCWSTR, PROPVARIANT, Result};
use windows::Win32::Foundation::BOOL;
use windows::Win32::Media::Audio::WAVEFORMATEX;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::PropVariantToUInt64;

/// PCM format produced by the decoder.
pub struct PcmFormat {
    pub sample_rate: u32,
    pub channels: u16,
    pub block_align: u16,
}

/// Decodes an audio file with Windows Media Foundation and returns 16-bit PCM.
///
/// Only the first audio stream is decoded. The stream is kept in compressed
/// form on disk and read in small chunks, so the whole file is never loaded.
pub struct Decoder {
    reader: IMFSourceReader,
    pub format: PcmFormat,
    pub duration_ms: u64,
}

impl Decoder {
    pub unsafe fn open(path: &Path) -> Result<Self> {
        let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
        wide.push(0);

        // Resolve the file with Store plugin support. Windows delivers Ogg Vorbis
        // through the optional "Web Media Extensions" Store package, and the
        // source resolver uses such codecs only when this flag is set.
        let resolver = MFCreateSourceResolver()?;
        let flags = (MF_RESOLUTION_MEDIASOURCE
            | MF_RESOLUTION_READ
            | MF_RESOLUTION_ENABLE_STORE_PLUGINS)
            .0 as u32;
        let mut object_type = MF_OBJECT_INVALID;
        let mut object: Option<IUnknown> = None;
        resolver.CreateObjectFromURL(
            PCWSTR(wide.as_ptr()),
            flags,
            None,
            &mut object_type,
            &mut object,
        )?;
        let media_source: IMFMediaSource = match object {
            Some(o) => o.cast()?,
            None => return Err(MF_E_UNSUPPORTED_BYTESTREAM_TYPE.into()),
        };
        let reader = MFCreateSourceReaderFromMediaSource(&media_source, None)?;

        // Disable every stream, then enable only the first audio stream.
        reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, BOOL(0))?;
        reader.SetStreamSelection(MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32, BOOL(1))?;

        let native = reader.GetNativeMediaType(MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32, 0)?;
        let channels = native.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)? as u16;
        let sample_rate = native.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)?;
        let channels = channels.clamp(1, 2);
        let block_align = channels * 2;

        let duration_ms = reader
            .GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)
            .ok()
            .and_then(|pv: PROPVARIANT| PropVariantToUInt64(&pv).ok())
            .map(|ticks| ticks / 10_000)
            .unwrap_or(0);

        let format = PcmFormat {
            sample_rate,
            channels,
            block_align,
        };

        // Ask the source reader for 16-bit PCM. Media Foundation does the
        // decoding and conversion for the source format.
        let media_type = MFCreateMediaType()?;
        media_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        media_type.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
        media_type.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        media_type.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, channels as u32)?;
        media_type.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, sample_rate)?;
        media_type.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, block_align as u32)?;
        media_type.SetUINT32(
            &MF_MT_AUDIO_AVG_BYTES_PER_SECOND,
            sample_rate * block_align as u32,
        )?;
        reader.SetCurrentMediaType(
            MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32,
            None,
            &media_type,
        )?;

        Ok(Self {
            reader,
            format,
            duration_ms,
        })
    }

    /// Wave format description for the WASAPI client.
    pub fn wave_format(&self) -> WAVEFORMATEX {
        WAVEFORMATEX {
            wFormatTag: 1, // WAVE_FORMAT_PCM
            nChannels: self.format.channels,
            nSamplesPerSec: self.format.sample_rate,
            nAvgBytesPerSec: self.format.sample_rate * self.format.block_align as u32,
            nBlockAlign: self.format.block_align,
            wBitsPerSample: 16,
            cbSize: 0,
        }
    }

    /// Move the stream to a position in milliseconds.
    pub unsafe fn seek(&mut self, ms: u64) -> Result<()> {
        let ticks: i64 = (ms as i64).saturating_mul(10_000);
        let pv = PROPVARIANT::from(ticks);
        // GUID_NULL as the time format means the position is in 100-nanosecond units.
        let format = GUID::from_u128(0);
        self.reader.SetCurrentPosition(&format, &pv)
    }

    /// Decode one chunk and append its PCM bytes to `out`.
    /// Returns `true` when the end of the stream is reached.
    pub unsafe fn decode(&mut self, out: &mut Vec<u8>) -> Result<bool> {
        let mut flags: u32 = 0;
        let mut sample: Option<IMFSample> = None;

        self.reader.ReadSample(
            MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32,
            0,
            None,
            Some(&mut flags),
            None,
            Some(&mut sample),
        )?;

        if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
            return Ok(true);
        }

        if let Some(sample) = sample {
            let buffer = sample.ConvertToContiguousBuffer()?;
            let mut data: *mut u8 = std::ptr::null_mut();
            let mut len: u32 = 0;
            buffer.Lock(&mut data, None, Some(&mut len))?;
            if !data.is_null() && len > 0 {
                out.extend_from_slice(std::slice::from_raw_parts(data, len as usize));
            }
            let _ = buffer.Unlock();
        }

        Ok(false)
    }
}
