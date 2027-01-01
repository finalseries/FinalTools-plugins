//! Windows' sound: files are read, the film is heard, and what is said into the microphone is written down.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use lang::{tr, Text};
use windows::core::{s, w, Interface, Result, GUID, HRESULT, HSTRING};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{CloseHandle, E_ACCESSDENIED, E_FAIL, HANDLE};
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IStream, CLSCTX_ALL,
    COINIT_MULTITHREADED, STGM_READ,
};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::Win32::UI::Shell::SHCreateMemStream;

use crate::mix::Mix;
use crate::sound::{at_our_rate, too_long, Wave, LONGEST, RATE};
use crate::store::{Device, Out};

/// What the output has in hand, in units of 100 nanoseconds. What changes is heard after this long at most.
const AHEAD: i64 = 600_000;
/// Samples as numbers from -1 to 1.
const FLOAT: u16 = 3;
/// How long to wait when there is no output, or it went away.
const LOOK: Duration = Duration::from_millis(500);
/// How long the start of what is heard takes to be there, and its end to be gone, in samples.
const SOFT: usize = RATE as usize / 100;
/// The longest that is written down, in seconds.
pub const LONGEST_LINE: usize = 90;

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

/// COM on a thread of its own, as long as this is there.
struct Com;

impl Com {
    fn start() -> Com {
        // SAFETY: the first call of a thread that was made for it. It is ended on the same one.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        Com
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: as above; whatever used COM on this thread was declared later, and is gone.
        unsafe { CoUninitialize() };
    }
}

// Files.

/// The samples of a sound file, or of the sound of a film.
pub fn decode(bytes: &[u8]) -> std::result::Result<Wave, String> {
    let read = thread::scope(|scope| {
        let read = scope.spawn(|| {
            let _com = Com::start();
            read(bytes)
        });
        read.join().unwrap_or(Err(E_FAIL.into()))
    });
    match read {
        Ok(Some(wave)) => Ok(wave),
        Ok(None) => Err(too_long()),
        Err(_) => Err(tr!(
            "这个声音文件打不开，可以换成 MP3、WAV 或 M4A",
            "Couldn’t open this sound file. Try an MP3, WAV, or M4A instead."
        )
        .into()),
    }
}

/// A function of a library of Windows'. Some editions come without Media Foundation, and this program would not even start
/// there if it named it.
///
/// # Safety
/// `F` has to be the type of the function.
unsafe fn found<F: Copy>(library: windows::core::PCWSTR, name: windows::core::PCSTR) -> Result<F> {
    const { assert!(size_of::<F>() == size_of::<usize>()) };
    // SAFETY: a library from Windows' own folder; it stays loaded, so the function stays where it is.
    unsafe {
        let library = LoadLibraryExW(library, None, LOAD_LIBRARY_SEARCH_SYSTEM32)?;
        let function =
            GetProcAddress(library, name).ok_or_else(windows::core::Error::from_thread)?;
        Ok(std::mem::transmute_copy(&function))
    }
}

/// How much of each channel the left and the right ear get. `mask` says where the speakers stand, one bit for each.
fn shares(channels: usize, mask: u32) -> Vec<[f32; 2]> {
    if channels <= 2 {
        return [[1., 0.], [0., 1.]][..channels].to_vec();
    }
    // As they are where nobody says so: 3, 4, 5, 6, 7 and 8 of them.
    let usual = [0x7, 0x33, 0x37, 0x3f, 0x70f, 0x63f];
    let mask = match mask.count_ones() as usize == channels {
        true => mask,
        false => usual.get(channels - 3).copied().unwrap_or(0),
    };
    let stand = (0..32).map(|n| 1u32 << n).filter(|bit| mask & bit != 0);
    let part = |bit| match bit {
        0x1 => [1., 0.],
        0x2 => [0., 1.],
        // Behind, beside, and a bit to one side.
        0x10 | 0x40 | 0x200 => [0.7, 0.],
        0x20 | 0x80 | 0x400 => [0., 0.7],
        // The one in the middle has what is said.
        0x4 => [0.7; 2],
        _ => [0.5; 2],
    };
    let all = stand.map(part).chain(std::iter::repeat([0.5; 2]));
    all.take(channels).collect()
}

