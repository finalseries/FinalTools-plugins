//! Windows' mixer through Core Audio (`IMMDeviceEnumerator`, `IAudioEndpointVolume`, `IAudioSessionManager2`).
//!
//! Every object here is made, used and let go on the one thread that runs [`work`], which is in the multithreaded
//! apartment: Windows tells of new sessions nowhere else. Windows calls [`Ear`] on threads of its own, where nothing may
//! wait and nothing may be let go, so all it does there is leave a mark.

use std::collections::HashMap;
use std::ffi::c_void;
use std::path::Path;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;

use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{CloseHandle, PROPERTYKEY, S_OK};
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
};
use windows::Win32::Media::Audio::{
    eMultimedia, eRender, AudioSessionDisconnectReason, AudioSessionState, AudioSessionStateActive,
    AudioSessionStateExpired, EDataFlow, ERole, IAudioSessionControl, IAudioSessionControl2,
    IAudioSessionEvents, IAudioSessionEvents_Impl, IAudioSessionManager2,
    IAudioSessionNotification, IAudioSessionNotification_Impl, IMMDevice, IMMDeviceEnumerator,
    IMMNotificationClient, IMMNotificationClient_Impl, ISimpleAudioVolume, MMDeviceEnumerator,
    AUDIO_VOLUME_NOTIFICATION_DATA, DEVICE_STATE, DEVICE_STATE_ACTIVE,
};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_MULTITHREADED, STGM_READ,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_core::{implement, Interface, Ref, Result, BOOL, GUID, HSTRING, PCWSTR, PWSTR};

use crate::mixer::{self, Change, Device, Key, Marks, Mixer, Order, Output, Owner, Session};

/// The whole of the thread: until `orders` says `Stop`. `to` is the other end of `orders`, for what Windows tells.
pub fn work(
    orders: &Receiver<Order>,
    to: Sender<Order>,
    tell: impl FnMut(Option<Vec<Device>>, u64),
) {
    let _com = Com::enter();
    let marks = Arc::new(Marks::new(to));
    let mut audio = CoreAudio::new(marks.clone());
    mixer::work(&mut audio, &marks, orders, tell);
}

struct Com(bool);

impl Com {
    fn enter() -> Com {
        // SAFETY: on this thread, undone once by the drop when it succeeded.
        Com(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: the other half of `enter`. Every object of the thread is gone: this was made before them.
            unsafe { CoUninitialize() };
        }
    }
}

/// What Windows calls when something changed.
#[implement(
    IMMNotificationClient,
    IAudioEndpointVolumeCallback,
    IAudioSessionNotification,
    IAudioSessionEvents
)]
struct Ear {
    marks: Arc<Marks>,
}

impl Ear_Impl {
    fn list(&self) -> Result<()> {
        self.marks.list();
        Ok(())
    }

    fn read(&self) -> Result<()> {
        self.marks.read();
        Ok(())
    }
}

impl IMMNotificationClient_Impl for Ear_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
        self.list()
    }

    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
        self.list()
    }

    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
        self.list()
    }

    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, _: &PCWSTR) -> Result<()> {
        if (flow, role) == (eRender, eMultimedia) {
            self.list()
        } else {
            Ok(())
        }
    }

    fn OnPropertyValueChanged(&self, _: &PCWSTR, key: &PROPERTYKEY) -> Result<()> {
        if *key == PKEY_Device_FriendlyName {
            self.list()
        } else {
            Ok(())
        }
    }
}

impl IAudioEndpointVolumeCallback_Impl for Ear_Impl {
    fn OnNotify(&self, _: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        self.read()
    }
}

impl IAudioSessionNotification_Impl for Ear_Impl {
    fn OnSessionCreated(&self, _: Ref<IAudioSessionControl>) -> Result<()> {
        self.list()
    }
}

impl IAudioSessionEvents_Impl for Ear_Impl {
    fn OnDisplayNameChanged(&self, _: &PCWSTR, _: *const GUID) -> Result<()> {
        self.list()
    }

    fn OnIconPathChanged(&self, _: &PCWSTR, _: *const GUID) -> Result<()> {
        Ok(())
    }

    fn OnSimpleVolumeChanged(&self, _: f32, _: BOOL, _: *const GUID) -> Result<()> {
        self.read()
    }

    fn OnChannelVolumeChanged(&self, _: u32, _: *const f32, _: u32, _: *const GUID) -> Result<()> {
        Ok(())
    }

    fn OnGroupingParamChanged(&self, _: *const GUID, _: *const GUID) -> Result<()> {
        Ok(())
    }

