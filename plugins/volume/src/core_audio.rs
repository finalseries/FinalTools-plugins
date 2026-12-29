//! Windows' mixer through Core Audio (`IMMDeviceEnumerator`, `IAudioEndpointVolume`, `IAudioSessionManager2`).
//!
//! Every object here is made, used and let go on the one thread that runs [`work`], which is in the multithreaded
//! apartment: Windows tells of new sessions nowhere else. Windows calls [`Ear`] on threads of its own, where nothing may
//! wait and nothing may be let go, so all it does there is leave a mark. A new session is handed over by [`Bell`]: Windows
//! may leave it out of the list it gives.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::io::ErrorKind;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

use windows::Win32::Devices::FunctionDiscovery::{
    PKEY_DeviceClass_IconPath, PKEY_Device_FriendlyName,
};
use windows::Win32::Foundation::{
    CloseHandle, CO_E_OBJNOTCONNECTED, ERROR_ACCESS_DENIED, ERROR_GEN_FAILURE,
    ERROR_INVALID_FUNCTION, ERROR_INVALID_PARAMETER, ERROR_NOT_FOUND, ERROR_NOT_SUPPORTED,
    ERROR_SUCCESS, E_FAIL, HANDLE, HMODULE, PROPERTYKEY, RPC_E_DISCONNECTED, S_OK,
};
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
    IAudioMeterInformation,
};
use windows::Win32::Media::Audio::{
    eMultimedia, eRender, AudioSessionDisconnectReason, AudioSessionState, AudioSessionStateActive,
    AudioSessionStateExpired, EDataFlow, ERole, IAudioSessionControl, IAudioSessionControl2,
    IAudioSessionEvents, IAudioSessionEvents_Impl, IAudioSessionManager2,
    IAudioSessionNotification, IAudioSessionNotification_Impl, IMMDevice, IMMDeviceEnumerator,
    IMMNotificationClient, IMMNotificationClient_Impl, ISimpleAudioVolume, MMDeviceEnumerator,
    AUDCLNT_E_DEVICE_INVALIDATED, AUDCLNT_E_RESOURCES_INVALIDATED, AUDCLNT_E_SERVICE_NOT_RUNNING,
    AUDIO_VOLUME_NOTIFICATION_DATA, DEVICE_STATE, DEVICE_STATE_ACTIVE,
};
use windows::Win32::Storage::FileSystem::{
    FileIdInfo, GetDriveTypeW, GetFileInformationByHandleEx, GetFileVersionInfoSizeW,
    GetFileVersionInfoW, VerQueryValueW, FILE_ID_INFO, FILE_READ_ATTRIBUTES,
};
use windows::Win32::Storage::Packaging::Appx::{
    GetApplicationUserModelId, APPLICATION_USER_MODEL_ID_MAX_LENGTH,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED, STGM_READ,
};
use windows::Win32::System::ProcessStatus::{
    EnumProcessModulesEx, K32GetModuleBaseNameW, LIST_MODULES_ALL,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_INFORMATION,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ,
};
use windows_core::{
    implement, Interface, Ref, Result, BOOL, GUID, HRESULT, HSTRING, PCWSTR, PWSTR,
};

use crate::com::Com;
use crate::icons::expanded;
use crate::mixer::{
    self, Device, Done, Icon, Key, Listing, Marks, Mixer, Order, Output, Owner, Session,
};

/// The whole of the thread: until `orders` says `Stop`. `to` is the other end of `orders`, for what Windows tells.
pub fn work(
    orders: &Receiver<Order>,
    to: Sender<Order>,
    tell: impl FnMut(Option<Vec<Device>>, &Done) -> u64,
    sound: impl FnMut(Vec<(u32, u8)>),
) {
    let _com = Com::enter(COINIT_MULTITHREADED);
    let marks = Arc::new(Marks::new(to));
    let mut audio = CoreAudio::new(marks.clone());
    mixer::work(&mut audio, &marks, orders, tell, sound);
}

/// What Windows calls when something changed.
#[implement(
    IMMNotificationClient,
    IAudioEndpointVolumeCallback,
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

/// What Windows calls when a session comes to `device`.
#[implement(IAudioSessionNotification)]
struct Bell {
    device: String,
    to: Sender<Came>,
    marks: Arc<Marks>,
}

struct Came {
    device: String,
    session: IAudioSessionControl,
}

// SAFETY: Windows calls `Bell` in the multithreaded apartment, which the audio thread is in too. Any thread in it may use
// the object.
unsafe impl Send for Came {}

