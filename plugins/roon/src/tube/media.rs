//! Windows' own player, Media Foundation, with what is in memory: a song, and the film to it, which has a picture and no
//! sound. Either may still be coming ([`tape`]). The film goes after the song, whose clock is the one that counts.
//!
//! [`tape`]: super::tape

use std::ffi::c_void;
use std::sync::Arc;

use windows::core::{implement, s, w, IUnknown, Interface, BSTR, GUID, HRESULT};
use windows::Win32::Foundation::{
    E_NOTIMPL, E_POINTER, HMODULE, RECT, STG_E_INVALIDFUNCTION, STG_E_READFAULT, S_OK,
};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11Multithread, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
    D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_SDK_VERSION,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, ISequentialStream_Impl, IStream,
    IStream_Impl, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, LOCKTYPE, STATFLAG, STATSTG, STGC,
    STGTY_STREAM, STREAM_SEEK, STREAM_SEEK_CUR, STREAM_SEEK_END, STREAM_SEEK_SET,
};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
};

use super::tape::{Reader, Tape};
use crate::stage;

/// Further apart than this the film is put to where the song is; nearer, it goes a little faster or slower until it is.
const APART: f64 = 0.6;
const NEAR: f64 = 0.04;
/// So much faster or slower. Without a sound of its own nobody hears it.
const PACE: f64 = 0.06;

/// Where to say what a player tells of itself.
pub type Hears = Box<dyn Fn(i32) + Send + Sync>;

/// Media Foundation itself. Looked for when it is wanted: some editions of Windows come without it, and this program would
/// not even start there if it named the library.
pub struct Media {
    library: HMODULE,
}

