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
use windows::Win32::Foundation::{CloseHandle, ERROR_NOT_FOUND, E_FAIL, PROPERTYKEY, S_OK};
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
    GetDriveTypeW, GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_MULTITHREADED, STGM_READ,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_core::{implement, Interface, Ref, Result, BOOL, GUID, HSTRING, PCWSTR, PWSTR};

use crate::mixer::{self, Device, Done, Key, Listing, Marks, Mixer, Order, Output, Owner, Session};

/// The whole of the thread: until `orders` says `Stop`. `to` is the other end of `orders`, for what Windows tells.
pub fn work(
    orders: &Receiver<Order>,
    to: Sender<Order>,
    tell: impl FnMut(Option<Vec<Device>>, &Done),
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
    owners: HashMap<String, Whose>,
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
    /// No session is left out because it gave no answer, and all of this is listened to.
    whole: bool,
    ears: Ears,
}

struct Heard {
    control: IAudioSessionControl2,
    /// None when Windows did not give it.
    volume: Option<ISimpleAudioVolume>,
    owner: Owner,
    name: String,
    /// None when Windows did not take it: this session tells nothing, and is still read and set.
    ear: Option<IAudioSessionEvents>,
}

impl Listened {
    fn new(
        device: &IMMDevice,
        default: Option<&str>,
        ears: &Ears,
        owner: impl FnMut(&IAudioSessionControl2) -> Option<Whose>,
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
                whole: true,
                ears: ears.clone(),
            };
            // From here on the drop takes back whatever of this was done.
            let volume = listened.volume.RegisterControlChangeNotify(&ears.volume);
            let created = listened.manager.RegisterSessionNotification(&ears.created);
            let sessions = listened.hear_sessions(owner);
            // What is not listened to is still read and set. It is listed again soon.
            listened.whole &= volume.is_ok() && created.is_ok() && sessions.is_ok();
            Ok(listened)
        }
    }

    /// After the registration: a session that comes meanwhile is told of or in the list. Windows tells of none before
    /// the list was asked for its length.
    fn hear_sessions(
        &mut self,
        mut owner: impl FnMut(&IAudioSessionControl2) -> Option<Whose>,
    ) -> Result<()> {
        // SAFETY: as in `new`.
        unsafe {
            let all = self.manager.GetSessionEnumerator()?;
            for i in 0..all.GetCount()? {
                let heard = all.GetSession(i).and_then(|s| {
                    let control: IAudioSessionControl2 = s.cast()?;
                    let volume = control.cast().ok();
                    let ear = self.ears.session.clone();
                    let whose = owner(&control).ok_or(E_FAIL)?;
                    let hears = control.RegisterAudioSessionNotification(&ear).is_ok();
                    Ok(Heard {
                        name: whose.name(&control),
                        owner: whose.owner,
                        control,
                        volume,
                        ear: hears.then_some(ear),
                    })
                });
                self.whole &= heard.as_ref().is_ok_and(|h| h.ear.is_some());
                self.sessions.extend(heard.ok());
            }
        }
        Ok(())
    }

    /// And whether every session gave an answer.
    fn read(&self) -> Result<(Output, bool)> {
        // SAFETY: calls on live objects of this thread.
        let (volume, muted) = unsafe {
            (
                self.volume.GetMasterVolumeLevelScalar()?,
                self.volume.GetMute()?,
            )
        };
        let mut whole = self.whole;
        let read = |s: &Heard| {
            s.read().unwrap_or_else(|_| {
                whole = false;
                Some(s.lost())
            })
        };
        let sessions = self.sessions.iter().filter_map(read).collect();
        let output = Output {
            id: self.id.clone(),
            name: self.name.clone(),
            default: self.default,
            volume,
            muted: muted.as_bool(),
            sessions,
        };
        Ok((output, whole))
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
            let volume = self.volume.as_ref().ok_or(E_FAIL)?;
            Ok(Some(Session {
                owner: self.owner.clone(),
                name: self.name.clone(),
                volume: volume.GetMasterVolume()?,
                muted: volume.GetMute()?.as_bool(),
                playing: state == AudioSessionStateActive,
                known: true,
            }))
        }
    }

    /// In place of what could not be read.
    fn lost(&self) -> Session {
        Session {
            owner: self.owner.clone(),
            name: self.name.clone(),
            volume: 0.0,
            muted: false,
            playing: false,
            known: false,
        }
    }
}