impl IAudioSessionNotification_Impl for Bell_Impl {
    fn OnSessionCreated(&self, session: Ref<IAudioSessionControl>) -> Result<()> {
        let came = Came {
            device: self.device.clone(),
            session: session.ok()?.clone(),
        };
        // Not taken any more, it is let go here, but not as the last: the caller has it too.
        let _ = self.to.send(came);
        self.marks.list();
        Ok(())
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
    /// One for each device. The old one stays until there is a new one, so that no session comes unheard.
    watches: Vec<Watch>,
    /// The sessions that came since this began, until they are over.
    came: Vec<Kept>,
    bell: Sender<Came>,
    rung: Receiver<Came>,
    marks: Arc<Marks>,
    /// Whose each session is, by Windows' identifier of it. Looked up when it is first seen: later its process number may
    /// be another program's.
    owners: HashMap<String, Owned>,
}

/// One [`Ear`], by each of its interfaces.
#[derive(Clone)]
struct Ears {
    devices: IMMNotificationClient,
    volume: IAudioEndpointVolumeCallback,
    session: IAudioSessionEvents,
}

impl Ears {
    fn new(marks: Arc<Marks>) -> Ears {
        let ear = windows_core::ComObject::new(Ear { marks });
        Ears {
            devices: ear.to_interface(),
            volume: ear.to_interface(),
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

/// Puts `new` in the place of the one that watched its device. False when it will not tell of all that comes, since Windows
/// did not take it or its sessions were not `counted`: then the old one stays.
fn relieve(watches: &mut Vec<Watch>, new: Watch, counted: bool) -> bool {
    let tells = counted && new.bell.is_some();
    if tells {
        watches.retain(|w| w.device != new.device);
        watches.push(new);
    }
    tells
}

/// Tells of the sessions that come to a device.
struct Watch {
    device: String,
    manager: IAudioSessionManager2,
    /// None when Windows did not take it.
    bell: Option<IAudioSessionNotification>,
}

impl Watch {
    fn new(device: &IMMDevice, id: &str, to: &Sender<Came>, marks: &Arc<Marks>) -> Result<Watch> {
        let bell: IAudioSessionNotification = Bell {
            device: id.into(),
            to: to.clone(),
            marks: marks.clone(),
        }
        .into();
        // SAFETY: calls on live objects of this thread; `bell` is kept until the drop takes this back.
        unsafe {
            let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None)?;
            let hears = manager.RegisterSessionNotification(&bell).is_ok();
            Ok(Watch {
                device: id.into(),
                manager,
                bell: hears.then_some(bell),
            })
        }
    }

    /// The sessions Windows lists. After the registration: it tells of none that come before it was asked for the length.
    fn sessions(&self) -> Result<Vec<Result<IAudioSessionControl2>>> {
        // SAFETY: calls on live objects of this thread.
        unsafe {
            let all = self.manager.GetSessionEnumerator()?;
            let one = |i| all.GetSession(i).and_then(|s| s.cast());
            Ok((0..all.GetCount()?).map(one).collect())
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        if let Some(bell) = &self.bell {
            // SAFETY: registered in `new`.
            let _ = unsafe { self.manager.UnregisterSessionNotification(bell) };
        }
    }
}

/// `AUDCLNT_S_NO_SINGLE_PROCESS`.
const NO_SINGLE_PROCESS: HRESULT = HRESULT(0x0889_000d);

/// `RPC_S_SERVER_UNAVAILABLE`.
const NO_SERVER: HRESULT = HRESULT(0x8007_06ba_u32 as i32);

/// A session that came.
struct Kept {
    device: String,
    session: IAudioSessionControl,
    /// None until Windows gives it, and with it the one below.
    control: Option<IAudioSessionControl2>,
    instance: Option<String>,
}

impl Kept {
    fn new(came: Came) -> Kept {
        let mut kept = Kept {
            device: came.device,
            session: came.session,
            control: None,
            instance: None,
        };
        kept.ask();
        kept
    }

    fn ask(&mut self) {
        if self.control.is_none() {
            self.control = self.session.cast().ok();
        }
        if self.instance.is_none() {
            self.instance = self.control.as_ref().and_then(instance);
        }
    }
}

fn is_over(session: &IAudioSessionControl) -> bool {
    // SAFETY: a call on a live object of this thread.
    match unsafe { session.GetState() } {
        Ok(state) => state == AudioSessionStateExpired,
        // Its device or Windows' audio service went, and it with them. Else it gives no answer only now.
        Err(e) => [
            AUDCLNT_E_DEVICE_INVALIDATED,
            AUDCLNT_E_RESOURCES_INVALIDATED,
            AUDCLNT_E_SERVICE_NOT_RUNNING,
            CO_E_OBJNOTCONNECTED,
            RPC_E_DISCONNECTED,
            NO_SERVER,
        ]
        .contains(&e.code()),
    }
}

/// Windows' identifier of this very session.
fn instance(session: &IAudioSessionControl2) -> Option<String> {
    // SAFETY: a call on a live object of this thread; `text` frees what it is given.
    let id = unsafe { session.GetSessionInstanceIdentifier().map(|id| text(id)) };
    id.ok().filter(|id| !id.is_empty())
}

/// A device, its volume and its sessions, each of which tells when it changes.
struct Listened {
    id: String,
    name: String,
    icon: Icon,
    default: bool,
    volume: IAudioEndpointVolume,
    /// None when Windows did not give it.
    meter: Option<IAudioMeterInformation>,
    sessions: Vec<Heard>,
    /// No session is left out because it gave no answer.
    whole: bool,
    /// All of this is listened to, and told its name.
    heard: bool,
    ears: Ears,
}

struct Heard {
    control: IAudioSessionControl2,
    /// None when Windows did not give it.
    volume: Option<ISimpleAudioVolume>,
    meter: Option<IAudioMeterInformation>,
    /// As it was read last: Windows tells when it is another.
    playing: Cell<bool>,
    owner: Owner,
    name: String,
    icon: Icon,
    /// None when Windows did not take it: this session tells nothing, and is still read and set.
    ear: Option<IAudioSessionEvents>,
}

impl Listened {
    fn new(device: &IMMDevice, id: String, default: Option<&str>, ears: &Ears) -> Result<Listened> {
        // SAFETY: calls on live objects of this thread.
        unsafe {
            let name = friendly_name(device);
            let named = name.is_ok();
            let mut listened = Listened {
                name: name.unwrap_or_default(),
                icon: Icon::device(icon_of(device)),
                default: default == Some(id.as_str()),
                id,
                volume: device.Activate(CLSCTX_ALL, None)?,
                meter: device.Activate(CLSCTX_ALL, None).ok(),
                sessions: Vec::new(),
                whole: true,
                heard: true,
                ears: ears.clone(),
            };
            // From here on the drop takes it back. What is not listened to is still read and set, and listed again soon.
            let told = listened.volume.RegisterControlChangeNotify(&ears.volume);
            listened.heard = named && told.is_ok();
            Ok(listened)
        }
    }

    /// Those that Windows `listed`, and those that `came` and are not among them. Gives their identifiers, also of those
    /// whose owner is not known yet, and whether none is missing.
    fn hear(
        &mut self,
        listed: Result<Vec<Result<IAudioSessionControl2>>>,
        came: &[Kept],
        mut owner: impl FnMut(&IAudioSessionControl2, &str) -> Option<Whose>,
    ) -> (HashSet<String>, bool) {
        self.whole &= listed.is_ok();
        let mut all: Vec<(IAudioSessionControl2, Option<String>)> = Vec::new();
        for control in listed.into_iter().flatten() {
            self.whole &= control.is_ok();
            all.extend(control.ok().map(|c| (c.clone(), instance(&c))));
        }
        for kept in came.iter().filter(|k| k.device == self.id) {
            let Some(control) = &kept.control else {
                self.whole = false;
                continue;
            };
            let is_kept = |id: &Option<String>| id.is_some() && *id == kept.instance;
            if !all.iter().any(|(_, id)| is_kept(id)) {
                all.push((control.clone(), kept.instance.clone()));
            }
        }
        // Without its identifier none can say whether it was seen before, when its process number was still its own.
        self.whole &= all.iter().all(|(_, id)| id.is_some());
        let named = self.whole;
        let mut ids = HashSet::new();
        for (control, id) in all {
            let Some(id) = id else { continue };
            let whose = owner(&control, &id);
            ids.insert(id);
            let Some(whose) = whose else {
                self.whole = false;
                continue;
            };
            let ear = self.ears.session.clone();
            // SAFETY: a call on a live object of this thread; `ear` is kept until the drop takes this back.
            let hears = unsafe { control.RegisterAudioSessionNotification(&ear) }.is_ok();
            let (name, told) = whose.name(&control);
            self.heard &= hears && told;
            self.sessions.push(Heard {
                name,
                icon: whose.icon,
                owner: whose.owner,
                volume: control.cast().ok(),
                meter: control.cast().ok(),
                playing: Cell::new(false),
                control,
                ear: hears.then_some(ear),
            });
        }
        (ids, named)
    }

    /// Of the sessions of one program that are not over. None when one gives no answer or has none, and when there is none.
    fn volumes(&self, owner: &Owner) -> Option<Vec<ISimpleAudioVolume>> {
        let own = self.sessions.iter().filter(|s| s.owner == *owner);
        // SAFETY: a call on a live object of this thread.
        let states = own.map(|s| (s, unsafe { s.control.GetState() }));
        let volumes = states
            .filter(|(_, state)| !matches!(state, Ok(state) if *state == AudioSessionStateExpired))
            .map(|(s, state)| state.ok().and(s.volume.clone()));
        volumes
            .collect::<Option<Vec<_>>>()
            .filter(|volumes| !volumes.is_empty())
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
        let mut answered = true;
        let read = |s: &Heard| {
            s.read().unwrap_or_else(|_| {
                answered = false;
                Some(s.lost())
            })
        };
        let sessions = self.sessions.iter().filter_map(read).collect();
        let output = Output {
            id: self.id.clone(),
            name: self.name.clone(),
            icon: self.icon.clone(),
            default: self.default,
            volume,
            muted: muted.as_bool(),
            sessions,
            whole: self.whole,
        };
        Ok((output, answered))
    }
}

impl Drop for Listened {
    fn drop(&mut self) {
        self.sessions.clear();
        // SAFETY: registered in `new`, or not, which is an error that means nothing here.
        let _ = unsafe { self.volume.UnregisterControlChangeNotify(&self.ears.volume) };
    }
}

impl Heard {
    /// None once it is over.
    fn read(&self) -> Result<Option<Session>> {
        self.playing.set(false);
        // SAFETY: calls on live objects of this thread.
        unsafe {
            let state = self.control.GetState()?;
            self.playing.set(state == AudioSessionStateActive);
            if state == AudioSessionStateExpired {
                return Ok(None);
            }
            let volume = self.volume.as_ref().ok_or(E_FAIL)?;
            Ok(Some(Session {
                owner: self.owner.clone(),
                name: self.name.clone(),
                icon: self.icon.clone(),
                volume: volume.GetMasterVolume()?,
                muted: volume.GetMute()?.as_bool(),
                playing: state == AudioSessionStateActive,
                known: true,
            }))
        }
    }

    /// The highest it went a moment ago, before its volume; None while it does not play or is muted.
    fn peak(&self) -> Option<f32> {
        let (meter, volume) = (self.meter.as_ref()?, self.volume.as_ref()?);
        if !self.playing.get() {
            return None;
        }
        // SAFETY: calls on live objects of this thread.
        unsafe {
            let peak = meter.GetPeakValue().ok().filter(|p| *p > 0.0)?;
            if volume.GetMute().ok()?.as_bool() {
                return None;
            }
            Some(peak)
        }
    }

    fn set_to(&self) -> Option<f32> {
        // SAFETY: a call on a live object of this thread.
        unsafe { self.volume.as_ref()?.GetMasterVolume().ok() }
    }

    /// In place of what could not be read.
    fn lost(&self) -> Session {
        Session {
            owner: self.owner.clone(),
            name: self.name.clone(),
            icon: self.icon.clone(),
            volume: 0.0,
            muted: false,
            playing: false,
            known: false,
        }
    }
}

/// How loud each program with a peak is, from 0 to 1 of what the loudest of its sessions is set to: that is where its slider
/// is. `sessions` have an owner and their peak, and `set` says a session's volume. It is asked once for each, so that one that
/// is changed meanwhile is the same above and below the line.
fn parts<O: PartialEq + Copy>(
    sessions: &[(O, Option<f32>)],
    mut set: impl FnMut(usize) -> Option<f32>,
) -> Vec<(O, f32)> {
    let mut parts: Vec<(O, f32)> = Vec::new();
    for (owner, _) in sessions.iter().filter(|(_, peak)| peak.is_some()) {
        if parts.iter().any(|(o, _)| o == owner) {
            continue;
        }
        let (mut most, mut loud) = (0.0_f32, 0.0_f32);
        for (n, (_, peak)) in sessions.iter().enumerate().filter(|(_, s)| s.0 == *owner) {
            let Some(at) = set(n) else { continue };
            most = most.max(at);
            loud = loud.max(peak.unwrap_or(0.0) * at);
        }
        parts.push((*owner, if most > 0.0 { loud / most } else { 0.0 }));
    }
    parts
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
        let (bell, rung) = channel();
        CoreAudio {
            ear: Ears::new(marks.clone()),
            watches: Vec::new(),
            came: Vec::new(),
            bell,
            rung,
            marks,
            outputs: Vec::new(),
            devices: None,
            owners: HashMap::new(),
        }
    }

    /// Takes in the sessions that Windows told of.
    fn gather(&mut self) {
        for kept in self.rung.try_iter().map(Kept::new) {
            // The old watch and the new one may both tell of it.
            let same = |k: &Kept| k.instance.is_some() && k.instance == kept.instance;
            if !self.came.iter().any(same) {
                self.came.push(kept);
            }
        }
    }

    fn listen(&mut self) -> Result<Listing> {
        self.outputs.clear();
        // First, for it is to be done however the rest goes: else those of a device that gives no answer add up.
        self.gather();
        self.came.retain_mut(|k| {
            k.ask();
            !is_over(&k.session)
        });
        let devices = match &mut self.devices {
            Some(devices) => devices,
            none => none.insert(Devices::new(&self.ear)?),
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
            again: !told,
        };
        let mut ids = Vec::new();
        // SAFETY: as above.
        for i in 0..unsafe { all.GetCount()? } {
            let device = unsafe { all.Item(i).and_then(|d| Ok((text(d.GetId()?), d))) };
            ids.push(device.as_ref().ok().map(|(id, _)| id.clone()));
            let listened = device.and_then(|(id, device)| {
                let watch = Watch::new(&device, &id, &self.bell, &self.marks);
                let mut listened = Listened::new(&device, id, default, &self.ear)?;
                let listed = watch
                    .as_ref()
                    .map_err(Clone::clone)
                    .and_then(Watch::sessions);
                self.gather();
                let counted = listed.is_ok();
                let device = listened.id.clone();
                let owners = &mut self.owners;
                let (there, all) = listened.hear(listed, &self.came, |session, id| {
                    if let Some(owned) = owners.get(id) {
                        return Some(owned.whose.clone());
                    }
                    let whose = Whose::of(session, id)?;
                    let owned = Owned {
                        device: device.clone(),
                        session: session.cast().ok()?,
                        whose: whose.clone(),
                    };
                    owners.insert(id.into(), owned);
                    Some(whose)
                });
                forget(owners, &device, &there, all);
                listened.heard &= watch.is_ok_and(|w| relieve(&mut self.watches, w, counted));
                Ok((listened.read()?, listened))
            });
            match listened {
                Ok(((output, answered), listened)) => {
                    found.again |= !answered || !listened.whole || !listened.heard;
                    self.outputs.push(listened);
                    found.outputs.push(output);
                }
                // One that gives no answer now is left out, and looked for again.
                Err(_) => found.whole = false,
            }
        }
        // Those of a device that is gone.
        if let Some(ids) = ids.into_iter().collect::<Option<Vec<_>>>() {
            self.watches.retain(|w| ids.contains(&w.device));
            self.came.retain(|k| ids.contains(&k.device));
            self.owners.retain(|_, o| ids.contains(&o.device));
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
        let (outputs, answered): (Vec<_>, Vec<_>) =
            read.collect::<Option<Vec<_>>>()?.into_iter().unzip();
        Some(Listing {
            outputs,
            whole: true,
            again: answered.contains(&false),
        })
    }

    fn peaks(&self) -> Vec<(Key, f32)> {
        let mut peaks = Vec::new();
        for output in &self.outputs {
            if !output.sessions.iter().any(|s| s.playing.get()) {
                continue;
            }
            let key = |owner| Key {
                output: output.id.clone(),
                owner,
            };
            // SAFETY: a call on a live object of this thread.
            let all = output.meter.as_ref();
            let all = all.and_then(|m| unsafe { m.GetPeakValue() }.ok());
            peaks.extend(all.map(|peak| (key(None), peak)));
            let sessions = output.sessions.iter().map(|s| (&s.owner, s.peak()));
            let sessions: Vec<_> = sessions.collect();
            let parts = parts(&sessions, |n| output.sessions[n].set_to());
            peaks.extend(
                parts
                    .into_iter()
                    .map(|(o, part)| (key(Some(o.clone())), part)),
            );
        }
        peaks
    }

    fn set(&mut self, key: &Key, volume: f32) -> bool {
        let Some(output) = self.outputs.iter().find(|o| o.id == key.output) else {
            return false;
        };
        let Some(owner) = &key.owner else {
            // SAFETY: a call on a live object of this thread. The context is not looked at by anyone and may be null.
            let set = unsafe {
                output
                    .volume
                    .SetMasterVolumeLevelScalar(volume, std::ptr::null())
            };
            return set.is_ok();
        };
        // SAFETY: as above.
        let get = |v: &ISimpleAudioVolume| unsafe { v.GetMasterVolume() };
        let set = |v: &ISimpleAudioVolume, to| unsafe { v.SetMasterVolume(to, std::ptr::null()) };
        let same = |a: f32, b: f32| (a - b).abs() < 1e-4;
        all_or_none(output.volumes(owner), volume, get, set, same)
    }

    fn at(&self, key: &Key) -> Option<(f32, f32)> {
        let output = self.outputs.iter().find(|o| o.id == key.output)?;
        let Some(owner) = &key.owner else {
            // SAFETY: a call on a live object of this thread.
            let at = unsafe { output.volume.GetMasterVolumeLevelScalar() }.ok()?;
            return Some((at, at));
        };
        // SAFETY: as above.
        let all = output.volumes(owner)?;
        let all = all.iter().map(|v| unsafe { v.GetMasterVolume() }.ok());
        let all = all.map(|v| v.map(|v| (v, v)));
        let both = |a: (f32, f32), b: (f32, f32)| (a.0.min(b.0), a.1.max(b.1));
        all.collect::<Option<Vec<_>>>()?.into_iter().reduce(both)
    }

    fn mute(&mut self, key: &Key, muted: bool) -> bool {
        let Some(output) = self.outputs.iter().find(|o| o.id == key.output) else {
            return false;
        };
        let Some(owner) = &key.owner else {
            // SAFETY: as in `set`.
            return unsafe { output.volume.SetMute(muted, std::ptr::null()) }.is_ok();
        };
        // SAFETY: as in `set`.
        let get = |v: &ISimpleAudioVolume| unsafe { v.GetMute() }.map(|m| m.as_bool());
        let set = |v: &ISimpleAudioVolume, to| unsafe { v.SetMute(to, std::ptr::null()) };
        all_or_none(output.volumes(owner), muted, get, set, |a, b| a == b)
    }
}

/// Sets each to `to`. When one does not take it, those before are set back, and it is false: a part of a program would
/// look as if it were done. One that another program changed since is left as that wants it.
fn all_or_none<V, T: Copy>(
    volumes: Option<Vec<V>>,
    to: T,
    get: impl Fn(&V) -> Result<T>,
    set: impl Fn(&V, T) -> Result<()>,
    same: impl Fn(T, T) -> bool,
) -> bool {
    let Some(volumes) = volumes else {
        return false;
    };
    let mut before = Vec::new();
    for volume in &volumes {
        match get(volume).and_then(|was| set(volume, to).map(|()| was)) {
            Ok(was) => before.push((volume, was)),
            Err(_) => {
                // The last first: one that is there twice gets what it had at first.
                for (volume, was) in before.into_iter().rev() {
                    if get(volume).is_ok_and(|now| same(now, to)) {
                        let _ = set(volume, was);
                    }
                }
                return false;
            }
        }
    }
    true
}

/// Whose a `session` on `device` is.
struct Owned {
    device: String,
    session: IAudioSessionControl,
    whose: Whose,
}

/// Forgets the sessions on `device` that are gone: not among those `there`, and either those are `all` or it is over. One
/// that is not would be looked up anew, when its process number may be another's.
fn forget(owners: &mut HashMap<String, Owned>, device: &str, there: &HashSet<String>, all: bool) {
    owners.retain(|id, owned| {
        owned.device != device || there.contains(id) || !(all || is_over(&owned.session))
    });
}

/// Whose a session is, what its file says of the program's name, and its picture. None changes while the session lives.
#[derive(Clone)]
struct Whose {
    owner: Owner,
    icon: Icon,
    described: Option<String>,
    file: Option<String>,
}

impl Whose {
    /// `instance` is Windows' identifier of this very session. None when Windows may tell it if it is asked again.
    fn of(session: &IAudioSessionControl2, instance: &str) -> Option<Whose> {
        let nameless = |owner, icon| {
            Some(Whose {
                owner,
                icon,
                described: None,
                file: None,
            })
        };
        // SAFETY: calls on a live object of this thread; `text` frees what it is given.
        unsafe {
            // An error tells neither.
            let system = session.IsSystemSoundsSession();
            if system == S_OK {
                return nameless(Owner::System, Icon::system());
            }
            system.ok().ok()?;
            let program = maker(session).and_then(|(process, sure)| program_of(process, sure));
            let Some(Running { path, app }) = program.ok()? else {
                let id = text(session.GetSessionIdentifier().ok()?);
                let id = if id.is_empty() { instance.into() } else { id };
                return nameless(Owner::Unknown(id), Icon::none());
            };
            let file = Path::new(&path).file_stem();
            Some(Whose {
                owner: Owner::Program(file_of(&path).ok()?),
                icon: match app {
                    Some(app) => Icon::Shell(format!(r"shell:AppsFolder\{app}")),
                    None if is_local(&path) => Icon::Shell(path.clone()),
                    None => Icon::none(),
                },
                described: description(&path),
                file: file.map(|f| f.to_string_lossy().into_owned()),
            })
        }
    }

    /// And whether it is that for sure. The session's own name may change at any time.
    fn name(&self, session: &IAudioSessionControl2) -> (String, bool) {
        // SAFETY: as in `of`.
        self.name_or(|| unsafe { session.GetDisplayName().map(|n| text(n)) })
    }

    /// The same, with what the session is `called`.
    fn name_or(&self, called: impl FnOnce() -> Result<String>) -> (String, bool) {
        // The panel has its own name for it.
        if self.owner == Owner::System {
            return (String::new(), true);
        }
        if let Some(described) = &self.described {
            return (described.clone(), true);
        }
        let called = called();
        let told = called.is_ok();
        // A resource's address, not a name, when it begins with `@`.
        let named = |n: &String| !n.trim().is_empty() && !n.starts_with('@');
        let called = called.ok().filter(named);
        let name = called.or_else(|| self.file.clone()).unwrap_or_default();
        (name, told)
    }
}

/// The process that made a session, and whether it is that for sure. It is not when the session may be of several, as every
/// one of Media Foundation's is: the one that made it may have ended long ago and its number may be another's.
fn maker(session: &IAudioSessionControl2) -> Result<(u32, bool)> {
    let mut process = 0;
    // The method by its table: the wrapper does not tell one success from the other.
    // SAFETY: a call on a live object of this thread, with room for what it writes.
    let told = unsafe {
        let get = Interface::vtable(session).GetProcessId;
        get(session.as_raw(), &mut process)
    };
    told.ok()?;
    Ok((process, told != NO_SINGLE_PROCESS))
}

/// What tells a file from any other. Not its path: that is spelled as the program was started, and folders may tell capital
/// letters from small ones. The path all the same for a file that is not on this computer or may not be asked.
fn file_of(path: &str) -> Result<String> {
    if !is_local(path) {
        return Ok(path.into());
    }
    let file = std::fs::OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES.0)
        .open(path);
    let file = match file {
        Ok(file) => file,
        Err(e) => {
            return match e.kind() {
                ErrorKind::NotFound | ErrorKind::PermissionDenied => Ok(path.into()),
                _ => Err(e.into()),
            }
        }
    };
    let mut id = FILE_ID_INFO::default();
    // SAFETY: the handle is open through the call, and `id` is what this question is answered with.
    let told = unsafe {
        GetFileInformationByHandleEx(
            HANDLE(file.as_raw_handle()),
            FileIdInfo,
            (&raw mut id).cast(),
            size_of::<FILE_ID_INFO>() as u32,
        )
    };
    match told {
        Ok(()) => {
            let file = u128::from_le_bytes(id.FileId.Identifier);
            Ok(format!("{:x}:{file:x}", id.VolumeSerialNumber))
        }
        Err(e) if has_no_ids(&e) => Ok(path.into()),
        // Else the same file would be two, once by its path and once by its number.
        Err(e) => Err(e),
    }
}

/// Whether a file system said so when it was asked for a file's number.
fn has_no_ids(e: &windows_core::Error) -> bool {
    [
        ERROR_INVALID_PARAMETER,
        ERROR_INVALID_FUNCTION,
        ERROR_NOT_SUPPORTED,
    ]
    .iter()
    .any(|no| no.to_hresult() == e.code())
}

struct Running {
    path: String,
    /// What Windows calls the app, when it came in a package: its program's own picture may be another then, or none.
    app: Option<String>,
}

/// A running program. None for one that this may not ask, and for one that is no more. When it is not `sure` that the number
/// is still that of who made a session, none either for one that cannot have made any. One that can and was given the number
/// after the maker ended is taken for it: Windows tells nothing more of the maker, and keeps neither it nor its number. That
/// takes a session that a third program still plays in; Media Foundation's have a name of their own each, and end with it.
fn program_of(process: u32, sure: bool) -> Result<Option<Running>> {
    if process == 0 {
        return Ok(None);
    }
    let mut path = vec![0u16; 32_768];
    let mut length = path.len() as u32;
    let rights = if sure {
        PROCESS_QUERY_LIMITED_INFORMATION
    } else {
        PROCESS_QUERY_INFORMATION | PROCESS_VM_READ
    };
    // SAFETY: the buffer is as long as said and lives through the call; the handle is closed here, once.
    let (app, plays) = unsafe {
        let handle = match OpenProcess(rights, false, process) {
            Ok(handle) => handle,
            Err(e) => {
                let never = [ERROR_ACCESS_DENIED, ERROR_INVALID_PARAMETER];
                let never = never.iter().any(|n| n.to_hresult() == e.code());
                return if never { Ok(None) } else { Err(e) };
            }
        };
        let named = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &mut length,
        );
        let app = app_of(handle);
        let plays = if sure { Ok(true) } else { has_audio(handle) };
        let _ = CloseHandle(handle);
        match named {
            // It is over, or it is the system's own.
            Err(e) if e.code() == ERROR_GEN_FAILURE.to_hresult() => return Ok(None),
            named => named?,
        }
        (app, plays?)
    };
    if !plays {
        return Ok(None);
    }
    let path = path.get(..length as usize).unwrap_or_default();
    let path = String::from_utf16_lossy(path);
    Ok(Some(Running { path, app }))
}

/// Whether the library that every program makes its sessions with is in a process. An error while its list of libraries
/// changes, and when it ends.
///
/// # Safety
///
/// `process` is the handle of a process that may be asked for its information and read.
unsafe fn has_audio(process: HANDLE) -> Result<bool> {
    let mut modules = vec![HMODULE::default(); 256];
    loop {
        let room = size_of_val(&modules[..]) as u32;
        let mut needed = 0;
        // SAFETY: by the condition above; the buffer is as long as said and lives through the call.
        unsafe {
            EnumProcessModulesEx(
                process,
                modules.as_mut_ptr(),
                room,
                &mut needed,
                LIST_MODULES_ALL,
            )?;
        }
        let count = needed as usize / size_of::<HMODULE>();
        if count <= modules.len() {
            modules.truncate(count);
            break;
        }
        modules.resize(count + 32, HMODULE::default());
    }
    Ok(modules.into_iter().any(|module| {
        let mut name = [0u16; 32];
        // SAFETY: as above. A module that is gone by now has no name.
        let length = unsafe { K32GetModuleBaseNameW(process, Some(module), &mut name) };
        let name = name.get(..length as usize).unwrap_or_default();
        String::from_utf16_lossy(name).eq_ignore_ascii_case("audioses.dll")
    }))
}

/// None for a program that came in no package.
///
/// # Safety
///
/// `process` is the handle of a process that may be asked for its name.
unsafe fn app_of(process: HANDLE) -> Option<String> {
    let mut app = [0u16; APPLICATION_USER_MODEL_ID_MAX_LENGTH as usize];
    let mut length = app.len() as u32;
    // SAFETY: by the condition above; the buffer is as long as said and lives through the call.
    let told =
        unsafe { GetApplicationUserModelId(process, &mut length, Some(PWSTR(app.as_mut_ptr()))) };
    // With the zero at its end.
    let app = app.get(..(length as usize).checked_sub(1)?)?;
    (told == ERROR_SUCCESS).then(|| String::from_utf16_lossy(app))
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

/// Where Windows has the picture of a device. None when it says nothing, or not of this computer.
fn icon_of(device: &IMMDevice) -> Option<String> {
    // SAFETY: calls on live objects of this thread; the value frees itself.
    let place = unsafe {
        let store = device.OpenPropertyStore(STGM_READ).ok()?;
        store.GetValue(&PKEY_DeviceClass_IconPath).ok()?
    };
    let place = expanded(&place.to_string());
    is_local(&place).then_some(place)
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
#[path = "../tests/support/audio.rs"]
mod probe;

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;
    use std::time::Duration;
    use windows::Win32::Media::Audio::{
        IAudioClient, IAudioRenderClient, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED,
        AUDCLNT_STREAMFLAGS_CROSSPROCESS,
    };

    /// A file of Windows' own: these are on a drive of this computer wherever the tests are run from.
    fn system(name: &str) -> String {
        format!(r"{}\{name}", std::env::var("SystemRoot").unwrap())
    }

    #[test]
    fn each_volume_is_asked_once_and_a_part_is_never_over_one() {
        let sessions = [
            ("music", Some(0.5)),
            ("game", None),
            ("music", Some(0.4)),
            ("music", None),
            ("call", Some(0.8)),
        ];
        let mut asked = [0; 5];
        let set = [Some(0.25), Some(1.0), Some(0.5), Some(0.5), Some(0.0)];
        let parts = parts(&sessions, |n| {
            asked[n] += 1;
            set[n]
        });
        // The quieter of the two is louder where it comes out.
        assert_eq!(parts, [("music", 0.4), ("call", 0.0)]);
        assert_eq!(asked, [1, 0, 1, 1, 1], "nothing of what is not heard");
        // One whose volume falls from 1 between two looks is as loud as it is, whatever it was before.
        let mut falls = [1.0, 0.25].into_iter();
        let one = super::parts(&[((), Some(0.5))], |_| falls.next());
        assert_eq!(one, [((), 0.5)]);
    }

    #[test]
    fn only_files_on_this_computer_are_read() {
        assert!(is_local(&system(r"System32\kernel32.dll")));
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
    fn what_one_session_does_not_take_is_undone_for_the_others() {
        use std::cell::Cell;
        let get = |v: &(Cell<i32>, bool)| Ok(v.0.get());
        let set = |v: &(Cell<i32>, bool), to| {
            if v.1 {
                v.0.set(to);
            }
            v.1.then_some(()).ok_or(E_FAIL.into())
        };
        let same = |a, b| a == b;
        let volumes = |takes: [bool; 3]| [1, 2, 3].map(|n| (Cell::new(n), takes[n as usize - 1]));
        for (takes, done, then) in [
            ([true, true, true], true, [9, 9, 9]),
            ([true, true, false], false, [1, 2, 3]),
            ([false, true, true], false, [1, 2, 3]),
        ] {
            let volumes = volumes(takes);
            let all = volumes.iter().collect();
            let (get, set) = (|v: &&_| get(v), |v: &&_, to| set(v, to));
            assert_eq!(all_or_none(Some(all), 9, get, set, same), done);
            assert_eq!(volumes.map(|v| v.0.get()), then);
        }
        // Another program changed the first one before the last did not take it.
        let [one, two, last] = volumes([true, true, false]);
        let all = vec![&one, &two, &last];
        let by_another = |v: &&(Cell<i32>, bool), to| {
            if !v.1 {
                one.0.set(5);
            }
            set(v, to)
        };
        assert!(!all_or_none(Some(all), 9, |v| get(v), by_another, same));
        assert_eq!((one.0.get(), two.0.get()), (5, 2));
        // One is there twice, before the one that does not take it.
        let [one, two, _] = volumes([true, false, true]);
        let all = vec![&one, &one, &two];
        assert!(!all_or_none(
            Some(all),
            9,
            |v| get(v),
            |v, to| set(v, to),
            same
        ));
        assert_eq!((one.0.get(), two.0.get()), (1, 2));
        let (get, set) = (|_: &()| Ok(1), |_: &(), _| Ok(()));
        assert!(!all_or_none(None, 9, get, set, same));
    }

    #[test]
    fn a_name_that_was_not_told_is_asked_for_again() {
        let whose = |described: Option<&str>| Whose {
            owner: Owner::Program("app".into()),
            icon: Icon::none(),
            described: described.map(String::from),
            file: Some("app".into()),
        };
        let name = |told: Result<&str>| whose(None).name_or(|| told.map(String::from));
        assert_eq!(name(Ok("App")), ("App".into(), true));
        for none in ["", " ", "@%SystemRoot%,-1"] {
            assert_eq!(name(Ok(none)), ("app".into(), true));
        }
        assert_eq!(name(Err(E_FAIL.into())), ("app".into(), false));
        // Not even asked for when its file says it.
        let described = whose(Some("The App")).name_or(|| panic!());
        assert_eq!(described, ("The App".into(), true));
        let system = Whose {
            owner: Owner::System,
            ..whose(None)
        };
        assert_eq!(system.name_or(|| panic!()), (String::new(), true));
    }

    #[test]
    fn a_file_is_the_same_however_it_is_spelled() {
        let file = file_of(&system(r"System32\kernel32.dll")).unwrap();
        let same = file_of(&system(r"System32\.\kernel32.dll")).unwrap();
        assert_eq!(same, file);
        assert_ne!(file_of(&system("explorer.exe")).unwrap(), file);
        // Only what says that there are no numbers is an answer.
        assert!(has_no_ids(&ERROR_INVALID_PARAMETER.to_hresult().into()));
        assert!(!has_no_ids(&ERROR_ACCESS_DENIED.to_hresult().into()));
        // Not looked at, or not there.
        for path in [r"\\server\Share\App.exe", r"C:\no\such\App.exe"] {
            assert_eq!(file_of(path).unwrap(), path);
        }
    }

    #[test]
    fn a_program_has_a_path_and_a_name() {
        let path = program_of(std::process::id(), true).unwrap().unwrap().path;
        assert!(path.ends_with(".exe"), "{path}");
        // The test program came in no package.
        assert!(program_of(std::process::id(), true)
            .unwrap()
            .unwrap()
            .app
            .is_none());
        // None, the system's own, and one that is not: numbers are multiples of four.
        for process in [0, 4, 7] {
            let told = program_of(process, true).unwrap();
            assert!(told.is_none_or(|p| process == 4 && !p.path.is_empty()));
        }
        // One that is over and still known to Windows, for as long as someone holds it.
        let mut over = std::process::Command::new(system(r"System32\where.exe"))
            .arg("/?")
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        over.wait().unwrap();
        assert!(program_of(over.id(), true).unwrap().is_none());
        assert!(description(&system("explorer.exe")).is_some_and(|n| !n.is_empty()));
        // A test program has no version information.
        assert_eq!(
            (description(&path), description(r"C:\no\such.exe")),
            (None, None)
        );
    }

    #[test]
    fn listing_and_letting_go_twice_is_fine_with_or_without_a_device() {
        let (to, orders) = channel();
        let _com = Com::enter(COINIT_MULTITHREADED);
        let marks = Arc::new(Marks::new(to));
        for _ in 0..2 {
            let mut audio = CoreAudio::new(marks.clone());
            // Devices may come and go meanwhile.
            let listings = [audio.list(), audio.list()];
            assert!(
                listings.iter().any(Option::is_some) || !probe::available(),
                "Windows answered, but both listings failed"
            );
            for listing in listings.into_iter().flatten() {
                let outputs = &listing.outputs;
                assert!(outputs.iter().filter(|o| o.default).count() <= 1);
                assert!(outputs
                    .iter()
                    .all(|o| !o.id.is_empty() && (0.0..=1.0).contains(&o.volume)));
            }
        }
        drop(orders);
    }

    /// A session of this program's own that plays silence for as long as this lives.
    fn play() -> (IAudioClient, IAudioRenderClient) {
        play_as(0, None)
    }

    fn play_as(how: u32, session: Option<*const GUID>) -> (IAudioClient, IAudioRenderClient) {
        // SAFETY: as Windows documents them; the format is freed with the process.
        unsafe {
            let all: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).unwrap();
            let device = all.GetDefaultAudioEndpoint(eRender, eMultimedia).unwrap();
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None).unwrap();
            let format = client.GetMixFormat().unwrap();
            client
                .Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    how,
                    20_000_000,
                    0,
                    format,
                    session,
                )
                .unwrap();
            let render: IAudioRenderClient = client.GetService().unwrap();
            let frames = client.GetBufferSize().unwrap();
            render.GetBuffer(frames).unwrap();
            render
                .ReleaseBuffer(frames, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)
                .unwrap();
            client.Start().unwrap();
            (client, render)
        }
    }