/// How many frames there are too few before one that is heard so long after the first, in ten millionths of a second.
fn missing(time: i64, rate: u32, there: usize) -> usize {
    let frames = i128::from(time.max(0)) * i128::from(rate) / 10_000_000;
    usize::try_from(frames).map_or(usize::MAX / 4, |all| all.saturating_sub(there))
}

/// None when it is too long.
fn read(bytes: &[u8]) -> Result<Option<Wave>> {
    type Start = unsafe extern "system" fn(u32, u32) -> HRESULT;
    type Stop = unsafe extern "system" fn() -> HRESULT;
    type Type = unsafe extern "system" fn(*mut Option<IMFMediaType>) -> HRESULT;
    type Bytes = unsafe extern "system" fn(*mut c_void, *mut Option<IMFByteStream>) -> HRESULT;
    type Reader = unsafe extern "system" fn(
        *mut c_void,
        *mut c_void,
        *mut Option<IMFSourceReader>,
    ) -> HRESULT;
    struct Started(Stop);
    impl Drop for Started {
        fn drop(&mut self) {
            // SAFETY: it was started, and what was made with it is gone.
            let _ = unsafe { (self.0)() };
        }
    }
    let gone = || windows::core::Error::from(E_FAIL);
    let sound = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
    let plat = w!("mfplat.dll");
    // SAFETY: the functions are of the types that Windows' headers give them, and all places outlive the calls that write to
    // them. The stream has a copy of the bytes.
    unsafe {
        let start: Start = found(plat, s!("MFStartup"))?;
        let stop: Stop = found(plat, s!("MFShutdown"))?;
        let kind: Type = found(plat, s!("MFCreateMediaType"))?;
        let on: Bytes = found(plat, s!("MFCreateMFByteStreamOnStream"))?;
        let reads: Reader = found(
            w!("mfreadwrite.dll"),
            s!("MFCreateSourceReaderFromByteStream"),
        )?;
        start(MF_VERSION, MFSTARTUP_LITE).ok()?;
        let _started = Started(stop);
        let stream: IStream = SHCreateMemStream(Some(bytes)).ok_or_else(gone)?;
        let mut made = None;
        on(stream.as_raw(), &mut made).ok()?;
        let stream = made.ok_or_else(gone)?;
        let mut made = None;
        reads(stream.as_raw(), std::ptr::null_mut(), &mut made).ok()?;
        let reader = made.ok_or_else(gone)?;
        reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
        reader.SetStreamSelection(sound, true)?;
        let mut made = None;
        kind(&mut made).ok()?;
        let float = made.ok_or_else(gone)?;
        let set = |what: &GUID, to: &GUID| float.SetGUID(what, to);
        set(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        set(&MF_MT_SUBTYPE, &MFAudioFormat_Float)?;
        reader.SetCurrentMediaType(sound, None, &float)?;
        let form = || {
            let is = reader.GetCurrentMediaType(sound)?;
            let channels = is.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)? as usize;
            let rate = is.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)?;
            // Many files with two do not say which ones they are.
            let mask = is.GetUINT32(&MF_MT_AUDIO_CHANNEL_MASK).unwrap_or(0);
            match (1..=64).contains(&channels) && (4000..=400_000).contains(&rate) {
                true => Ok((channels, rate, mask)),
                false => Err(gone()),
            }
        };
        let (mut channels, mut rate, mut mask) = form()?;
        let mut parts = shares(channels, mask);
        let mut ears = channels.min(2);
        let mut samples: Vec<i16> = Vec::new();
        let (mut first, mut gap) = (None, false);
        loop {
            let (mut flags, mut time, mut sample) = (0, 0, None);
            let (says, then) = (Some(&raw mut flags), Some(&raw mut time));
            reader.ReadSample(sound, 0, None, says, then, Some(&mut sample))?;
            let has = |flag: MF_SOURCE_READER_FLAG| flags & flag.0 as u32 != 0;
            if has(MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED) {
                // Some only say so with the first samples what they are. Nobody hears one that becomes another later.
                let now = form()?;
                if !samples.is_empty() && now != (channels, rate, mask) {
                    return Err(gone());
                }
                (channels, rate, mask) = now;
                (ears, parts) = (channels.min(2), shares(channels, mask));
            }
            gap |= has(MF_SOURCE_READERF_STREAMTICK);
            if let Some(sample) = sample {
                let first = *first.get_or_insert(if gap { 0 } else { time });
                if std::mem::take(&mut gap) {
                    // Nothing is there for a while, and what comes then keeps its place.
                    let quiet = missing(time - first, rate, samples.len() / ears);
                    if samples.len() / ears + quiet > LONGEST * rate as usize {
                        return Ok(None);
                    }
                    samples.resize(samples.len() + quiet * ears, 0);
                }
                let buffer = sample.ConvertToContiguousBuffer()?;
                let (mut at, mut size) = (std::ptr::null_mut(), 0);
                buffer.Lock(&mut at, None, Some(&mut size))?;
                // Windows keeps so many bytes there until they are unlocked. They need not lie where floats do.
                let part = std::slice::from_raw_parts(at.cast_const(), size as usize);
                for frame in part.chunks_exact(channels * 4) {
                    let one = |c: usize| {
                        let at = c * 4;
                        f32::from_le_bytes([frame[at], frame[at + 1], frame[at + 2], frame[at + 3]])
                    };
                    let mut both = [0.; 2];
                    for (c, part) in parts.iter().enumerate() {
                        let sample = one(c);
                        both[0] += sample * part[0];
                        both[1] += sample * part[1];
                    }
                    let both = both.map(|s| (s.clamp(-1., 1.) * 32767.).round() as i16);
                    samples.extend(&both[..ears]);
                }
                buffer.Unlock()?;
            }
            if samples.len() / ears > LONGEST * rate as usize {
                return Ok(None);
            }
            if has(MF_SOURCE_READERF_ENDOFSTREAM) {
                break;
            }
            if has(MF_SOURCE_READERF_ERROR) {
                return Err(gone());
            }
        }
        Ok(Some(Wave::new(ears, at_our_rate(ears, rate, samples))))
    }
}

