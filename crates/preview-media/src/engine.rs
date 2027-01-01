//! Windows' own player: <https://learn.microsoft.com/en-us/windows/win32/medfound/media-foundation-programming-guide>. It is
//! given the bytes of the file and nothing else, neither its path nor an address, and it only has what Microsoft signed to
//! decode them with: others that are on this computer are not loaded into this process.

use std::ffi::c_void;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use safe_read::source::Fault;
use safe_read::worker::Input;
use windows::core::{implement, s, w, IUnknown, Interface, Ref, Result, BOOL, BSTR, GUID, HRESULT};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::{
    PropVariantToBuffer, PropVariantToGUID, PropVariantToUInt32, PropVariantToUInt64,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
};
use windows::Win32::System::Threading::{
    ProcessSignaturePolicy, SetEvent, SetProcessMitigationPolicy,
};

type Started = unsafe extern "system" fn(u32, u32) -> HRESULT;
type Attributes = unsafe extern "system" fn(*mut Option<IMFAttributes>, u32) -> HRESULT;
type Manager = unsafe extern "system" fn(*mut u32, *mut Option<IMFDXGIDeviceManager>) -> HRESULT;
type Control = unsafe extern "system" fn(*mut Option<IMFPluginControl>) -> HRESULT;
type Answer = unsafe extern "system" fn(
    *mut c_void,
    *mut c_void,
    *mut c_void,
    *mut Option<IMFAsyncResult>,
) -> HRESULT;
type Invoke = unsafe extern "system" fn(*mut c_void) -> HRESULT;

/// Of `mfplat.dll`. Some editions of Windows come without it, and a program that named it would not even start there, so it
/// is looked for when it is wanted.
#[derive(Clone, Copy)]
struct Library {
    attributes: Attributes,
    manager: Manager,
    answer: Answer,
    invoke: Invoke,
}

/// What there is to play with.
pub struct Player {
    library: Library,
    factory: IMFMediaEngineClassFactory,
}

/// What happened.
#[derive(Clone, Copy, Debug)]
pub enum Event<T> {
    Player(MF_MEDIA_ENGINE_EVENT, u32),
    /// The file cannot be read any more.
    Broke,
    /// From somebody else.
    Told(T),
}