    /// What another program may play in too, as every session of Media Foundation's is. Plays silence. For the end of the
    /// test below, which counts the sessions of this program.
    fn a_session_that_may_be_of_several_is_of_who_made_it() {
        let own = GUID::from_u128(0x2d0c_57b1_6f0e_4c39_9c1b_58d3_1f7a_e642);
        let (client, _render) = play_as(AUDCLNT_STREAMFLAGS_CROSSPROCESS, Some(&own));
        // SAFETY: a call on a live object of this thread.
        let session: IAudioSessionControl = unsafe { client.GetService() }.unwrap();
        let session: IAudioSessionControl2 = session.cast().unwrap();
        assert_eq!(maker(&session).unwrap(), (std::process::id(), false));
        let path = program_of(std::process::id(), true).unwrap().unwrap().path;
        let whose = Whose::of(&session, "").unwrap();
        assert_eq!(whose.owner, Owner::Program(file_of(&path).unwrap()));
        assert!(!whose.name(&session).0.is_empty());
    }

    /// Its number may have been given to it after the one that made the session ended.
    #[test]
    fn a_program_without_sound_made_no_session() {
        let mut other = std::process::Command::new(system(r"System32\cmd.exe"))
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        // Once it says something its libraries are there.
        let mut one = [0];
        let out = other.stdout.as_mut().unwrap();
        std::io::Read::read_exact(out, &mut one).unwrap();
        assert!(program_of(other.id(), true).unwrap().is_some());
        assert!(program_of(other.id(), false).unwrap().is_none());
        drop(other.stdin.take());
        let _ = other.wait_with_output();
    }