impl Media {
    /// Once on the thread that is to use it.
    pub fn start() -> Option<Media> {
        type Start = unsafe extern "system" fn(u32, u32) -> HRESULT;
        // SAFETY: a library of Windows' own, from its own folder; the function is of the type it is written down as.
        unsafe {
            let library =
                LoadLibraryExW(w!("mfplat.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
            let start = GetProcAddress(library, s!("MFStartup"))?;
            let start: Start = std::mem::transmute(start);
            start(MF_VERSION, MFSTARTUP_LITE).is_ok().then_some(())?;
            Some(Media { library })
        }
    }

    /// What a film is drawn with.
    fn graphics(&self) -> windows::core::Result<IMFDXGIDeviceManager> {
        type Create =
            unsafe extern "system" fn(*mut u32, *mut Option<IMFDXGIDeviceManager>) -> HRESULT;
        let (mut token, mut made, mut device) = (0, None, None::<ID3D11Device>);
        // SAFETY: the function is of the type it is written down as, and what is written to outlives the calls.
        unsafe {
            let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT;
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                flags,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                None,
            )?;
            let device = device.ok_or_else(windows::core::Error::empty)?;
            // It is used by threads of Media Foundation's.
            let _ = device
                .cast::<ID3D11Multithread>()?
                .SetMultithreadProtected(true);
            let create = GetProcAddress(self.library, s!("MFCreateDXGIDeviceManager"));
            let create: Create =
                std::mem::transmute(create.ok_or_else(windows::core::Error::empty)?);
            create(&mut token, &mut made).ok()?;
            let made = made.ok_or_else(windows::core::Error::empty)?;
            made.ResetDevice(&device, token)?;
            Ok(made)
        }
    }

    fn attributes(&self) -> windows::core::Result<IMFAttributes> {
        type Create = unsafe extern "system" fn(*mut Option<IMFAttributes>, u32) -> HRESULT;
        let mut made = None;
        // SAFETY: the function is of the type it is written down as, and `made` outlives the call.
        unsafe {
            let create = GetProcAddress(self.library, s!("MFCreateAttributes"));
            let create: Create =
                std::mem::transmute(create.ok_or_else(windows::core::Error::empty)?);
            create(&mut made, 4).ok()?;
        }
        made.ok_or_else(windows::core::Error::empty)
    }

    fn kind(&self) -> windows::core::Result<IMFMediaType> {
        type Create = unsafe extern "system" fn(*mut Option<IMFMediaType>) -> HRESULT;
        let mut made = None;
        // SAFETY: as above.
        unsafe {
            let create = GetProcAddress(self.library, s!("MFCreateMediaType"));
            let create: Create =
                std::mem::transmute(create.ok_or_else(windows::core::Error::empty)?);
            create(&mut made).ok()?;
        }
        made.ok_or_else(windows::core::Error::empty)
    }

    /// What reads this piece by piece. It is in a library of its own.
    fn reads(&self, of: &IMFByteStream) -> windows::core::Result<IMFSourceReader> {
        type Create = unsafe extern "system" fn(
            *mut c_void,
            *mut c_void,
            *mut Option<IMFSourceReader>,
        ) -> HRESULT;
        let mut made = None;
        // SAFETY: as in [`Self::start`]. `of` is only borrowed, and what is made holds it by itself.
        unsafe {
            let library =
                LoadLibraryExW(w!("mfreadwrite.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)?;
            let create = GetProcAddress(library, s!("MFCreateSourceReaderFromByteStream"));
            let create: Create =
                std::mem::transmute(create.ok_or_else(windows::core::Error::empty)?);
            create(of.as_raw(), std::ptr::null_mut(), &mut made).ok()?;
        }
        made.ok_or_else(windows::core::Error::empty)
    }

    fn stream(&self, of: &IStream) -> windows::core::Result<IMFByteStream> {
        type Create = unsafe extern "system" fn(*mut c_void, *mut Option<IMFByteStream>) -> HRESULT;
        let mut made = None;
        // SAFETY: as above. `of` is only borrowed, and what is made holds it by itself.
        unsafe {
            let create = GetProcAddress(self.library, s!("MFCreateMFByteStreamOnStream"));
            let create: Create =
                std::mem::transmute(create.ok_or_else(windows::core::Error::empty)?);
            create(of.as_raw(), &mut made).ok()?;
        }
        made.ok_or_else(windows::core::Error::empty)
    }
}

/// Does this with Media Foundation on a thread of its own, on which nothing else is done.
pub fn alone(does: impl FnOnce(Option<&Media>)) {
    // SAFETY: no pointers; undone below on the same thread, once all that was made with it is gone.
    let here = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    does(Media::start().as_ref());
    if here {
        // SAFETY: as above.
        unsafe { CoUninitialize() };
    }
}

impl Drop for Media {
    fn drop(&mut self) {
        type Stop = unsafe extern "system" fn() -> HRESULT;
        // SAFETY: as above. The library stays loaded: threads of its own may be on their way out.
        unsafe {
            if let Some(stop) = GetProcAddress(self.library, s!("MFShutdown")) {
                let stop: Stop = std::mem::transmute(stop);
                let _ = stop();
            }
        }
    }
}

/// A tape as Windows reads a file. It is only read, on whatever thread Media Foundation does that on.
#[implement(IStream)]
struct Stream(Arc<Reader>);

impl ISequentialStream_Impl for Stream_Impl {
    fn Read(&self, to: *mut c_void, room: u32, came: *mut u32) -> HRESULT {
        if to.is_null() {
            return E_POINTER;
        }
        // SAFETY: whoever calls has so much room there, and a place for how much came or none.
        let got = unsafe {
            to.cast::<u8>().write_bytes(0, room as usize);
            let to = std::slice::from_raw_parts_mut(to.cast(), room as usize);
            let got = self.0.read(to);
            if !came.is_null() {
                *came = got.unwrap_or(0) as u32;
            }
            got
        };
        got.map_or(STG_E_READFAULT, |_| S_OK)
    }

    fn Write(&self, _: *const c_void, _: u32, _: *mut u32) -> HRESULT {
        E_NOTIMPL
    }
}

impl IStream_Impl for Stream_Impl {
    fn Seek(&self, by: i64, from: STREAM_SEEK, now: *mut u64) -> windows::core::Result<()> {
        let from = match from {
            STREAM_SEEK_SET => 0,
            STREAM_SEEK_CUR => self.0.at(),
            STREAM_SEEK_END => self.0.size(),
            _ => return Err(STG_E_INVALIDFUNCTION.into()),
        };
        let to = (from as i64).checked_add(by);
        let to = to.and_then(|to| usize::try_from(to).ok());
        let to = to.ok_or(STG_E_INVALIDFUNCTION)?;
        self.0.go_to(to);
        if !now.is_null() {
            // SAFETY: whoever calls gave a place for it.
            unsafe { *now = to as u64 };
        }
        Ok(())
    }

    fn Stat(&self, to: *mut STATSTG, _: &STATFLAG) -> windows::core::Result<()> {
        if to.is_null() {
            return Err(E_POINTER.into());
        }
        let about = STATSTG {
            r#type: STGTY_STREAM.0 as u32,
            cbSize: self.0.size() as u64,
            ..STATSTG::default()
        };
        // SAFETY: as above. Nothing is there yet that would have to be let go of.
        unsafe { to.write(about) };
        Ok(())
    }

    fn SetSize(&self, _: u64) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn CopyTo(
        &self,
        _: windows::core::Ref<IStream>,
        _: u64,
        _: *mut u64,
        _: *mut u64,
    ) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn Commit(&self, _: &STGC) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn Revert(&self) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn LockRegion(&self, _: u64, _: u64, _: &LOCKTYPE) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn UnlockRegion(&self, _: u64, _: u64, _: u32) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn Clone(&self) -> windows::core::Result<IStream> {
        Err(E_NOTIMPL.into())
    }
}

/// Plays one thing. Silent once it is dropped.
struct Engine(IMFMediaEngineEx, Arc<Reader>);

#[implement(IMFMediaEngineNotify)]
struct Ear(Hears);

impl IMFMediaEngineNotify_Impl for Ear_Impl {
    fn EventNotify(&self, event: u32, _: usize, _: u32) -> windows::core::Result<()> {
        (self.0)(event as i32);
        Ok(())
    }
}

impl Engine {
    /// `film` is what a picture is drawn with and to. Without it there is none.
    fn new(
        media: &Media,
        tape: &Arc<Tape>,
        film: Option<(&IMFDXGIDeviceManager, &IUnknown)>,
        hears: Hears,
    ) -> windows::core::Result<Engine> {
        // SAFETY: COM and Media Foundation were started on this thread, or the calls fail. Each thing made here is counted by
        // whoever holds it.
        unsafe {
            let class = &CLSID_MFMediaEngineClassFactory;
            let factory: IMFMediaEngineClassFactory =
                CoCreateInstance(class, None, CLSCTX_INPROC_SERVER)?;
            let about = media.attributes()?;
            let ear: IMFMediaEngineNotify = Ear(hears).into();
            about.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &ear)?;
            let flags = match film {
                None => MF_MEDIA_ENGINE_AUDIOONLY,
                Some((graphics, to)) => {
                    let format = DXGI_FORMAT_B8G8R8A8_UNORM.0 as u32;
                    about.SetUnknown(&MF_MEDIA_ENGINE_DXGI_MANAGER, graphics)?;
                    about.SetUnknown(&MF_MEDIA_ENGINE_PLAYBACK_VISUAL, to)?;
                    about.SetUINT32(&MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, format)?;
                    MF_MEDIA_ENGINE_FORCEMUTE
                }
            };
            let engine: IMFMediaEngineEx =
                factory.CreateInstance(flags.0 as u32, &about)?.cast()?;
            let engine = Engine(engine, Arc::new(Reader::new(tape.clone())));
            let stream = media.stream(&Stream(engine.1.clone()).into())?;
            // The name tells what is in it.
            let name = BSTR::from(if film.is_some() {
                "film.mp4"
            } else {
                "song.m4a"
            });
            engine.0.SetSourceFromByteStream(&stream, &name)?;
            Ok(engine)
        }
    }

    fn pause(&self, on: bool) {
        // SAFETY: the engine is alive as long as this. One that cannot do it says so in an event.
        let _ = unsafe {
            match on {
                true => self.0.Pause(),
                false => self.0.Play(),
            }
        };
    }

    /// Whether it goes there. It says so once it is.
    fn seek(&self, to: f64) -> bool {
        // SAFETY: as above.
        unsafe { self.0.SetCurrentTime(to) }.is_ok()
    }

    /// From here on it has something to play.
    fn is_ready(&self) -> bool {
        // SAFETY: as above.
        i32::from(unsafe { self.0.GetReadyState() }) >= MF_MEDIA_ENGINE_READY_HAVE_CURRENT_DATA.0
    }

    fn at(&self) -> f64 {
        // SAFETY: as above.
        unsafe { self.0.GetCurrentTime() }.max(0.0)
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        // It may wait for something of the tape, and would be waited for.
        self.1.shut();
        // SAFETY: nothing is asked of it after this.
        let _ = unsafe { self.0.Shutdown() };
    }
}

/// Reads a song as it sounds, for whoever plays it.
pub struct Decoder {
    reader: IMFSourceReader,
    rate: u32,
    sides: usize,
    /// It was put there, in units of 100 nanoseconds, and what is before that is left out.
    from: i64,
}

const AUDIO: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
const UNITS: f64 = 1e7;

impl Decoder {
    /// Waits for what of the tape is not here yet, until that is shut. For [`alone`].
    pub fn new(media: &Media, tape: &Arc<Reader>) -> windows::core::Result<Decoder> {
        // SAFETY: COM and Media Foundation were started on this thread. Each thing made here is counted by whoever holds it.
        unsafe {
            let stream = media.stream(&Stream(tape.clone()).into())?;
            stream
                .cast::<IMFAttributes>()?
                .SetString(&MF_BYTESTREAM_CONTENT_TYPE, w!("audio/mp4"))?;
            let reader = media.reads(&stream)?;
            reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
            reader.SetStreamSelection(AUDIO, true)?;
            let kind = media.kind()?;
            kind.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
            kind.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float)?;
            reader.SetCurrentMediaType(AUDIO, None, &kind)?;
            let mut decoder = Decoder {
                reader,
                rate: 0,
                sides: 0,
                from: 0,
            };
            decoder.look()?;
            Ok(decoder)
        }
    }

    /// How it sounds from here on.
    fn look(&mut self) -> windows::core::Result<()> {
        // SAFETY: the reader is alive as long as this.
        unsafe {
            let kind = self.reader.GetCurrentMediaType(AUDIO)?;
            self.rate = kind.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)?;
            self.sides = kind.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)? as usize;
        }
        match self.rate > 0 && self.sides > 0 {
            true => Ok(()),
            false => Err(windows::core::Error::empty()),
        }
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// In seconds.
    pub fn length(&self) -> Option<f64> {
        let all = MF_SOURCE_READER_MEDIASOURCE.0 as u32;
        // SAFETY: as above.
        let of = unsafe { self.reader.GetPresentationAttribute(all, &MF_PD_DURATION) }.ok()?;
        u64::try_from(&of)
            .ok()
            .filter(|of| *of > 0)
            .map(|of| of as f64 / UNITS)
    }