impl Player {
    /// Once in a process, which loads nothing after it that is not Microsoft's. None if Windows has no player.
    pub fn start() -> Option<Player> {
        // SAFETY: the library is Windows' own, from its own folder, and stays loaded; the functions are of the types they are
        // written down as in its headers. What is written to outlives the calls.
        unsafe {
            // `MicrosoftSignedOnly`, in the first bit.
            let signed = 1_u32;
            let policy = std::ptr::from_ref(&signed).cast();
            SetProcessMitigationPolicy(ProcessSignaturePolicy, policy, size_of::<u32>()).ok()?;
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let library =
                LoadLibraryExW(w!("mfplat.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
            let of = |name| GetProcAddress(library, name);
            type Any = unsafe extern "system" fn() -> isize;
            let start = std::mem::transmute::<Any, Started>(of(s!("MFStartup"))?);
            let control = std::mem::transmute::<Any, Control>(of(s!("MFGetPluginControl"))?);
            let library = Library {
                attributes: std::mem::transmute::<Any, Attributes>(of(s!("MFCreateAttributes"))?),
                manager: std::mem::transmute::<Any, Manager>(of(s!("MFCreateDXGIDeviceManager"))?),
                answer: std::mem::transmute::<Any, Answer>(of(s!("MFCreateAsyncResult"))?),
                invoke: std::mem::transmute::<Any, Invoke>(of(s!("MFInvokeCallback"))?),
            };
            // Without its part for networks.
            start(MF_VERSION, MFSTARTUP_LITE).ok().ok()?;
            let mut plugins = None;
            control(&mut plugins).ok().ok()?;
            let plugins: IMFPluginControl2 = plugins?.cast().ok()?;
            plugins
                .SetPolicy(MF_PLUGIN_CONTROL_POLICY_USE_APPROVED_PLUGINS)
                .ok()?;
            let class = &CLSID_MFMediaEngineClassFactory;
            let factory = CoCreateInstance(class, None, CLSCTX_INPROC_SERVER).ok()?;
            Some(Player { library, factory })
        }
    }
}

impl Library {
    fn attributes(&self, count: u32) -> Result<IMFAttributes> {
        let mut made = None;
        // SAFETY: `made` outlives the call.
        unsafe { (self.attributes)(&mut made, count).ok()? };
        made.ok_or_else(|| E_POINTER.into())
    }

    /// What a film is decoded and drawn with.
    fn graphics(&self) -> Result<IMFDXGIDeviceManager> {
        let both = D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT;
        let made = [
            (D3D_DRIVER_TYPE_HARDWARE, both),
            (D3D_DRIVER_TYPE_WARP, D3D11_CREATE_DEVICE_BGRA_SUPPORT),
        ];
        let device = made.into_iter().find_map(|(kind, flags)| {
            let mut device = None;
            let (none, version) = (HMODULE::default(), D3D11_SDK_VERSION);
            // SAFETY: `device` outlives the call.
            let made = unsafe {
                D3D11CreateDevice(
                    None,
                    kind,
                    none,
                    flags,
                    None,
                    version,
                    Some(&mut device),
                    None,
                    None,
                )
            };
            made.ok().and(device)
        });
        let device: ID3D11Device = device.ok_or(E_FAIL)?;
        let (mut token, mut manager) = (0, None);
        // SAFETY: what is written to outlives the calls.
        unsafe {
            // Threads of the player's use it.
            let _ = device
                .cast::<ID3D11Multithread>()?
                .SetMultithreadProtected(true);
            (self.manager)(&mut token, &mut manager).ok()?;
            let manager = manager.ok_or(E_POINTER)?;
            manager.ResetDevice(&device, token)?;
            Ok(manager)
        }
    }
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The file, for whichever thread asks for some of it, until it is taken back.
pub struct Shared {
    input: Mutex<Option<Lender>>,
    size: u64,
    fault: Mutex<Option<Fault>>,
    /// When some of it was read last.
    last: Mutex<Instant>,
    /// Since when somebody waits for some of it.
    waits: Mutex<Option<Instant>>,
    /// What is done before some of it is read: the tests have it wait.
    before: fn(),
}

struct Lender(*mut Input<'static>);

// SAFETY: it is used only with the lock held, and what it points to is of no thread's own.
unsafe impl Send for Lender {}

/// What was lent is taken back when this goes.
pub struct Lent<'a>(Arc<Shared>, std::marker::PhantomData<&'a ()>);

impl<'a> Lent<'a> {
    pub fn new<'b: 'a>(input: &'a mut Input<'b>, before: fn()) -> Lent<'a> {
        let size = input.size();
        let input = Lender(std::ptr::from_mut(input).cast());
        let shared = Shared {
            input: Mutex::new(Some(input)),
            size,
            fault: Mutex::default(),
            last: Mutex::new(Instant::now()),
            waits: Mutex::default(),
            before,
        };
        Lent(Arc::new(shared), std::marker::PhantomData)
    }

    pub fn with<T>(&self, with: impl FnOnce(&mut Input) -> T) -> T {
        let mut input = lock(&self.0.input);
        let lender = input.as_mut().expect("it is there as long as this");
        // SAFETY: it is there as long as this is, and nobody else has it while the lock is held.
        with(unsafe { &mut *lender.0 })
    }

    pub fn fault(&self) -> Option<Fault> {
        *lock(&self.0.fault)
    }

    /// Since when nobody asked for any more of it.
    pub fn rests(&self) -> Duration {
        lock(&self.0.last).elapsed()
    }

    /// How long somebody has been waiting for some of it.
    pub fn waits(&self) -> Duration {
        lock(&self.0.waits).map_or(Duration::ZERO, |since| since.elapsed())
    }
}

impl Drop for Lent<'_> {
    fn drop(&mut self) {
        *lock(&self.0.input) = None;
    }
}

impl Shared {
    fn read(&self, at: u64, into: &mut [u8]) -> Result<usize> {
        let mut input = lock(&self.input);
        let lender = input.as_mut().ok_or(E_ABORT)?;
        // SAFETY: it points to one that is there until it is taken back, for which the lock is needed.
        let input = unsafe { &mut *lender.0 };
        *lock(&self.waits) = Some(Instant::now());
        (self.before)();
        let got = input.read_at(at, into);
        *lock(&self.waits) = None;
        *lock(&self.last) = Instant::now();
        got.map_err(|fault| {
            *lock(&self.fault) = Some(fault);
            E_FAIL.into()
        })
    }
}

/// Where it is read. What was asked for is told apart by its number, the first of which is 1.
#[derive(Default)]
struct Place {
    at: u64,
    /// Where what is asked for next begins: after all that was asked for and is not there yet.
    next: u64,
    asked: u64,
    /// Up to this one they say nothing of where it is any more: it was moved since, or a later one was there first.
    moved: u64,
    /// Up to this one nobody wants them any more.
    dropped: u64,
    is_closed: bool,
}

impl Place {
    fn open(&self) -> Result<()> {
        let is_open = !self.is_closed;
        is_open.then_some(()).ok_or(MF_E_SHUTDOWN.into())
    }