    fn OnStateChanged(&self, _: AudioSessionState) -> Result<()> {
        self.read()
    }

    fn OnSessionDisconnected(&self, _: AudioSessionDisconnectReason) -> Result<()> {
        self.list()
    }
}

struct CoreAudio {
    ear: Ears,
    // Before `devices`, so that they are let go first.
    outputs: Vec<Listened>,
    devices: Option<Devices>,
    /// Whose each session is, by Windows' identifier of it. Looked up when it is first seen: later its process number may
    /// be another program's.
    owners: HashMap<String, (Owner, String)>,
}

/// One [`Ear`], by each of its interfaces.
#[derive(Clone)]
struct Ears {
    devices: IMMNotificationClient,
    volume: IAudioEndpointVolumeCallback,
    created: IAudioSessionNotification,
    session: IAudioSessionEvents,
}

impl Ears {
    fn new(marks: Arc<Marks>) -> Ears {
        let ear = windows_core::ComObject::new(Ear { marks });
        Ears {
            devices: ear.to_interface(),
            volume: ear.to_interface(),
            created: ear.to_interface(),
            session: ear.to_interface(),
        }
    }
}

/// The list of devices, which tells when it changes.
struct Devices {
    all: IMMDeviceEnumerator,
    ear: IMMNotificationClient,
}

impl Devices {
    fn new(ears: &Ears) -> Result<Devices> {
        // SAFETY: COM is entered on this thread for as long as anything here lives.
        let all: IMMDeviceEnumerator =
            unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
        let ear = ears.devices.clone();
        // SAFETY: `ear` is kept until the drop takes this back.
        unsafe { all.RegisterEndpointNotificationCallback(&ear)? };
        Ok(Devices { all, ear })
    }
}

impl Drop for Devices {
    fn drop(&mut self) {
        // SAFETY: registered in `new`.
        let _ = unsafe { self.all.UnregisterEndpointNotificationCallback(&self.ear) };
    }
}

/// A device, its volume and its sessions, each of which tells when it changes.
struct Listened {
    id: String,
    name: String,
    default: bool,
    volume: IAudioEndpointVolume,
    manager: IAudioSessionManager2,
    sessions: Vec<Heard>,
    ears: Ears,
}

struct Heard {
    control: IAudioSessionControl2,
    volume: ISimpleAudioVolume,
    owner: Owner,
    name: String,
    ear: IAudioSessionEvents,
}

impl Listened {
    fn new(
        device: &IMMDevice,
        default: Option<&str>,
        ears: &Ears,
        owner: impl FnMut(&IAudioSessionControl2) -> (Owner, String),
    ) -> Result<Listened> {
        // SAFETY: calls on live objects of this thread; what they return is freed by `text` or is counted.
        unsafe {
            let id = text(device.GetId()?);
            let mut listened = Listened {
                name: friendly_name(device).unwrap_or_default(),
                default: default == Some(id.as_str()),
                id,
                volume: device.Activate(CLSCTX_ALL, None)?,
                manager: device.Activate(CLSCTX_ALL, None)?,
                sessions: Vec::new(),
                ears: ears.clone(),
            };
            // From here on the drop takes back whatever of this was done.
            listened.volume.RegisterControlChangeNotify(&ears.volume)?;
            listened
                .manager
                .RegisterSessionNotification(&ears.created)?;
            listened.hear_sessions(owner)?;
            Ok(listened)
        }
    }

    /// After the registration: a session that comes meanwhile is told of or in the list. Windows tells of none before
    /// the list was asked for its length.
    fn hear_sessions(
        &mut self,
        mut owner: impl FnMut(&IAudioSessionControl2) -> (Owner, String),
    ) -> Result<()> {
        // SAFETY: as in `new`.
        unsafe {
            let all = self.manager.GetSessionEnumerator()?;
            for i in 0..all.GetCount()? {
                let heard = all.GetSession(i).and_then(|s| {
                    let control: IAudioSessionControl2 = s.cast()?;
                    let volume = control.cast()?;
                    let ear = self.ears.session.clone();
                    let (owner, name) = owner(&control);
                    control.RegisterAudioSessionNotification(&ear)?;
                    Ok(Heard {
                        control,
                        volume,
                        owner,
                        name,
                        ear,
                    })
                });
                // One that went at this moment.
                self.sessions.extend(heard.ok());
            }
        }
        Ok(())
    }

    fn read(&self) -> Result<Output> {
        // SAFETY: calls on live objects of this thread.
        let (volume, muted) = unsafe {
            (
                self.volume.GetMasterVolumeLevelScalar()?,
                self.volume.GetMute()?,
            )
        };
        Ok(Output {
            id: self.id.clone(),
            name: self.name.clone(),
            default: self.default,
            volume,
            muted: muted.as_bool(),
            sessions: self
                .sessions
                .iter()
                .filter_map(|s| s.read().ok().flatten())
                .collect(),
        })
    }
}