    pub fn seek(&mut self, to: f64) -> windows::core::Result<()> {
        self.from = (to.max(0.0) * UNITS) as i64;
        let to = PROPVARIANT::from(self.from);
        // SAFETY: as above; both places outlive the call.
        unsafe { self.reader.SetCurrentPosition(&GUID::zeroed(), &to) }
    }

    /// Adds the next of it. False once there is no more.
    pub fn next(&mut self, to: &mut Vec<[f32; 2]>) -> windows::core::Result<bool> {
        let (mut flags, mut at, mut sample) = (0, 0, None);
        // SAFETY: as above; the places outlive the call.
        unsafe {
            let (flags, at, sample) = (Some(&raw mut flags), Some(&raw mut at), &raw mut sample);
            self.reader
                .ReadSample(AUDIO, 0, None, flags, at, Some(sample))?;
        }
        if flags & MF_SOURCE_READERF_ERROR.0 as u32 != 0 {
            return Err(windows::core::Error::empty());
        }
        if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 {
            self.look()?;
        }
        if let Some(sample) = sample {
            // It begins with the part that has this place in it.
            let before = (self.from - at).max(0) as f64 / UNITS * f64::from(self.rate);
            self.read(&sample, before.round() as usize, to)?;
        }
        Ok(flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 == 0)
    }