    /// Its number, and where it begins.
    fn ask(&mut self, length: usize, size: u64) -> Result<(u64, u64)> {
        self.open()?;
        let from = self.next;
        self.next = from.saturating_add(length as u64).min(size.max(from));
        self.asked += 1;
        Ok((self.asked, from))
    }

    /// An error if nobody wants it any more.
    fn wants(&self, number: u64) -> Result<()> {
        self.open()?;
        let is_wanted = number > self.dropped;
        is_wanted.then_some(()).ok_or(E_ABORT.into())
    }

    /// So much of that one was read, from there.
    fn read(&mut self, number: u64, from: u64, got: usize) -> Result<()> {
        self.wants(number)?;
        if number > self.moved {
            (self.at, self.moved) = (from + got as u64, number);
            // There may have been less of it than was asked for.
            if number == self.asked {
                self.next = self.at;
            }
        }
        Ok(())
    }

    fn go(&mut self, to: u64, drops: bool) -> Result<()> {
        self.open()?;
        (self.at, self.next, self.moved) = (to, to, self.asked);
        if drops {
            self.dropped = self.asked;
        }
        Ok(())
    }
}

/// The room for what was asked for, and whom to tell.
struct Ask {
    number: u64,
    from: u64,
    into: *mut u8,
    length: usize,
    answer: IMFAsyncResult,
}

// SAFETY: the room is whoever's asked until they are told, and what tells them may be used by any thread.
unsafe impl Send for Ask {}

#[implement(IMFByteStream)]
struct Stream {
    file: Arc<Shared>,
    place: Arc<Mutex<Place>>,
    library: Library,
    asks: Mutex<Sender<Ask>>,
}

impl Stream {
    /// It reads on a thread of its own, so that nobody who asks has to wait for the disk.
    fn over<T: Send + 'static>(
        file: &Arc<Shared>,
        library: Library,
        tell: Sender<Event<T>>,
    ) -> Result<IMFByteStream> {
        let (asks, asked) = channel::<Ask>();
        let place = Arc::new(Mutex::new(Place::default()));
        let (read, places) = (file.clone(), place.clone());
        std::thread::spawn(move || {
            let get = |ask: &Ask| -> Result<usize> {
                lock(&places).wants(ask.number)?;
                // SAFETY: there is room for so many until the answer is given. Nothing may have been written there yet, so that
                // is done first.
                let into = unsafe {
                    ask.into.write_bytes(0, ask.length);
                    std::slice::from_raw_parts_mut(ask.into, ask.length)
                };
                // Nobody who wants to be elsewhere waits for this.
                let got = read.read(ask.from, into).inspect_err(|_| {
                    let _ = tell.send(Event::Broke);
                })?;
                lock(&places).read(ask.number, ask.from, got)?;
                Ok(got)
            };
            for ask in asked {
                let got = get(&ask);
                // SAFETY: only calls to Windows, with what it made. The object is the one it was made with.
                unsafe {
                    let how = got.map_or_else(|error| error.code(), |got| note(&ask.answer, got));
                    let _ = ask.answer.SetStatus(how);
                    let _ = (library.invoke)(ask.answer.as_raw());
                }
            }
        });
        Ok(Stream {
            file: file.clone(),
            place,
            library,
            asks: Mutex::new(asks),
        }
        .into())
    }
}

/// Where in the object of an answer it says how much was read.
const GOT: GUID = GUID::from_u128(0x3d1f_5b0e_8f2a_4c5e_9a61_77d5_20c4_be11);

/// # Safety
/// The object of `answer` is one of ours.
unsafe fn note(answer: &IMFAsyncResult, got: usize) -> HRESULT {
    // SAFETY: as it says.
    let noted = unsafe {
        let object = answer.GetObject().and_then(|o| o.cast::<IMFAttributes>());
        object.and_then(|to| to.SetUINT32(&GOT, got as u32))
    };
    noted.map_or_else(|error| error.code(), |()| S_OK)
}