impl Drop for Listened {
    fn drop(&mut self) {
        self.sessions.clear();
        // SAFETY: registered in `new`, or not, which is an error that means nothing here.
        unsafe {
            let _ = self
                .manager
                .UnregisterSessionNotification(&self.ears.created);
            let _ = self.volume.UnregisterControlChangeNotify(&self.ears.volume);
        }
    }
}

impl Heard {
    /// None once it is over.
    fn read(&self) -> Result<Option<Session>> {
        // SAFETY: calls on live objects of this thread.
        unsafe {
            let state = self.control.GetState()?;
            if state == AudioSessionStateExpired {
                return Ok(None);
            }
            Ok(Some(Session {
                owner: self.owner.clone(),
                name: self.name.clone(),
                volume: self.volume.GetMasterVolume()?,
                muted: self.volume.GetMute()?.as_bool(),
                playing: state == AudioSessionStateActive,
            }))
        }
    }
}

impl Drop for Heard {
    fn drop(&mut self) {
        // SAFETY: registered before this was made.
        let _ = unsafe { self.control.UnregisterAudioSessionNotification(&self.ear) };
    }
}

impl CoreAudio {
    fn new(marks: Arc<Marks>) -> CoreAudio {
        CoreAudio {
            ear: Ears::new(marks),
            outputs: Vec::new(),
            devices: None,
            owners: HashMap::new(),
        }
    }

    fn listen(&mut self) -> Result<Vec<Output>> {
        self.outputs.clear();
        let devices = match &mut self.devices {
            Some(devices) => devices,
            none => none.insert(Devices::new(&self.ear)?),
        };
        let known = std::mem::take(&mut self.owners);
        let owners = &mut self.owners;
        let mut owner = |session: &IAudioSessionControl2| {
            // SAFETY: calls on a live object of this thread.
            let id =
                unsafe { session.GetSessionInstanceIdentifier() }.map(|id| unsafe { text(id) });
            let Ok(id) = id else { return owner_of(session) };
            let of = known.get(&id).cloned().unwrap_or_else(|| owner_of(session));
            owners.insert(id, of.clone());
            of
        };
        // SAFETY: calls on live objects of this thread; `text` frees what it is given.
        let (default, all) = unsafe {
            let default = devices.all.GetDefaultAudioEndpoint(eRender, eMultimedia);
            let default = default.and_then(|d| d.GetId()).map(|id| text(id)).ok();
            (
                default,
                devices
                    .all
                    .EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?,
            )
        };
        let mut found = Vec::new();
        // SAFETY: as above.
        for i in 0..unsafe { all.GetCount()? } {
            // One that was unplugged at this moment is left out.
            let listened = unsafe { all.Item(i) }
                .and_then(|d| Listened::new(&d, default.as_deref(), &self.ear, &mut owner));
            let Ok(listened) = listened else { continue };
            let Ok(output) = listened.read() else {
                continue;
            };
            self.outputs.push(listened);
            found.push(output);
        }
        Ok(found)
    }
}

impl Mixer for CoreAudio {
    fn list(&mut self) -> Option<Vec<Output>> {
        let found = self.listen().ok();
        if found.is_none() {
            // Windows' audio service may have been started anew: nothing of the old one is of use.
            self.outputs.clear();
            self.devices = None;
        }
        found
    }

    fn read(&mut self) -> Option<Vec<Output>> {
        self.outputs.iter().map(|o| o.read().ok()).collect()
    }

    /// What does not work is seen at the next look.
    fn set(&mut self, key: &Key, change: Change) {
        let Some(output) = self.outputs.iter().find(|o| o.id == key.output) else {
            return;
        };
        let part = |percent: i32| percent.clamp(0, 100) as f32 / 100.0;
        let nobody = std::ptr::null();
        // SAFETY: calls on live objects of this thread. The context is not looked at by anyone and may be null.
        unsafe {
            let Some(owner) = &key.owner else {
                let _ = match change {
                    Change::Percent(p) => output.volume.SetMasterVolumeLevelScalar(part(p), nobody),
                    Change::Muted(muted) => output.volume.SetMute(muted, nobody),
                };
                return;
            };
            for session in output.sessions.iter().filter(|s| s.owner == *owner) {
                let _ = match change {
                    Change::Percent(p) => session.volume.SetMasterVolume(part(p), nobody),
                    Change::Muted(muted) => session.volume.SetMute(muted, nobody),
                };
            }
        }
    }
}