// Where it is heard, and with what.

/// Those of one kind that are there now, and what the one is called that Windows has chosen.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Kind {
    pub all: Vec<Device>,
    pub usual: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Devices {
    pub outputs: Kind,
    pub mics: Kind,
}

/// What is there now. It may take a while.
pub fn devices() -> Devices {
    // The tests do not ask what this computer has.
    if cfg!(test) {
        return Devices::default();
    }
    let ask = || {
        let _com = Com::start();
        let kind = |flow| kind(flow).unwrap_or_default();
        Devices {
            outputs: kind(eRender),
            mics: kind(eCapture),
        }
    };
    thread::scope(|scope| scope.spawn(ask).join().unwrap_or_default())
}

fn enumerator() -> Result<IMMDeviceEnumerator> {
    // SAFETY: COM runs on this thread.
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}

fn kind(flow: EDataFlow) -> Result<Kind> {
    let all = enumerator()?;
    let called = |device: &IMMDevice| -> Result<String> {
        // SAFETY: calls on objects of this thread. The value frees itself.
        let name = unsafe {
            let store = device.OpenPropertyStore(STGM_READ)?;
            store.GetValue(&PKEY_Device_FriendlyName)?
        };
        Ok(name.to_string())
    };
    let one = |device: IMMDevice| -> Result<Device> {
        let (id, name) = (id(&device)?, called(&device)?);
        Ok(Device { id, name })
    };
    // SAFETY: as above.
    unsafe {
        let there = all.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)?;
        let count = there.GetCount()?;
        // One that goes away meanwhile is left out.
        let devices = (0..count).filter_map(|n| one(there.Item(n).ok()?).ok());
        let usual = all.GetDefaultAudioEndpoint(flow, eMultimedia);
        Ok(Kind {
            all: devices.collect(),
            usual: usual.and_then(|device| called(&device)).ok(),
        })
    }
}

// What is heard.

struct Shared {
    mix: Mutex<Arc<Mix>>,
    out: Mutex<Out>,
    /// Which second is heard, and when it was.
    clock: Mutex<Option<(f32, Instant)>>,
    stops: AtomicBool,
}

/// Plays a mix from somewhere on. Silent once it is dropped.
pub struct Speaker {
    shared: Arc<Shared>,
    since: Instant,
}

impl Speaker {
    pub fn new(mix: Arc<Mix>, from: f32, out: Out) -> Speaker {
        let shared = Arc::new(Shared {
            mix: Mutex::new(mix),
            out: Mutex::new(out),
            clock: Mutex::default(),
            stops: AtomicBool::new(false),
        });
        // Nothing is heard in the tests.
        if !cfg!(test) {
            let shared = shared.clone();
            thread::spawn(move || {
                let _com = Com::start();
                play(&shared, from);
            });
        }
        let since = Instant::now();
        Speaker { shared, since }
    }