#[allow(non_snake_case)]
impl IMFByteStream_Impl for Stream_Impl {
    fn GetCapabilities(&self) -> Result<u32> {
        Ok(MFBYTESTREAM_IS_READABLE | MFBYTESTREAM_IS_SEEKABLE)
    }

    fn GetLength(&self) -> Result<u64> {
        Ok(self.file.size)
    }

    fn SetLength(&self, _: u64) -> Result<()> {
        Err(E_ACCESSDENIED.into())
    }

    fn GetCurrentPosition(&self) -> Result<u64> {
        Ok(lock(&self.place).at)
    }

    fn SetCurrentPosition(&self, at: u64) -> Result<()> {
        lock(&self.place).go(at, false)
    }

    fn IsEndOfStream(&self) -> Result<BOOL> {
        Ok((lock(&self.place).at >= self.file.size).into())
    }

    fn Read(&self, into: *mut u8, length: u32, read: *mut u32) -> Result<()> {
        if into.is_null() {
            return Err(E_POINTER.into());
        }
        // SAFETY: whoever calls has room for so many there, as above.
        let into = unsafe {
            into.write_bytes(0, length as usize);
            std::slice::from_raw_parts_mut(into, length as usize)
        };
        let (number, from) = lock(&self.place).ask(into.len(), self.file.size)?;
        let got = self.file.read(from, into)?;
        lock(&self.place).read(number, from, got)?;
        if !read.is_null() {
            // SAFETY: it is there to be written to.
            unsafe { *read = got as u32 };
        }
        Ok(())
    }

    fn BeginRead(
        &self,
        into: *mut u8,
        length: u32,
        callback: Ref<IMFAsyncCallback>,
        state: Ref<IUnknown>,
    ) -> Result<()> {
        if into.is_null() {
            return Err(E_POINTER.into());
        }
        let raw = |of: Option<*mut c_void>| of.unwrap_or(std::ptr::null_mut());
        let object = self.library.attributes(1)?;
        let mut answer = None;
        // SAFETY: what is given is only borrowed, and `answer` outlives the call.
        unsafe {
            let callback = raw(callback.as_ref().map(Interface::as_raw));
            let state = raw(state.as_ref().map(Interface::as_raw));
            (self.library.answer)(object.as_raw(), callback, state, &mut answer).ok()?;
        }
        let answer = answer.ok_or(E_POINTER)?;
        let length = length as usize;
        // One after another gets there in the order of its number.
        let asks = lock(&self.asks);
        let (number, from) = lock(&self.place).ask(length, self.file.size)?;
        let ask = Ask {
            number,
            from,
            into,
            length,
            answer,
        };
        asks.send(ask).map_err(|_| E_ABORT.into())
    }

    fn EndRead(&self, answer: Ref<IMFAsyncResult>) -> Result<u32> {
        // SAFETY: only calls to Windows; an object that is not one of ours is an error.
        unsafe {
            let answer = answer.ok()?;
            answer.GetStatus()?;
            answer.GetObject()?.cast::<IMFAttributes>()?.GetUINT32(&GOT)
        }
    }

    fn Write(&self, _: *const u8, _: u32) -> Result<u32> {
        Err(E_ACCESSDENIED.into())
    }

    fn BeginWrite(
        &self,
        _: *const u8,
        _: u32,
        _: Ref<IMFAsyncCallback>,
        _: Ref<IUnknown>,
    ) -> Result<()> {
        Err(E_ACCESSDENIED.into())
    }

    fn EndWrite(&self, _: Ref<IMFAsyncResult>) -> Result<u32> {
        Err(E_ACCESSDENIED.into())
    }

    fn Seek(&self, from: MFBYTESTREAM_SEEK_ORIGIN, by: i64, how: u32) -> Result<u64> {
        let mut place = lock(&self.place);
        let from = if from == msoBegin { 0 } else { place.at };
        let to = from.checked_add_signed(by).ok_or(E_INVALIDARG)?;
        place.go(to, how & MFBYTESTREAM_SEEK_FLAG_CANCEL_PENDING_IO != 0)?;
        Ok(to)
    }

    fn Flush(&self) -> Result<()> {
        Ok(())
    }

    /// What was asked for and is not there yet is answered with an error, on the thread that reads.
    fn Close(&self) -> Result<()> {
        lock(&self.place).is_closed = true;
        Ok(())
    }
}