    fn read(
        &self,
        sample: &IMFSample,
        before: usize,
        to: &mut Vec<[f32; 2]>,
    ) -> windows::core::Result<()> {
        // SAFETY: the buffer is Media Foundation's, and is read only while it is locked, no further than it says.
        unsafe {
            let buffer: IMFMediaBuffer = sample.ConvertToContiguousBuffer()?;
            let (mut data, mut length) = (std::ptr::null_mut(), 0);
            buffer.Lock(&mut data, None, Some(&mut length))?;
            if !data.is_null() {
                let bytes = std::slice::from_raw_parts(data, length as usize);
                let number = |four: &[u8]| f32::from_le_bytes([four[0], four[1], four[2], four[3]]);
                let frames = bytes.chunks_exact(4 * self.sides).skip(before);
                to.extend(frames.map(|frame| {
                    let left = number(frame);
                    // With one side it is the same on both. Of more than two the others are left out.
                    let right = frame.get(4..8).map_or(left, number);
                    [left, right]
                }));
            }
            buffer.Unlock()
        }
    }
}

/// One song.
pub struct Machine(Engine);

impl Machine {
    pub fn new(media: &Media, song: &Arc<Tape>, hears: Hears) -> windows::core::Result<Machine> {
        Engine::new(media, song, None, hears).map(Machine)
    }