    /// Something else is heard from now on, at the same place.
    pub fn change(&self, mix: Arc<Mix>) {
        *lock(&self.shared.mix) = mix;
    }

    /// It is louder from now on, or comes from another output, at the same place.
    pub fn turn(&self, out: Out) {
        *lock(&self.shared.out) = out;
    }

    /// Which second is heard now. None while there is no sound, which it may come to later or never.
    pub fn second(&self) -> Option<f32> {
        let (second, then) = (*lock(&self.shared.clock))?;
        Some(second + then.elapsed().as_secs_f32().min(0.2))
    }

    /// How long ago it began.
    pub fn began(&self) -> Duration {
        self.since.elapsed()
    }

    #[cfg(test)]
    pub fn tells(&self, second: f32) {
        *lock(&self.shared.clock) = Some((second, Instant::now()));
    }

    #[cfg(test)]
    pub fn mix(&self) -> Arc<Mix> {
        lock(&self.shared.mix).clone()
    }

    #[cfg(test)]
    pub fn out(&self) -> Out {
        lock(&self.shared.out).clone()
    }
}

impl Drop for Speaker {
    fn drop(&mut self) {
        self.shared.stops.store(true, Ordering::Relaxed);
    }
}

struct Event(HANDLE);

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: it is this one's own, and closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// The format of all that goes in or out here.
fn format(channels: u16) -> WAVEFORMATEX {
    let size = channels * 4;
    WAVEFORMATEX {
        wFormatTag: FLOAT,
        nChannels: channels,
        nSamplesPerSec: RATE,
        nAvgBytesPerSec: RATE * u32::from(size),
        nBlockAlign: size,
        wBitsPerSample: 32,
        cbSize: 0,
    }
}

fn id(of: &IMMDevice) -> Result<String> {
    // SAFETY: calls on an object of this thread. The text is copied, and then given back.
    unsafe {
        let id = of.GetId()?;
        let copy = id.to_string();
        CoTaskMemFree(Some(id.0.cast()));
        Ok(copy?)
    }
}

/// The device with this [`id`](Device::id). When it is not there, or none was said, it is the one that Windows has chosen.
/// True when it is another one than was said.
fn device(
    all: &IMMDeviceEnumerator,
    flow: EDataFlow,
    wanted: Option<&str>,
) -> Result<(IMMDevice, bool)> {
    let there = |id: &str| {
        // SAFETY: calls on objects of this thread.
        unsafe {
            let device = all.GetDevice(&HSTRING::from(id)).ok()?;
            (device.GetState().ok()? == DEVICE_STATE_ACTIVE).then_some(device)
        }
    };
    if let Some(device) = wanted.and_then(there) {
        return Ok((device, false));
    }
    // SAFETY: as above.
    let usual = unsafe { all.GetDefaultAudioEndpoint(flow, eMultimedia) }?;
    Ok((usual, wanted.is_some()))
}

/// Opens an output or a microphone. It says `ready` when there is something to do.
fn open(of: &IMMDevice, channels: u16, ready: &Event) -> Result<IAudioClient> {
    let how = AUDCLNT_STREAMFLAGS_EVENTCALLBACK
        | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
        | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
    let format = format(channels);
    // SAFETY: COM runs on this thread, and `format` outlives the call that reads it. The event is closed after the client.
    unsafe {
        let client: IAudioClient = of.Activate(CLSCTX_ALL, None)?;
        client.Initialize(AUDCLNT_SHAREMODE_SHARED, how, AHEAD, 0, &format, None)?;
        client.SetEventHandle(ready.0)?;
        Ok(client)
    }
}

fn event() -> Result<Event> {
    // SAFETY: a call without memory of ours.
    Ok(Event(unsafe { CreateEventW(None, false, false, None) }?))
}

fn play(shared: &Shared, from: f32) {
    let began = Instant::now();
    // Where the film was, and when. It goes on without sound, also while an output is opened.
    let mut was: Option<(f32, Instant)> = None;
    while !shared.stops.load(Ordering::Relaxed) {
        let now = || was.map_or(from, |(at, then)| at + then.elapsed().as_secs_f32());
        let turned = match song(shared, now) {
            Ok(false) => return,
            Ok(true) => true,
            Err(_) => false,
        };
        let last = lock(&shared.clock).take();
        was = last.or(was).or(Some((from, began)));
        if !turned {
            thread::sleep(LOOK);
        }
    }
}