#[implement(IMFMediaEngineNotify)]
struct Ear<T: Send + 'static>(Mutex<Sender<Event<T>>>);

#[allow(non_snake_case)]
impl<T: Send + 'static> IMFMediaEngineNotify_Impl for Ear_Impl<T> {
    fn EventNotify(&self, event: u32, first: usize, second: u32) -> Result<()> {
        let event = MF_MEDIA_ENGINE_EVENT(event as i32);
        if event == MF_MEDIA_ENGINE_EVENT_NOTIFYSTABLESTATE {
            // SAFETY: with this event comes one of Windows' that somebody waits for.
            let _ = unsafe { SetEvent(HANDLE(std::ptr::with_exposed_provenance_mut(first))) };
            return Ok(());
        }
        let said = match event {
            MF_MEDIA_ENGINE_EVENT_ERROR | MF_MEDIA_ENGINE_EVENT_STREAMRENDERINGERROR => second,
            _ => first as u32,
        };
        let _ = lock(&self.0).send(Event::Player(event, said));
        Ok(())
    }
}

/// One of the streams of a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Picture,
    Sound,
    Other,
}

/// Plays one file, and is silent once it is dropped.
pub struct Engine(IMFMediaEngineEx);

impl Drop for Engine {
    fn drop(&mut self) {
        // SAFETY: a call to Windows. What it has of the file is let go.
        let _ = unsafe { self.0.Shutdown() };
    }
}

/// Of a picture that is stored in whole blocks, the part that is one, both as they are stored.
#[derive(Clone, Copy, Debug)]
struct Area {
    frame: (u32, u32),
    seen: (u32, u32),
    is_on_its_side: bool,
}

impl Area {
    /// Of all of it, the right way up, the size and the shape that part has.
    fn of(self, size: (u32, u32), shape: (u32, u32)) -> ((u32, u32), (u32, u32)) {
        let across = (self.seen.0, self.frame.0);
        let down = (self.seen.1, self.frame.1);
        // The blocks are of 64 dots at most: whatever says more than that is about something else.
        if [across, down]
            .iter()
            .any(|(seen, all)| *seen == 0 || seen > all || all - seen >= 64)
        {
            return (size, shape);
        }
        let (across, down) = if self.is_on_its_side {
            (down, across)
        } else {
            (across, down)
        };
        let part = |all: u32, (seen, of): (u32, u32)| {
            let (all, seen, of) = (u64::from(all), u64::from(seen), u64::from(of));
            ((all * seen + of / 2) / of) as u32
        };
        let is = (part(size.0, across), part(size.1, down));
        let wide = u64::from(shape.0) * u64::from(across.0) * u64::from(down.1);
        let high = u64::from(shape.1) * u64::from(down.0) * u64::from(across.1);
        (is, shorten(wide, high))
    }
}

/// The same shape in numbers as small as there are.
fn shorten(wide: u64, high: u64) -> (u32, u32) {
    let (mut most, mut rest) = (wide, high);
    while rest > 0 {
        (most, rest) = (rest, most % rest);
    }
    let by = most.max(1);
    let both = (u32::try_from(wide / by), u32::try_from(high / by));
    // None is known then, and the dots are as wide as high.
    both.0.ok().zip(both.1.ok()).unwrap_or_default()
}

