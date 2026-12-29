//! M4A files, read by the decoders that come with Windows (Media Foundation).
//! They know every kind of AAC and Apple's lossless one. Loaded when first
//! needed, because some editions of Windows come without them.
use windows::core::{s, w, Interface, Result, GUID, HRESULT, HSTRING, PCSTR, PCWSTR};
use windows::Win32::Foundation::{E_FAIL, E_NOTIMPL};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::CoIncrementMTAUsage;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
use std::ffi::c_void;
use std::path::Path;
use std::sync::LazyLock;

type Start = unsafe extern "system" fn(u32, u32) -> HRESULT;
type OpenFile = unsafe extern "system" fn(i32, i32, i32, PCWSTR, *mut *mut c_void) -> HRESULT;
type OpenReader = unsafe extern "system" fn(*mut c_void, *mut c_void, *mut *mut c_void) -> HRESULT;
type MakeType = unsafe extern "system" fn(*mut *mut c_void) -> HRESULT;

struct Api {
    file: OpenFile,
    reader: OpenReader,
    kind: MakeType,
}

static API: LazyLock<Option<Api>> = LazyLock::new(|| unsafe {
    let find = |dll: PCWSTR, name: PCSTR| GetProcAddress(LoadLibraryExW(dll, None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?, name);
    let (plat, read) = (w!("mfplat.dll"), w!("mfreadwrite.dll"));
    let start: Start = std::mem::transmute(find(plat, s!("MFStartup"))?);
    let api = Api {
        file: std::mem::transmute::<_, OpenFile>(find(plat, s!("MFCreateFile"))?),
        reader: std::mem::transmute::<_, OpenReader>(find(read, s!("MFCreateSourceReaderFromByteStream"))?),
        kind: std::mem::transmute::<_, MakeType>(find(plat, s!("MFCreateMediaType"))?),
    };
    // Stays for as long as the app runs, so that any thread may use it.
    CoIncrementMTAUsage().ok()?;
    start(MF_VERSION, MFSTARTUP_LITE).is_ok().then_some(api)
});

/// Whether this Windows has the decoders.
pub fn there() -> bool {
    API.is_some()
}

unsafe fn made<T: Interface>(make: impl FnOnce(*mut *mut c_void) -> HRESULT) -> Result<T> {
    let mut p = std::ptr::null_mut();
    make(&mut p).ok()?;
    if p.is_null() { Err(E_FAIL.into()) } else { Ok(T::from_raw(p)) }
}

pub struct Media {
    reader: IMFSourceReader,
    pub rate: u32,
    pub channels: u32,
    /// Which speaker each channel is for, as Windows counts them. 0: unknown.
    pub mask: u32,
}

// Made in, and used from, threads that share Windows' multithreaded apartment.
unsafe impl Send for Media {}

const AUDIO: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;

impl Media {
    /// `kind` is what the file is, whatever its name says.
    pub fn open(path: &Path, kind: &str) -> Result<Self> {
        let api = API.as_ref().ok_or(E_NOTIMPL)?;
        unsafe {
            let name = HSTRING::from(path);
            let file: IMFByteStream = made(|p| (api.file)(MF_ACCESSMODE_READ.0, MF_OPENMODE_FAIL_IF_NOT_EXIST.0, MF_FILEFLAGS_NONE.0, PCWSTR(name.as_ptr()), p))?;
            file.cast::<IMFAttributes>()?.SetString(&MF_BYTESTREAM_CONTENT_TYPE, &HSTRING::from(kind))?;
            let reader: IMFSourceReader = made(|p| (api.reader)(file.as_raw(), std::ptr::null_mut(), p))?;
            // Not the picture of a video, nor a cover.
            reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
            reader.SetStreamSelection(AUDIO, true)?;
            let want: IMFMediaType = made(|p| (api.kind)(p))?;
            want.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
            want.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float)?;
            reader.SetCurrentMediaType(AUDIO, None, &want)?;
            let mut m = Self { reader, rate: 0, channels: 0, mask: 0 };
            m.learn()?;
            Ok(m)
        }
    }

    fn learn(&mut self) -> Result<()> {
        unsafe {
            let t = self.reader.GetCurrentMediaType(AUDIO)?;
            let n = |key: &GUID| t.GetUINT32(key);
            if t.GetGUID(&MF_MT_SUBTYPE)? != MFAudioFormat_Float || n(&MF_MT_AUDIO_BITS_PER_SAMPLE)? != 32 {
                return Err(E_FAIL.into());
            }
            (self.rate, self.channels) = (n(&MF_MT_AUDIO_SAMPLES_PER_SECOND)?, n(&MF_MT_AUDIO_NUM_CHANNELS)?);
            self.mask = n(&MF_MT_AUDIO_CHANNEL_MASK).unwrap_or(0);
        }
        Ok(())
    }

    /// Replaces what is in `out` with the next samples, all channels in turn.
    /// False at the end.
    pub fn next(&mut self, out: &mut Vec<f32>) -> Result<bool> {
        out.clear();
        unsafe {
            let (mut flags, mut sample) = (0u32, None);
            self.reader.ReadSample(AUDIO, 0, None, Some(&mut flags), None, Some(&mut sample))?;
            if flags & MF_SOURCE_READERF_ERROR.0 as u32 != 0 {
                return Err(E_FAIL.into());
            }
            if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 {
                self.learn()?;
            }
            if let Some(s) = sample {
                let b = s.ConvertToContiguousBuffer()?;
                let (mut data, mut len) = (std::ptr::null_mut(), 0);
                b.Lock(&mut data, None, Some(&mut len))?;
                if !data.is_null() {
                    let bytes = std::slice::from_raw_parts(data, len as usize);
                    out.extend(bytes.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])));
                }
                b.Unlock()?;
            }
            Ok(flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 == 0)
        }
    }
}