/// Whose session this is, and that program's name.
fn owner_of(session: &IAudioSessionControl2) -> (Owner, String) {
    // SAFETY: calls on a live object of this thread; `text` frees what it is given.
    unsafe {
        if session.IsSystemSoundsSession() == S_OK {
            return (Owner::System, String::new());
        }
        // A resource's address, not a name, when it begins with `@`.
        let called = session
            .GetDisplayName()
            .map(|n| text(n))
            .unwrap_or_default();
        let called = Some(called).filter(|n| !n.trim().is_empty() && !n.starts_with('@'));
        let path = session.GetProcessId().ok().and_then(program_of);
        let Some(path) = path else {
            let id = session
                .GetSessionIdentifier()
                .map(|id| text(id))
                .unwrap_or_default();
            return (Owner::Unknown(id), called.unwrap_or_default());
        };
        let stem = || {
            Path::new(&path)
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
        };
        let name = description(&path)
            .or(called)
            .or_else(stem)
            .unwrap_or_default();
        (Owner::Program(path.to_lowercase()), name)
    }
}

/// The path of a running program. None for one with more rights than this.
fn program_of(process: u32) -> Option<String> {
    if process == 0 {
        return None;
    }
    let mut path = vec![0u16; 32_768];
    let mut length = path.len() as u32;
    // SAFETY: the buffer is as long as said and lives through the call; the handle is closed here, once.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process).ok()?;
        let named = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &mut length,
        );
        let _ = CloseHandle(handle);
        named.ok()?;
    }
    String::from_utf16(path.get(..length as usize)?).ok()
}

/// The `FileDescription` in a program's version information: what Windows' own mixer and task manager call it.
fn description(path: &str) -> Option<String> {
    let path = HSTRING::from(path);
    // SAFETY: the buffer is as long as Windows asked for, and aligned for what it holds.
    let block = unsafe {
        let size = GetFileVersionInfoSizeW(&path, None);
        if size == 0 {
            return None;
        }
        let mut block = vec![0u32; (size as usize).div_ceil(4)];
        GetFileVersionInfoW(&path, None, size, block.as_mut_ptr().cast()).ok()?;
        block
    };
    let languages = value(&block, r"\VarFileInfo\Translation").unwrap_or_default();
    // Then US English in Unicode, for a file that does not say.
    let languages = languages
        .as_chunks::<2>()
        .0
        .iter()
        .map(|l| (l[0], l[1]))
        .chain([(0x409, 0x4b0)]);
    languages
        .filter_map(|(language, page)| {
            value(
                &block,
                &format!(r"\StringFileInfo\{language:04x}{page:04x}\FileDescription"),
            )
        })
        .map(|name| String::from_utf16_lossy(name.split(|c| *c == 0).next().unwrap_or_default()))
        .find(|name| !name.trim().is_empty())
}

/// One value of a file's version information, in 16-bit units.
fn value(block: &[u32], name: &str) -> Option<Vec<u16>> {
    let mut at: *mut c_void = std::ptr::null_mut();
    let mut length = 0;
    // SAFETY: `block` is what `GetFileVersionInfoW` filled; the call only reads it.
    let found = unsafe {
        VerQueryValueW(
            block.as_ptr().cast(),
            &HSTRING::from(name),
            &mut at,
            &mut length,
        )
    };
    if !found.as_bool() || at.is_null() {
        return None;
    }
    // Windows gives the length in characters for a text and in bytes for the rest; the file may say what it likes. So it is
    // held against the block's end.
    let units = if name.ends_with("Translation") {
        length as usize / 2
    } else {
        length as usize
    };
    let begin = (at as usize).checked_sub(block.as_ptr() as usize)?;
    let room = size_of_val(block).checked_sub(begin)? / 2;
    // SAFETY: inside `block`, which lives on, by the line above; it holds plain numbers.
    Some(
        (0..units.min(room))
            .map(|i| unsafe { at.cast::<u16>().add(i).read_unaligned() })
            .collect(),
    )
}

fn friendly_name(device: &IMMDevice) -> Result<String> {
    // SAFETY: calls on live objects of this thread; the value frees itself.
    let name = unsafe {
        device
            .OpenPropertyStore(STGM_READ)?
            .GetValue(&PKEY_Device_FriendlyName)?
    };
    Ok(name.to_string())
}