impl Engine {
    /// Begins to open the file, paused and without a sound. `name` is what Windows is to take it for.
    pub fn open<T: Send + 'static>(
        player: &Player,
        file: &Lent,
        name: &str,
        only_sound: bool,
        tell: Sender<Event<T>>,
    ) -> Result<Engine> {
        let library = player.library;
        let how = library.attributes(5)?;
        let ear: IMFMediaEngineNotify = Ear(Mutex::new(tell.clone())).into();
        // SAFETY: only calls to Windows, with what is made here.
        unsafe {
            how.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &ear)?;
            let format = DXGI_FORMAT_B8G8R8A8_UNORM.0 as u32;
            how.SetUINT32(&MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, format)?;
            // One without the other is better than nothing.
            how.SetUINT32(&MF_MEDIA_ENGINE_CONTINUE_ON_CODEC_ERROR, 1)?;
            // Fewer pictures are there at a time, for which there is not the memory.
            let mut flags = MF_MEDIA_ENGINE_REAL_TIME_MODE.0;
            if only_sound {
                flags |= MF_MEDIA_ENGINE_AUDIOONLY.0;
            } else {
                how.SetUnknown(&MF_MEDIA_ENGINE_DXGI_MANAGER, &library.graphics()?)?;
            }
            let engine = player.factory.CreateInstance(flags as u32, &how)?;
            let engine = Engine(engine.cast()?);
            if !only_sound {
                engine.0.EnableWindowlessSwapchainMode(true)?;
            }
            engine.0.SetAutoPlay(false)?;
            engine.0.SetMuted(true)?;
            engine.load(player, file, name, tell)?;
            Ok(engine)
        }
    }

    /// Begins with the file, or begins it anew: it is paused at its beginning then, and seen on the same surface.
    pub fn load<T: Send + 'static>(
        &self,
        player: &Player,
        file: &Lent,
        name: &str,
        tell: Sender<Event<T>>,
    ) -> Result<()> {
        let stream = Stream::over(&file.0, player.library, tell)?;
        // SAFETY: only calls to Windows, with what is made here.
        unsafe { self.0.SetSourceFromByteStream(&stream, &BSTR::from(name)) }
    }

    pub fn has_picture(&self) -> bool {
        // SAFETY: a call to Windows, as all in the rest of this.
        unsafe { self.0.HasVideo() }.as_bool()
    }

    pub fn has_sound(&self) -> bool {
        // SAFETY: as above.
        unsafe { self.0.HasAudio() }.as_bool()
    }

    /// The right way up: as it is stored, and as wide as it is to be seen for each dot of its height. Without what only fills
    /// up the last blocks: Windows counts that, and does not show it.
    pub fn size(&self) -> Option<((u32, u32), (u32, u32))> {
        let (mut size, mut shape) = ((0, 0), (0, 0));
        // SAFETY: what is written to outlives the calls.
        unsafe {
            self.0
                .GetNativeVideoSize(Some(&mut size.0), Some(&mut size.1))
                .ok()?;
            let _ = self
                .0
                .GetVideoAspectRatio(Some(&mut shape.0), Some(&mut shape.1));
        }
        let area = self.area();
        let (size, shape) = area.map_or((size, shape), |area| area.of(size, shape));
        (size.0 > 0 && size.1 > 0).then_some((size, shape))
    }

    /// Which part of the picture that is played is to be seen, if the file says so.
    fn area(&self) -> Option<Area> {
        let all = self.streams();
        let pictures = || {
            all.iter()
                .zip(0..)
                .filter(|((k, _), _)| *k == Kind::Picture)
        };
        let is_on = pictures().find(|((_, is_on), _)| *is_on);
        let ((..), n) = is_on.or_else(|| pictures().next())?;
        let mut area = MFVideoArea::default();
        // SAFETY: as above. No more is written than there is room for, and any bytes are an area.
        unsafe {
            let frame = self.0.GetStreamAttribute(n, &MF_MT_FRAME_SIZE).ok()?;
            let frame = PropVariantToUInt64(&frame).ok()?;
            let seen = self
                .0
                .GetStreamAttribute(n, &MF_MT_MINIMUM_DISPLAY_APERTURE)
                .ok()?;
            let room = size_of_val(&area) as u32;
            PropVariantToBuffer(&seen, (&raw mut area).cast(), room).ok()?;
            let turned = self.0.GetStreamAttribute(n, &MF_MT_VIDEO_ROTATION);
            let turned = turned.and_then(|turned| PropVariantToUInt32(&turned));
            Some(Area {
                frame: ((frame >> 32) as u32, frame as u32),
                seen: (area.Area.cx.try_into().ok()?, area.Area.cy.try_into().ok()?),
                is_on_its_side: turned.is_ok_and(|turned| turned % 180 == 90),
            })
        }
    }

    /// Without this some decoders never have a picture ready.
    pub fn show(&self, (width, height): (u32, u32)) -> Result<()> {
        let to = RECT {
            left: 0,
            top: 0,
            right: width as i32,
            bottom: height as i32,
        };
        // SAFETY: the structure outlives the call.
        unsafe { self.0.UpdateVideoStream(None, Some(&to), None) }
    }

    /// The number of the surface it is seen on, in this process.
    pub fn picture(&self) -> Option<u64> {
        // SAFETY: as above.
        let picture = unsafe { self.0.GetVideoSwapchainHandle() }.ok()?;
        (!picture.is_invalid()).then_some(picture.0.expose_provenance() as u64)
    }

    /// What there is in the file, and which of it is played.
    pub fn streams(&self) -> Vec<(Kind, bool)> {
        // SAFETY: as above.
        unsafe {
            let count = self.0.GetNumberOfStreams().unwrap_or(0).min(1_000);
            let of = |n| {
                let kind = self.0.GetStreamAttribute(n, &MF_MT_MAJOR_TYPE);
                let kind = match kind.and_then(|kind| PropVariantToGUID(&kind)) {
                    Ok(kind) if kind == MFMediaType_Video => Kind::Picture,
                    Ok(kind) if kind == MFMediaType_Audio => Kind::Sound,
                    _ => Kind::Other,
                };
                let is_on = self.0.GetStreamSelection(n);
                (kind, is_on.is_ok_and(BOOL::as_bool))
            };
            (0..count).map(of).collect()
        }
    }

    pub fn select(&self, streams: &[(u32, bool)]) -> Result<()> {
        // SAFETY: as above.
        unsafe {
            for (stream, is_on) in streams {
                self.0.SetStreamSelection(*stream, *is_on)?;
            }
            self.0.ApplyStreamSelections()
        }
    }

    /// In seconds, if it is known.
    pub fn length(&self) -> Option<f64> {
        // SAFETY: as above.
        let length = unsafe { self.0.GetDuration() };
        (length.is_finite() && length > 0.0).then_some(length)
    }

    pub fn seeks(&self) -> bool {
        // SAFETY: as above.
        let how = unsafe { self.0.GetResourceCharacteristics() }.unwrap_or(0);
        how & MFMEDIASOURCE_CAN_SEEK.0 as u32 != 0
    }

    pub fn at(&self) -> f64 {
        // SAFETY: as above.
        unsafe { self.0.GetCurrentTime() }.max(0.0)
    }

    pub fn is_paused(&self) -> bool {
        // SAFETY: as above.
        unsafe { self.0.IsPaused() }.as_bool()
    }

    pub fn has_ended(&self) -> bool {
        // SAFETY: as above.
        unsafe { self.0.IsEnded() }.as_bool()
    }

    /// Whether there is enough of the file to go on.
    pub fn is_ready(&self) -> bool {
        // SAFETY: as above.
        let ready = unsafe { self.0.GetReadyState() };
        i32::from(ready) >= MF_MEDIA_ENGINE_READY_HAVE_FUTURE_DATA.0
    }

    pub fn play(&self) -> Result<()> {
        // SAFETY: as above.
        unsafe { self.0.Play() }
    }

    pub fn pause(&self) -> Result<()> {
        // SAFETY: as above.
        unsafe { self.0.Pause() }
    }

    pub fn seek(&self, to: f64) -> Result<()> {
        // SAFETY: as above.
        unsafe {
            self.0
                .SetCurrentTimeEx(to, MF_MEDIA_ENGINE_SEEK_MODE_NORMAL)
        }
    }

    /// From 0 to 1.
    pub fn volume(&self, to: f64) -> Result<()> {
        // SAFETY: as above.
        unsafe { self.0.SetVolume(to) }
    }

    pub fn mute(&self, is_on: bool) -> Result<()> {
        // SAFETY: as above.
        unsafe { self.0.SetMuted(is_on) }
    }

    /// 1 is as fast as it was made. Its pitch stays.
    pub fn speed(&self, to: f64) -> Result<()> {
        // SAFETY: as above.
        unsafe {
            self.0.SetDefaultPlaybackRate(to)?;
            self.0.SetPlaybackRate(to)
        }
    }

    pub fn repeat(&self, is_on: bool) -> Result<()> {
        // SAFETY: as above.
        unsafe { self.0.SetLoop(is_on) }
    }
}