impl Drop for Heard {
    fn drop(&mut self) {
        if let Some(ear) = &self.ear {
            // SAFETY: registered before this was made.
            let _ = unsafe { self.control.UnregisterAudioSessionNotification(ear) };
        }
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

    fn listen(&mut self) -> Result<Listing> {
        self.outputs.clear();
        let devices = match &mut self.devices {
            Some(devices) => devices,
            none => none.insert(Devices::new(&self.ear)?),
        };
        let known = std::mem::take(&mut self.owners);
        let owners = &mut self.owners;
        let mut owner = |session: &IAudioSessionControl2| {
            // SAFETY: calls on a live object of this thread; `text` frees what it is given.
            let id = unsafe { session.GetSessionInstanceIdentifier().map(|id| text(id)) };
            let id = id.ok().filter(|id| !id.is_empty());
            let known = id.as_ref().and_then(|id| known.get(id)).cloned();
            let whose = known.or_else(|| Whose::of(session, id.as_deref()))?;
            if let Some(id) = id {
                owners.insert(id, whose.clone());
            }
            Some(whose)
        };
        // SAFETY: calls on live objects of this thread; `text` frees what it is given.
        let (default, all) = unsafe {
            let default = devices.all.GetDefaultAudioEndpoint(eRender, eMultimedia);
            (
                default.and_then(|d| d.GetId()).map(|id| text(id)),
                devices
                    .all
                    .EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?,
            )
        };
        let (default, told) = match default {
            Ok(id) => (Some(id), true),
            // There is none.
            Err(e) if e.code() == ERROR_NOT_FOUND.to_hresult() => (None, true),
            // The one from before may be the default no more, so none is said to be.
            Err(_) => (None, false),
        };
        let default = default.as_deref();
        let mut found = Listing {
            outputs: Vec::new(),
            whole: told,
        };
        // SAFETY: as above.
        for i in 0..unsafe { all.GetCount()? } {
            // One that gives no answer now is left out, and looked for again.
            let listened = unsafe { all.Item(i) }
                .and_then(|d| Listened::new(&d, default, &self.ear, &mut owner));
            match listened.and_then(|l| Ok((l.read()?, l))) {
                Ok(((output, whole), listened)) => {
                    found.whole &= whole;
                    self.outputs.push(listened);
                    found.outputs.push(output);
                }
                Err(_) => found.whole = false,
            }
        }
        found.whole &= default.is_none() || found.outputs.iter().any(|o| o.default);
        Ok(found)
    }
}

impl Mixer for CoreAudio {
    fn list(&mut self) -> Option<Listing> {
        let found = self.listen().ok();
        if found.is_none() {
            // Windows' audio service may have been started anew: nothing of the old one is of use.
            self.outputs.clear();
            self.devices = None;
        }
        found
    }

    fn read(&mut self) -> Option<Listing> {
        let read = self.outputs.iter().map(|o| o.read().ok());
        let (outputs, whole): (Vec<_>, Vec<_>) =
            read.collect::<Option<Vec<_>>>()?.into_iter().unzip();
        Some(Listing {
            outputs,
            whole: whole.into_iter().all(|w| w),
        })
    }

    fn set(&mut self, key: &Key, volume: f32) -> Option<f32> {
        let output = self.outputs.iter().find(|o| o.id == key.output)?;
        let Some(owner) = &key.owner else {
            // SAFETY: calls on live objects of this thread. The context is not looked at by anyone and may be null.
            return unsafe {
                output
                    .volume
                    .SetMasterVolumeLevelScalar(volume, std::ptr::null())
                    .ok()?;
                output.volume.GetMasterVolumeLevelScalar().ok()
            };
        };
        let mut all = true;
        for session in output.sessions.iter().filter(|s| s.owner == *owner) {
            // SAFETY: as above.
            let set =
                |v: &ISimpleAudioVolume| unsafe { v.SetMasterVolume(volume, std::ptr::null()) };
            all &= session.volume.as_ref().is_some_and(|v| set(v).is_ok());
        }
        all.then_some(volume)
    }

    /// What does not work is seen at the next look.
    fn mute(&mut self, key: &Key, muted: bool) {
        let Some(output) = self.outputs.iter().find(|o| o.id == key.output) else {
            return;
        };
        // SAFETY: as in `set`.
        unsafe {
            let Some(owner) = &key.owner else {
                let _ = output.volume.SetMute(muted, std::ptr::null());
                return;
            };
            for session in output.sessions.iter().filter(|s| s.owner == *owner) {
                if let Some(volume) = &session.volume {
                    let _ = volume.SetMute(muted, std::ptr::null());
                }
            }
        }
    }
}

/// Whose a session is, and what its file says of the program's name. Neither changes while the session lives.
#[derive(Clone)]
struct Whose {
    owner: Owner,
    described: Option<String>,
    file: Option<String>,
}

impl Whose {
    /// `instance` is Windows' identifier of this very session. None when nothing tells it from another.
    fn of(session: &IAudioSessionControl2, instance: Option<&str>) -> Option<Whose> {
        let nameless = |owner| {
            Some(Whose {
                owner,
                described: None,
                file: None,
            })
        };
        // SAFETY: calls on a live object of this thread; `text` frees what it is given.
        unsafe {
            if session.IsSystemSoundsSession() == S_OK {
                return nameless(Owner::System);
            }
            let Some(path) = session.GetProcessId().ok().and_then(program_of) else {
                let id = session.GetSessionIdentifier().map(|id| text(id));
                let id = id.ok().filter(|id| !id.is_empty());
                return nameless(Owner::Unknown(id.or(instance.map(Into::into))?));
            };
            let file = Path::new(&path).file_stem();
            Some(Whose {
                owner: Owner::Program(path.to_lowercase()),
                described: description(&path),
                file: file.map(|f| f.to_string_lossy().into_owned()),
            })
        }
    }