/// Makes it so loud, from as loud as it was. It gets there little by little, so that nothing clicks.
fn turned(to: &mut [[f32; 2]], loud: &mut f32, want: f32) {
    let step = 1. / SOFT as f32;
    for to in to {
        *loud += (want - *loud).clamp(-step, step);
        *to = to.map(|s| s * *loud);
    }
}

/// Plays until it is to stop, or the mix is over. True when it is to go on from another output. `from` says where it begins
/// once the output is open, for that may take a while.
fn song(shared: &Shared, from: impl Fn() -> f32) -> Result<bool> {
    let ready = event()?;
    let Out {
        mut loud,
        device: wanted,
    } = lock(&shared.out).clone();
    let all = enumerator()?;
    let (output, _) = device(&all, eRender, wanted.as_deref())?;
    let (client, mine) = (open(&output, 2, &ready)?, id(&output)?);
    // Windows may choose another one meanwhile, and the one that was wanted may come back.
    let is_other = || {
        let now = device(&all, eRender, wanted.as_deref()).and_then(|(now, _)| id(&now));
        now.is_ok_and(|now| now != mine)
    };
    let mut looked = Instant::now();
    // SAFETY: calls without memory of ours, but for the numbers, which outlive them.
    let (render, clock, size) = unsafe {
        let render: IAudioRenderClient = client.GetService()?;
        let clock: IAudioClock = client.GetService()?;
        (render, clock, client.GetBufferSize()?)
    };
    // SAFETY: as above.
    let hertz = unsafe { clock.GetFrequency() }?.max(1) as f64;
    let first = (from() as f64 * RATE as f64) as usize;
    let mut next = first;
    let mut was = lock(&shared.mix).clone();
    let mut old = Vec::new();
    let mut goes = false;
    loop {
        let (want, mut moves) = {
            let out = lock(&shared.out);
            (out.loud, out.device != wanted)
        };
        if looked.elapsed() > LOOK {
            looked = Instant::now();
            moves |= is_other();
        }
        let ended = shared.stops.load(Ordering::Relaxed);
        let stops = ended || moves;
        // SAFETY: as above.
        let free = size - unsafe { client.GetCurrentPadding() }?;
        if free > 0 {
            let mix = lock(&shared.mix).clone();
            // SAFETY: Windows gives room for so many frames of the format above, two floats each, until it gets them back.
            // They are zeros before anybody reads them.
            unsafe {
                let to = render.GetBuffer(free)?.cast::<[f32; 2]>();
                to.write_bytes(0, free as usize);
                let to = std::slice::from_raw_parts_mut(to, free as usize);
                mix.render(next, to);
                if !Arc::ptr_eq(&mix, &was) {
                    // The one goes while the other comes.
                    old.resize(to.len(), [0.; 2]);
                    was.render(next, &mut old);
                    for (n, (to, old)) in to.iter_mut().zip(&old).enumerate() {
                        let part = (n as f32 / SOFT as f32).min(1.);
                        *to = [0, 1].map(|c| old[c] + (to[c] - old[c]) * part);
                    }
                    was = mix;
                }
                for (n, to) in to.iter_mut().enumerate() {
                    let begins = ((next - first + n) as f32 / SOFT as f32).min(1.);
                    let ends = if stops {
                        (1. - n as f32 / SOFT as f32).max(0.)
                    } else {
                        1.
                    };
                    *to = to.map(|s| s * begins * ends);
                }
                turned(to, &mut loud, want);
                render.ReleaseBuffer(free, 0)?;
            }
            next += free as usize;
        }
        if !goes {
            // SAFETY: as above.
            unsafe { client.Start() }?;
            goes = true;
        }
        let over = next as f32 / RATE as f32 > was.whole + 1.;
        if stops || over {
            // What it has in hand is heard to its end, which is quiet.
            thread::sleep(Duration::from_nanos(AHEAD as u64 * 100));
            return Ok(moves && !ended && !over);
        }
        let mut heard = 0;
        // SAFETY: as above.
        unsafe { clock.GetPosition(&mut heard, None) }?;
        let second = (first as f64 / RATE as f64 + heard as f64 / hertz) as f32;
        if heard > 0 {
            *lock(&shared.clock) = Some((second, Instant::now()));
        }
        // SAFETY: the event is open. It is waited for only for a while, so that it is seen when all is to stop.
        unsafe { WaitForSingleObject(ready.0, 100) };
    }
}