/// Which one is meant by [`event::MISSING`].
pub fn missing(code: u32) -> Kind {
    match MF_MEDIA_ENGINE_STREAMTYPE_FAILED(code as i32) {
        MF_MEDIA_ENGINE_STREAMTYPE_FAILED_AUDIO => Kind::Sound,
        MF_MEDIA_ENGINE_STREAMTYPE_FAILED_VIDEO => Kind::Picture,
        _ => Kind::Other,
    }
}

/// So that nobody else needs to know the numbers.
pub mod event {
    pub use windows::Win32::Media::MediaFoundation::{
        MF_MEDIA_ENGINE_EVENT_CANPLAY as READY, MF_MEDIA_ENGINE_EVENT_ERROR as FAILED,
        MF_MEDIA_ENGINE_EVENT_FIRSTFRAMEREADY as SEEN,
        MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA as KNOWN, MF_MEDIA_ENGINE_EVENT_SEEKED as THERE,
        MF_MEDIA_ENGINE_EVENT_STREAMRENDERINGERROR as MISSING,
    };
}

pub type Events<T> = Receiver<Event<T>>;

#[cfg(test)]
mod tests {
    use super::*;

    fn code(of: Result<()>) -> HRESULT {
        of.map_or_else(|error| error.code(), |()| S_OK)
    }