    /// The session's own name may change at any time.
    fn name(&self, session: &IAudioSessionControl2) -> String {
        if let Some(described) = &self.described {
            return described.clone();
        }
        // SAFETY: as in `of`.
        let called = unsafe { session.GetDisplayName().map(|n| text(n)) };
        // A resource's address, not a name, when it begins with `@`.
        let named = |n: &String| !n.trim().is_empty() && !n.starts_with('@');
        let called = called.ok().filter(named);
        called.or_else(|| self.file.clone()).unwrap_or_default()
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

/// Whether the file is on a drive of this computer. Reading another would go over the network, which the plug-in does not do,
/// and might wait for long.
fn is_local(path: &str) -> bool {
    let [letter, b':', b'\\', ..] = path.as_bytes() else {
        return false;
    };
    let root = HSTRING::from(format!("{}:\\", char::from(*letter)));
    // SAFETY: the text ends in a zero and lives through the call.
    let drive = unsafe { GetDriveTypeW(&root) };
    // Removable, fixed, optical and in memory; 4 is a network drive, 0 and 1 are not known.
    letter.is_ascii_alphabetic() && matches!(drive, 2 | 3 | 5 | 6)
}

/// The `FileDescription` in a program's version information: what Windows' own mixer and task manager call it. None for a
/// file that is not on this computer.
fn description(path: &str) -> Option<String> {
    if !is_local(path) {
        return None;
    }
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
    use std::time::Duration;
    use windows::Win32::Media::Audio::{
        IAudioClient, IAudioRenderClient, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED,
    };

    #[test]
    fn only_files_on_this_computer_are_read() {
        let own = std::env::current_exe().unwrap();
        assert!(is_local(own.to_str().unwrap()));
        for path in [
            r"\\server\share\a.exe",
            r"\\?\UNC\server\share\a.exe",
            r"\\?\C:\a.exe",
            r"\Device\Mup\server\share\a.exe",
            r"C:a.exe",
            r"1:\a.exe",
            "a.exe",
            "",
        ] {
            assert!(!is_local(path), "{path}");
            assert_eq!(description(path), None);
        }
    }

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
            let ids = |outputs: Option<Listing>| {
                outputs.map(|l| l.outputs.into_iter().map(|o| o.id).collect::<Vec<_>>())
            };
            if let Some(first) = &first {
                assert!(first.outputs.iter().filter(|o| o.default).count() <= 1);
                assert!(first
                    .outputs
                    .iter()
                    .all(|o| !o.id.is_empty() && (0.0..=1.0).contains(&o.volume)));
            }
            assert_eq!(ids(audio.list()), ids(first));
        }
        drop(orders);
    }

    /// Plays silence, and changes the volume of that alone: the session of the very program this test runs in.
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
        let me = Owner::Program(program_of(std::process::id()).unwrap().to_lowercase());
        let (to, orders) = channel();
        let marks = Arc::new(Marks::new(to));
        let mut audio = CoreAudio::new(marks.clone());
        let listing = audio.list().unwrap();
        assert!(listing.whole);
        let output = listing.outputs.iter().find(|o| o.default).unwrap();
        let key = Key {
            output: output.id.clone(),
            owner: Some(me.clone()),
        };
        let own = |outputs: &[Output]| {
            let output = outputs.iter().find(|o| o.id == key.output).unwrap();
            let own = output.sessions.iter().find(|s| s.owner == me);
            own.expect("this program's session").clone()
        };
        assert!(own(&listing.outputs).playing);
        let heard = |what: &str| {
            let told = orders.recv_timeout(Duration::from_secs(3));
            assert_eq!(told, Ok(Order::Look), "Windows tells of {what}");
            marks.take();
            orders.try_iter().for_each(drop);
        };
        marks.take();
        orders.try_iter().for_each(drop);
        for volume in [0.37, 0.0, 0.73, 1.0] {
            assert_eq!(audio.set(&key, volume), Some(volume));
            heard("a volume");
            let now = own(&audio.read().unwrap().outputs);
            assert!((now.volume - volume).abs() < 1e-4);
        }
        for muted in [true, false] {
            audio.mute(&key, muted);
            heard("a mute");
            assert_eq!(own(&audio.read().unwrap().outputs).muted, muted);
        }
        // Listed again it is the same program, and there is nothing at a device that is not there.
        assert!(own(&audio.list().unwrap().outputs).playing);
        let nowhere = Key {
            output: "?".into(),
            owner: None,
        };
        assert_eq!(audio.set(&nowhere, 0.01), None);
        // Then nothing happens, but for what other programs do.
        std::thread::sleep(Duration::from_millis(300));
        marks.take();
        orders.try_iter().for_each(drop);
        std::thread::sleep(Duration::from_secs(2));
        println!("told of in two idle seconds: {}", orders.try_iter().count());
    }
}