// What is said.

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Ears {
    /// Windows opens the microphone.
    #[default]
    Opens,
    Hears,
    Deaf(Text),
}

#[derive(Default)]
struct Heard {
    is: Ears,
    samples: Vec<f32>,
    /// How loud the last moment was.
    loud: f32,
    /// The microphone that was chosen is not there, and nobody was told yet.
    other: bool,
}

/// Writes down what the microphone hears, until it is dropped.
pub struct Ear {
    heard: Arc<Mutex<Heard>>,
    stops: Arc<AtomicBool>,
    /// Closed when nothing more is written down.
    over: mpsc::Receiver<()>,
}

impl Ear {
    /// The microphone with this [`id`](Device::id), or the one that Windows has chosen.
    pub fn new(wanted: Option<String>) -> Ear {
        let (goes, over) = mpsc::channel::<()>();
        let ear = Ear {
            heard: Arc::default(),
            stops: Arc::default(),
            over,
        };
        // The tests do not listen.
        if !cfg!(test) {
            let (heard, stops) = (ear.heard.clone(), ear.stops.clone());
            thread::spawn(move || {
                let _goes = goes;
                let _com = Com::start();
                if let Err(e) = listen(&heard, &stops, wanted.as_deref()) {
                    let mut heard = lock(&heard);
                    let deaf = if heard.is == Ears::Hears {
                        Text::new("麦克风断开了", "The microphone was disconnected")
                    } else if e.code() == E_ACCESSDENIED {
                        Text::new("麦克风没有打开，到 Windows 设置里允许桌面应用使用麦克风", "The microphone is off. Let desktop apps access it in Windows Settings.")
                    } else {
                        Text::new(
                            "没有找到麦克风，可以选声音文件",
                            "No microphone was found. You can choose a sound file instead.",
                        )
                    };
                    heard.is = Ears::Deaf(deaf);
                }
            });
        }
        ear
    }

    pub fn is(&self) -> Ears {
        lock(&self.heard).is.clone()
    }

    /// Says once that another microphone hears than the one that was chosen, which is not there.
    pub fn is_other(&self) -> bool {
        std::mem::take(&mut lock(&self.heard).other)
    }

    /// How many seconds there are, and how loud it is.
    pub fn so_far(&self) -> (f32, f32) {
        let heard = lock(&self.heard);
        (heard.samples.len() as f32 / RATE as f32, heard.loud)
    }

    /// All that was heard, to the moment this is called.
    pub fn take(self) -> Vec<f32> {
        self.stops.store(true, Ordering::Relaxed);
        if self.is() == Ears::Hears {
            // The last of it is still written down. A microphone that hangs is not waited for.
            let _ = self.over.recv_timeout(Duration::from_millis(500));
        }
        std::mem::take(&mut lock(&self.heard).samples)
    }

    #[cfg(test)]
    pub fn hears(&self, samples: &[f32]) {
        lock(&self.heard).hears(samples);
    }

    #[cfg(test)]
    pub fn takes_another(&self) {
        lock(&self.heard).other = true;
    }

    #[cfg(test)]
    pub fn goes_deaf(&self, why: &'static str) {
        lock(&self.heard).is = Ears::Deaf(Text::same(why));
    }
}

impl Drop for Ear {
    fn drop(&mut self) {
        self.stops.store(true, Ordering::Relaxed);
    }
}

impl Heard {
    fn hears(&mut self, samples: &[f32]) {
        self.is = Ears::Hears;
        let room = LONGEST_LINE * RATE as usize - self.samples.len();
        self.samples.extend(&samples[..samples.len().min(room)]);
        let top = samples.iter().fold(0f32, |top, s| top.max(s.abs()));
        self.loud = top.max(self.loud * 0.8);
    }
}

impl Heard {
    /// Nothing was written down for so long, in ten millionths of a second.
    fn misses(&mut self, lost: u64) {
        let room = (LONGEST_LINE * RATE as usize - self.samples.len()) as u64;
        let lost = lost.saturating_mul(RATE.into()) / 10_000_000;
        let there = self.samples.len() + lost.min(room) as usize;
        self.samples.resize(there, 0.);
    }
}