    #[test]
    fn what_was_asked_for_is_read_from_where_it_was_then() {
        let mut place = Place::default();
        assert_eq!(place.ask(10, 25).unwrap(), (1, 0));
        assert_eq!(place.ask(10, 25).unwrap(), (2, 10));
        assert_eq!((place.at, code(place.read(1, 0, 10))), (0, S_OK));
        assert_eq!(place.at, 10);
        // The second one is still wanted, but it is somewhere else by now.
        place.go(20, false).unwrap();
        assert_eq!((code(place.read(2, 10, 10)), place.at), (S_OK, 20));
        assert_eq!(place.ask(10, 25).unwrap(), (3, 20));
        assert_eq!((code(place.read(3, 20, 5)), place.at), (S_OK, 25));
        place.go(0, false).unwrap();
        let (number, from) = place.ask(10, 25).unwrap();
        place.read(number, from, 4).unwrap();
        assert_eq!(place.ask(10, 25).unwrap().1, 4);
        // The second one is there before the first.
        place.go(0, false).unwrap();
        let (first, second) = (place.ask(10, 25).unwrap(), place.ask(10, 25).unwrap());
        for (number, from) in [second, first] {
            place.read(number, from, 10).unwrap();
            assert_eq!((place.at, place.next), (20, 20));
        }
        // Beyond the end it stays where it is.
        place.go(40, false).unwrap();
        assert_eq!(place.ask(10, 25).unwrap(), (8, 40));
        assert_eq!(place.ask(10, 25).unwrap(), (9, 40));
    }

    #[test]
    fn what_nobody_wants_any_more_is_not_read() {
        let mut place = Place::default();
        for _ in 0..2 {
            place.ask(10, 100).unwrap();
        }
        assert_eq!(code(place.wants(1)), S_OK);
        place.go(50, true).unwrap();
        // One was just being read.
        assert_eq!(code(place.read(1, 0, 10)), E_ABORT);
        assert_eq!((code(place.wants(2)), place.at), (E_ABORT, 50));
        let (number, from) = place.ask(10, 100).unwrap();
        assert_eq!((code(place.wants(number)), from), (S_OK, 50));
        place.is_closed = true;
        assert_eq!(code(place.wants(number)), MF_E_SHUTDOWN);
        assert_eq!(code(place.go(0, false)), MF_E_SHUTDOWN);
        assert_eq!(code(place.ask(1, 100).map(|_| ())), MF_E_SHUTDOWN);
    }

    #[test]
    fn what_only_fills_up_the_last_blocks_is_not_counted() {
        let of = |frame, seen, is_on_its_side, size, shape| {
            let area = Area {
                frame,
                seen,
                is_on_its_side,
            };
            area.of(size, shape)
        };
        let (full, dots) = ((1920, 1080), (1920, 1088));
        assert_eq!(of(dots, full, false, dots, (30, 17)), (full, (16, 9)));
        let (up, all) = ((1080, 1920), (1088, 1920));
        assert_eq!(of(dots, full, true, all, (17, 30)), (up, (9, 16)));
        let (seen, all) = ((1440, 1080), (1440, 1088));
        assert_eq!(of(all, seen, false, all, (30, 17)), (seen, (16, 9)));
        // Nothing fills it up, or what is said cannot be.
        let as_it_is = (dots, (30, 17));
        for seen in [dots, (0, 1080), (1920, 0), (1921, 1080), (1920, 1024)] {
            assert_eq!(of(dots, seen, false, dots, (30, 17)), as_it_is, "{seen:?}");
        }
        assert_eq!(of((0, 0), (0, 0), false, dots, (30, 17)), as_it_is);
        // A shape nobody knows stays one.
        assert_eq!(of(dots, full, false, dots, (0, 0)), (full, (0, 0)));
    }
}