    /// Plays a tone of its own, soft and at a volume that makes it far too soft to be heard, for a second.
    #[test]
    #[ignore = "needs a playback device"]
    fn a_meter_is_before_the_volume_of_its_session() {
        use windows::Win32::Media::Audio::WAVEFORMATEX;
        let _com = Com::enter(COINIT_MULTITHREADED);
        // SAFETY: as Windows documents them; the format is freed with the process.
        unsafe {
            let all: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).unwrap();
            let device = all.GetDefaultAudioEndpoint(eRender, eMultimedia).unwrap();
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None).unwrap();
            let format: *mut WAVEFORMATEX = client.GetMixFormat().unwrap();
            // A session of its own, whose volume is not the one Windows remembers for others.
            let own = GUID::from_u128(0x6b1f_9d1e_9d0c_4a55_8f13_0a51_77d2_10c4);
            client
                .Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    0,
                    10_000_000,
                    0,
                    format,
                    Some(&own),
                )
                .unwrap();
            let volume: ISimpleAudioVolume = client.GetService().unwrap();
            volume.SetMasterVolume(0.01, std::ptr::null()).unwrap();
            assert!(volume.GetMasterVolume().unwrap() < 0.011);
            let (channels, bits) = ((*format).nChannels, (*format).wBitsPerSample);
            assert_eq!(bits, 32, "the mixer works with floats");
            let render: IAudioRenderClient = client.GetService().unwrap();
            let frames = client.GetBufferSize().unwrap();
            let into = render.GetBuffer(frames).unwrap().cast::<f32>();
            for k in 0..frames as usize * usize::from(channels) {
                let turn = (k / usize::from(channels)) as f32 * 0.05;
                into.add(k).write_unaligned(turn.sin() * 0.02);
            }
            render.ReleaseBuffer(frames, 0).unwrap();
            client.Start().unwrap();
            let control: IAudioSessionControl = client.GetService().unwrap();
            let meter: IAudioMeterInformation = control.cast().unwrap();
            let end: IAudioMeterInformation = device.Activate(CLSCTX_ALL, None).unwrap();
            let master: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None).unwrap();
            let (mut most, mut out) = (0.0_f32, 0.0_f32);
            for _ in 0..8 {
                std::thread::sleep(Duration::from_millis(100));
                most = most.max(meter.GetPeakValue().unwrap());
                out = out.max(end.GetPeakValue().unwrap());
            }
            let _ = client.Stop();
            volume.SetMasterVolume(1.0, std::ptr::null()).unwrap();
            let master = master.GetMasterVolumeLevelScalar().unwrap();
            println!("session {most}, device {out}, whose volume is {master}");
            assert!((most - 0.02).abs() < 0.005, "{most}");
        }
    }

    const OTHER: &str = "FT_VOLUME_TEST_PLAYS";

    /// Not a test but for the one below, which starts it: it plays until its input ends.
    #[test]
    #[ignore = "does nothing by itself"]
    fn another_program_that_plays() {
        if std::env::var_os(OTHER).is_some() {
            let _com = Com::enter(COINIT_MULTITHREADED);
            let _playing = play();
            let _ = std::io::stdin().read_line(&mut String::new());
        }
    }

    /// Plays silence, and changes the volume of that alone: the session of the very program this test runs in.
    #[test]
    #[ignore = "needs a playback device"]
    fn what_is_set_is_heard_and_read_back() {
        let _com = Com::enter(COINIT_MULTITHREADED);
        let playing = play();
        let path = program_of(std::process::id(), true).unwrap().unwrap().path;
        let me = Owner::Program(file_of(&path).unwrap());
        let (to, orders) = channel();
        let marks = Arc::new(Marks::new(to));
        let mut audio = CoreAudio::new(marks.clone());
        let listing = audio.list().unwrap();
        let output = listing.outputs.iter().find(|o| o.default).unwrap();
        assert!(output.whole);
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
        // Windows remembers both from the last time, and tells of no change where there is none.
        let old = own(&audio.read().unwrap().outputs);
        let mut last = old.volume;
        for volume in [0.37, 0.0, 0.73, 1.0] {
            assert!(audio.set(&key, volume));
            if (volume - last).abs() > 1e-3 {
                heard("a volume");
            }
            last = volume;
            let now = own(&audio.read().unwrap().outputs);
            assert!((now.volume - volume).abs() < 1e-4);
            let (least, most) = audio.at(&key).unwrap();
            assert!((least - volume).abs() < 1e-4 && (most - volume).abs() < 1e-4);
        }
        for muted in [!old.muted, old.muted] {
            assert!(audio.mute(&key, muted));
            heard("a mute");
            assert_eq!(own(&audio.read().unwrap().outputs).muted, muted);
        }
        // Listed again it is the same program, and there is nothing at a device that is not there.
        assert!(own(&audio.list().unwrap().outputs).playing);
        let nowhere = Key {
            output: "?".into(),
            owner: None,
        };
        assert!(!audio.set(&nowhere, 0.01));
        assert!(audio.at(&nowhere).is_none());
        assert!(audio
            .at(&Key {
                output: key.output.clone(),
                owner: None
            })
            .is_some_and(|(a, b)| a == b && (0.0..=1.0).contains(&a)));
        // The same program is started again: another session comes. It is kept, and is there once, or alone when Windows
        // does not list it.
        let mine = |sessions: &[Heard]| sessions.iter().filter(|s| s.owner == me).count();
        let there = |audio: &CoreAudio| {
            let output = audio.outputs.iter().find(|o| o.id == key.output);
            mine(&output.unwrap().sessions)
        };
        let is_own = |k: &Kept| {
            let whose = k.control.as_ref().and_then(|c| Whose::of(c, ""));
            whose.is_some_and(|w| w.owner == me)
        };
        let own_came = |audio: &CoreAudio| audio.came.iter().filter(|k| is_own(k)).count();
        assert_eq!((there(&audio), own_came(&audio)), (1, 0));
        let mut other = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["another_program_that_plays", "--include-ignored"])
            .env(OTHER, "1")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let until = |audio: &mut CoreAudio, what: &str, is: &dyn Fn(&CoreAudio) -> bool| {
            for _ in 0..30 {
                std::thread::sleep(Duration::from_millis(100));
                audio.list().unwrap();
                if is(audio) {
                    return;
                }
            }
            panic!("not in three seconds: {what}");
        };
        until(&mut audio, "it came", &|a| {
            own_came(a) == 1 && there(a) == 2
        });
        let CoreAudio { outputs, came, .. } = &mut audio;
        let output = outputs.iter_mut().find(|o| o.id == key.output).unwrap();
        output.sessions.clear();
        let ids = output.hear(Ok(Vec::new()), came, Whose::of);
        assert_eq!((mine(&output.sessions), output.whole), (1, true));
        // Whose it is may stay unknown: it is there all the same, and the others are known to be gone.
        output.sessions.clear();
        assert!(ids.1);
        assert_eq!(output.hear(Ok(Vec::new()), came, |_, _| None), ids);
        assert_eq!((output.sessions.len(), output.whole), (0, false));
        // Not so when Windows did not list them.
        assert!(!output.hear(Err(E_FAIL.into()), came, Whose::of).1);
        // A watch that did not count the sessions tells of none: the old one stays until one did.
        let device = audio.devices.as_ref().unwrap();
        // SAFETY: a call on a live object of this thread.
        let device = unsafe { device.all.GetDefaultAudioEndpoint(eRender, eMultimedia) }.unwrap();
        let watches = &mut audio.watches;
        let old = watches.iter().find(|w| w.device == key.output).unwrap();
        let old = old.manager.clone();
        for counted in [false, true] {
            let new = Watch::new(&device, &key.output, &audio.bell, &audio.marks).unwrap();
            assert!(new.sessions().is_ok());
            assert_eq!(relieve(watches, new, counted), counted);
            let mut now = watches.iter().filter(|w| w.device == key.output);
            assert_eq!(now.next().unwrap().manager == old, !counted);
            assert!(now.next().is_none());
        }
        let looked_up = |audio: &CoreAudio| {
            let owners = audio.owners.values();
            owners.filter(|o| o.whose.owner == me).count()
        };
        assert_eq!(looked_up(&audio), 2);
        let others = audio.came.iter().position(is_own).unwrap();
        drop(other.stdin.take());
        assert!(other.wait().unwrap().success());
        // Only that one is left among those listed. Once it is over there is nothing to set.
        let over = (0..30).any(|_| {
            std::thread::sleep(Duration::from_millis(100));
            is_over(&audio.came[others].session)
        });
        assert!(over);
        assert!(!audio.set(&key, 0.5));
        // It is forgotten though never all are told of. The one that lives is not.
        forget(&mut audio.owners, "?", &HashSet::new(), true);
        assert_eq!(looked_up(&audio), 2);
        forget(&mut audio.owners, &key.output, &HashSet::new(), false);
        assert_eq!(looked_up(&audio), 1);
        until(&mut audio, "it is over", &|a| {
            own_came(a) == 0 && looked_up(a) == 1
        });
        let output = audio.outputs.iter().find(|o| o.id == key.output);
        let output = output.unwrap();
        assert_eq!(output.volumes(&me).map(|v| v.len()), Some(1));
        assert!(output.volumes(&Owner::Unknown("?".into())).is_none());
        drop(playing);
        // Then nothing happens, but for what other programs do.
        std::thread::sleep(Duration::from_millis(300));
        marks.take();
        orders.try_iter().for_each(drop);
        std::thread::sleep(Duration::from_secs(2));
        println!("told of in two idle seconds: {}", orders.try_iter().count());
        a_session_that_may_be_of_several_is_of_who_made_it();
    }
}