/// A text Windows made for the caller, who frees it.
///
/// # Safety
///
/// `from` is null or a text from `CoTaskMemAlloc` that nobody else frees.
unsafe fn text(from: PWSTR) -> String {
    if from.is_null() {
        return String::new();
    }
    // SAFETY: by the condition above.
    unsafe {
        let text = String::from_utf16_lossy(from.as_wide());
        CoTaskMemFree(Some(from.0.cast()));
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;
    use std::time::{Duration, Instant};
    use windows::Win32::Media::Audio::{
        IAudioClient, IAudioRenderClient, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED,
    };

    #[test]
    fn a_program_has_a_path_and_a_name() {
        let path = program_of(std::process::id()).unwrap();
        assert!(path.ends_with(".exe"), "{path}");
        assert_eq!(program_of(0), None);
        let system = std::env::var("SystemRoot").unwrap();
        assert!(description(&format!(r"{system}\explorer.exe")).is_some_and(|n| !n.is_empty()));
        // A test program has no version information.
        assert_eq!(
            (description(&path), description(r"C:\no\such.exe")),
            (None, None)
        );
    }

    #[test]
    fn listing_and_letting_go_twice_is_fine_with_or_without_a_device() {
        let (to, orders) = channel();
        let _com = Com::enter();
        let marks = Arc::new(Marks::new(to));
        for _ in 0..2 {
            let mut audio = CoreAudio::new(marks.clone());
            let first = audio.list();
            let ids = |outputs: Option<Vec<Output>>| {
                outputs.map(|o| o.into_iter().map(|o| o.id).collect::<Vec<_>>())
            };
            if let Some(first) = &first {
                assert!(first.iter().filter(|o| o.default).count() <= 1);
                assert!(first
                    .iter()
                    .all(|o| !o.id.is_empty() && (0.0..=1.0).contains(&o.volume)));
            }
            assert_eq!(ids(audio.list()), ids(first));
        }
        drop(orders);
    }

    /// Plays silence, and changes the volume of that alone: this test program's own session on the default device.
    #[test]
    #[ignore = "needs a playback device"]
    fn what_is_set_is_heard_and_read_back() {
        let _com = Com::enter();
        // SAFETY: as Windows documents them; the format is freed with the process.
        let (_client, _render) = unsafe {
            let all: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).unwrap();
            let device = all.GetDefaultAudioEndpoint(eRender, eMultimedia).unwrap();
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None).unwrap();
            let format = client.GetMixFormat().unwrap();
            client
                .Initialize(AUDCLNT_SHAREMODE_SHARED, 0, 20_000_000, 0, format, None)
                .unwrap();
            let render: IAudioRenderClient = client.GetService().unwrap();
            let frames = client.GetBufferSize().unwrap();
            render.GetBuffer(frames).unwrap();
            render
                .ReleaseBuffer(frames, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)
                .unwrap();
            client.Start().unwrap();
            (client, render)
        };
        let me = Path::new(&program_of(std::process::id()).unwrap())
            .file_stem()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let me = me.chars().take(mixer::MAX_NAME - 1).collect::<String>();
        let (to, orders) = channel();
        let (tx, looks) = channel();
        let own = to.clone();
        let thread = std::thread::spawn(move || {
            work(&orders, own, move |found, through| {
                tx.send((found, through)).unwrap()
            })
        });
        let own = |found: &Option<Vec<Device>>| {
            let default = found.iter().flatten().find(|d| d.default).unwrap().clone();
            default
                .programs
                .into_iter()
                .find(|p| p.name.starts_with(&me))
                .unwrap_or_else(|| panic!("{me}"))
        };
        let next = |number| loop {
            let (found, through) = looks.recv_timeout(Duration::from_secs(3)).unwrap();
            if through >= number {
                break own(&found);
            }
        };
        let first = next(0);
        assert!(first.playing);
        let set = |change, number| {
            to.send(Order::Set {
                id: first.id,
                change,
                number,
            })
            .unwrap()
        };
        for (number, percent) in [(1, 37), (2, 0), (3, 73), (4, 100)] {
            set(Change::Percent(percent), number);
            assert_eq!(next(number).percent, percent);
        }
        set(Change::Muted(true), 5);
        assert!(next(5).muted);
        set(Change::Muted(false), 6);
        assert!(!next(6).muted);
        // Then nothing happens, but for what other programs do.
        std::thread::sleep(Duration::from_millis(300));
        let before = looks.try_iter().count();
        std::thread::sleep(Duration::from_secs(2));
        let idle = looks.try_iter().count();
        println!("looks after the last change: {before}, then in two seconds: {idle}");
        let stopped = Instant::now();
        to.send(Order::Stop).unwrap();
        thread.join().unwrap();
        println!("ended in {:?}", stopped.elapsed());
    }
}