    pub fn pause(&self, on: bool) {
        self.0.pause(on);
    }

    pub fn seek(&self, to: f64) {
        self.0.seek(to);
    }

    pub fn volume(&self, part: f64, muted: bool) {
        let engine = &self.0 .0;
        // SAFETY: as above.
        let _ = unsafe { engine.SetVolume(part).and(engine.SetMuted(muted)) };
    }

    /// Where it is, how long it is, and whether it goes on. None while it is not known.
    pub fn place(&self) -> Option<(f64, Option<f64>, bool)> {
        let engine = &self.0 .0;
        // SAFETY: as above.
        let (of, rests) = unsafe { (engine.GetDuration(), engine.IsPaused().as_bool()) };
        let of = Some(of).filter(|t| t.is_finite() && *t > 0.0);
        self.0.is_ready().then(|| (self.0.at(), of, !rests))
    }
}

/// The film to a song, in [`stage`].
pub struct Film {
    engine: Engine,
    goes: Option<bool>,
    /// It was put somewhere, and is not there yet.
    sought: bool,
    drawn: bool,
}

impl Film {
    pub fn new(media: &Media, film: &Arc<Tape>, hears: Hears) -> windows::core::Result<Film> {
        let to: IUnknown = stage::visual()
            .ok_or_else(windows::core::Error::empty)?
            .cast()?;
        let graphics = media.graphics()?;
        let engine = Engine::new(media, film, Some((&graphics, &to)), hears)?;
        Ok(Film {
            engine,
            goes: None,
            sought: false,
            drawn: false,
        })
    }

    /// What it told of itself. True once there is something to be seen.
    pub fn hears(&mut self, event: i32) -> bool {
        if event == MF_MEDIA_ENGINE_EVENT_SEEKED.0 {
            self.sought = false;
        }
        let first = event == MF_MEDIA_ENGINE_EVENT_FIRSTFRAMEREADY.0;
        if first || event == MF_MEDIA_ENGINE_EVENT_FORMATCHANGE.0 {
            let (mut wide, mut high) = (0, 0);
            // SAFETY: the engine is alive as long as this, and the places outlive the calls.
            unsafe {
                let engine = &self.engine.0;
                let known = engine.GetNativeVideoSize(Some(&mut wide), Some(&mut high));
                if known.is_ok() && wide > 0 && high > 0 {
                    let all = RECT {
                        left: 0,
                        top: 0,
                        right: wide as i32,
                        bottom: high as i32,
                    };
                    let _ = engine.UpdateVideoStream(None, Some(&all), None);
                    stage::drawn(wide as f32, high as f32);
                    self.drawn = true;
                }
            }
        }
        self.drawn
    }

    /// The song is there, and goes on or not. While nobody watches the film rests, and it is put to the song's place after.
    pub fn follow(&mut self, at: f64, plays: bool, watched: bool) {
        if !self.engine.is_ready() {
            return;
        }
        if !watched {
            if self.goes.replace(false) != Some(false) {
                self.engine.pause(true);
            }
            return;
        }
        let engine = &self.engine;
        let off = engine.at() - at;
        if !self.sought {
            if off.abs() > APART {
                self.sought = engine.seek(at);
            } else {
                let pace = match off {
                    _ if off.abs() < NEAR => 1.0,
                    _ if off > 0.0 => 1.0 - PACE,
                    _ => 1.0 + PACE,
                };
                // It forgets it when it begins.
                // SAFETY: as above.
                unsafe {
                    if engine.0.GetPlaybackRate() != pace {
                        let _ = engine.0.SetPlaybackRate(pace);
                    }
                }
            }
        }
        if self.goes.replace(plays) != Some(plays) {
            engine.pause(!plays);
        }
    }

    /// The song was put there.
    pub fn seek(&mut self, to: f64) {
        self.sought = self.engine.seek(to);
    }

    /// The same song begins once more, here. The film rests until that is heard.
    pub fn again(&mut self, from: f64) {
        self.engine.pause(true);
        self.goes = Some(false);
        self.seek(from);
    }
}