fn listen(heard: &Mutex<Heard>, stops: &AtomicBool, wanted: Option<&str>) -> Result<()> {
    let ready = event()?;
    let (mic, other) = device(&enumerator()?, eCapture, wanted)?;
    let client = open(&mic, 1, &ready)?;
    // SAFETY: calls without memory of ours.
    let capture: IAudioCaptureClient = unsafe {
        let capture = client.GetService()?;
        client.Start()?;
        capture
    };
    lock(heard).other = other;
    let mut next = None;
    loop {
        // What is there when it is to stop is written down before it does.
        let last = stops.load(Ordering::Relaxed);
        // SAFETY: Windows gives so many frames, one float each, until it gets them back. What is called silent need not be
        // written, so that is not read.
        unsafe {
            while capture.GetNextPacketSize()? > 0 {
                let (mut at, mut count, mut flags) = (std::ptr::null_mut(), 0, 0);
                let mut then = 0;
                capture.GetBuffer(&mut at, &mut count, &mut flags, None, Some(&mut then))?;
                let says = |flag: _AUDCLNT_BUFFERFLAGS| flags & flag.0 as u32 != 0;
                // When its first frame was heard, in ten millionths of a second. Some was lost if that is later than it
                // would be, and what comes after that keeps its place.
                if says(AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR) {
                    next = None;
                } else {
                    if says(AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY) {
                        let lost = next.map_or(0, |next| then.saturating_sub(next));
                        lock(heard).misses(lost);
                    }
                    next = Some(then + u64::from(count) * 10_000_000 / u64::from(RATE));
                }
                if says(AUDCLNT_BUFFERFLAGS_SILENT) {
                    lock(heard).hears(&vec![0.; count as usize]);
                } else {
                    let part = std::slice::from_raw_parts(at.cast::<f32>(), count as usize);
                    lock(heard).hears(part);
                }
                capture.ReleaseBuffer(count)?;
            }
            if last {
                return Ok(());
            }
            WaitForSingleObject(ready.0, 100);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sound::tests::tone;

    /// A WAV of another kind than this program writes.
    fn file(rate: u32, channels: u16, samples: &[f32]) -> Vec<u8> {
        let size = samples.len() as u32 * 4;
        let mut out = Vec::new();
        out.extend(b"RIFF");
        out.extend((size + 36).to_le_bytes());
        out.extend(b"WAVEfmt \x10\0\0\0\x03\0");
        out.extend(channels.to_le_bytes());
        out.extend(rate.to_le_bytes());
        out.extend((rate * u32::from(channels) * 4).to_le_bytes());
        out.extend((channels * 4).to_le_bytes());
        out.extend(32u16.to_le_bytes());
        out.extend(b"data");
        out.extend(size.to_le_bytes());
        out.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
        out
    }

    #[test]
    fn windows_reads_a_file() {
        // SAFETY: only whether it is there is asked.
        let there = unsafe { LoadLibraryExW(w!("mfplat.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) };
        if there.is_err() {
            return;
        }
        let both = tone(1000., 48000, 0.5).into_iter().flat_map(|s| [s, 0.]);
        let wave = decode(&file(48000, 2, &both.collect::<Vec<_>>())).unwrap();
        assert!((wave.seconds() - 0.5).abs() < 0.01, "{}", wave.seconds());
        for (n, want) in tone(1000., RATE, 0.4).into_iter().enumerate().skip(300) {
            let [left, right] = wave.at(n);
            assert!(
                (left - want).abs() < 0.01 && right == 0.,
                "{n}: {left} {want}"
            );
        }
        for bad in [&b""[..], b"no sound", &crate::file::tests::png(9, 9)] {
            assert!(decode(bad).err().unwrap().contains("打不开"));
        }
    }

    #[test]
    fn every_channel_is_heard() {
        assert_eq!(shares(1, 0), [[1., 0.]]);
        assert_eq!(shares(2, 3), [[1., 0.], [0., 1.]]);
        for channels in 3..12 {
            let all = shares(channels, 0);
            assert_eq!(all.len(), channels);
            assert!(all.iter().all(|s| s[0] + s[1] > 0.5), "{channels}");
        }
        // Six of them: the last two are behind, to the left and to the right.
        assert_eq!(shares(6, 0x3f)[4..], [[0.7, 0.], [0., 0.7]]);
        assert_eq!(shares(4, 0x107)[3], [0.5; 2]);
    }

    #[test]
    fn what_was_lost_is_quiet_and_as_long() {
        let mut heard = Heard::default();
        heard.hears(&[0.5; 10]);
        heard.misses(100_000);
        assert_eq!(heard.samples.len(), 10 + 441);
        heard.misses(u64::MAX / 100_000);
        assert_eq!(heard.samples.len(), LONGEST_LINE * RATE as usize);
    }

    #[test]
    fn what_comes_after_a_gap_keeps_its_place() {
        assert_eq!(missing(20_000_000, 1000, 500), 1500);
        assert_eq!(missing(5_000_000, 1000, 500), 0);
        assert_eq!(missing(-5, 1000, 500), 0);
    }

    #[test]
    fn it_becomes_louder_without_a_click() {
        let mut loud = 1.;
        let mut all = vec![[0.5, -0.5]; SOFT * 2];
        turned(&mut all, &mut loud, 0.5);
        let mut last = 0.5;
        for [left, right] in all {
            assert!(left <= last && last - left < 0.01 && right == -left);
            last = left;
        }
        assert!((last - 0.25).abs() < 1e-4 && (loud - 0.5).abs() < 1e-4);
        // Off is off.
        let mut all = vec![[1.; 2]; SOFT * 2];
        turned(&mut all, &mut loud, 0.);
        assert_eq!((all[SOFT * 2 - 1], loud), ([0.; 2], 0.));
    }

    /// Asks this computer, and plays nothing that can be heard. By hand: `-- --ignored --nocapture`.
    #[test]
    #[ignore = "asks for the outputs and microphones of this computer"]
    fn what_this_computer_has() {
        let _com = Com::start();
        for (flow, channels) in [(eRender, 2), (eCapture, 1)] {
            let kind = kind(flow).unwrap();
            println!("{kind:#?}");
            let all = enumerator().unwrap();
            for one in &kind.all {
                let (found, other) = device(&all, flow, Some(&one.id)).unwrap();
                assert!(!other && id(&found).unwrap() == one.id);
                let opened = open(&found, channels, &event().unwrap());
                println!("{}: {:?}", one.name, opened.map(|_| ()));
            }
            if kind.usual.is_some() {
                let (usual, other) = device(&all, flow, None).unwrap();
                let (instead, gone) = device(&all, flow, Some("gone")).unwrap();
                assert!(!other && gone);
                assert_eq!(id(&usual).unwrap(), id(&instead).unwrap());
            }
        }
        // The film goes from one output to the next one, at the same place.
        let outputs = kind(eRender).unwrap().all;
        let quiet = |device: Option<String>| Out { loud: 0., device };
        let mut mix = Mix::default();
        mix.whole = 10.;
        let shared = Arc::new(Shared {
            mix: Mutex::new(Arc::new(mix)),
            out: Mutex::new(quiet(None)),
            clock: Mutex::default(),
            stops: AtomicBool::new(false),
        });
        let plays = {
            let shared = shared.clone();
            thread::spawn(move || {
                let _com = Com::start();
                play(&shared, 2.);
            })
        };
        let began = Instant::now();
        for device in outputs.into_iter().take(3) {
            thread::sleep(Duration::from_millis(1000));
            let (second, then) = lock(&shared.clock).expect("it is heard");
            let at = second + then.elapsed().as_secs_f32();
            let late = 2. + began.elapsed().as_secs_f32() - at;
            println!("{at:.3}, late by {late:.3}");
            *lock(&shared.out) = quiet(Some(device.id));
        }
        shared.stops.store(true, Ordering::Relaxed);
        plays.join().unwrap();
    }

    #[test]
    fn no_more_is_written_down_than_there_is_room() {
        let ear = Ear::new(None);
        assert_eq!(ear.is(), Ears::Opens);
        ear.hears(&vec![0.5; RATE as usize * LONGEST_LINE - 5]);
        ear.hears(&[0.1; 100]);
        assert_eq!(ear.is(), Ears::Hears);
        assert_eq!(ear.so_far(), (LONGEST_LINE as f32, 0.4));
        assert_eq!(ear.take().len(), RATE as usize * LONGEST_LINE);
    }
}
