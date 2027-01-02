//! What Windows does for [`crate::hub`], on its one thread.

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::marker::PhantomData;
use std::os::windows::ffi::OsStrExt;
use std::sync::mpsc::Sender;

use windows::Win32::Foundation::{
    CloseHandle, FILETIME, HANDLE, LPARAM, PROPERTYKEY, SYSTEMTIME, WPARAM,
};
use windows::Win32::Globalization::{GetLocaleInfoEx, LOCALE_SSHORTTIME};
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
};
use windows::Win32::Media::Audio::{
    eCapture, EDataFlow, ERole, IMMDevice, IMMDeviceEnumerator, IMMNotificationClient,
    IMMNotificationClient_Impl, MMDeviceEnumerator, AUDIO_VOLUME_NOTIFICATION_DATA, DEVICE_STATE,
    DEVICE_STATE_ACTIVE,
};
use windows::Win32::Security::Authentication::Identity::{
    LsaFreeReturnBuffer, LsaGetLogonSessionData,
};
use windows::Win32::Security::{
    GetTokenInformation, TokenStatistics, TOKEN_QUERY, TOKEN_STATISTICS,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_MULTITHREADED,
};
use windows::Win32::System::Power::{
    PowerClearRequest, PowerCreateRequest, PowerRegisterSuspendResumeNotification,
    PowerRequestDisplayRequired, PowerRequestSystemRequired, PowerSetRequest,
    PowerUnregisterSuspendResumeNotification, DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS, HPOWERNOTIFY,
};
use windows::Win32::System::Registry::{
    RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_DWORD, RRF_RT_REG_DWORD,
};
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows::Win32::System::Threading::{
    GetCurrentProcess, OpenProcessToken, POWER_REQUEST_CONTEXT_SIMPLE_STRING, REASON_CONTEXT,
    REASON_CONTEXT_0,
};
use windows::Win32::System::Time::{
    FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime,
};
use windows::Win32::UI::WindowsAndMessaging::{
    SendMessageTimeoutW, DEVICE_NOTIFY_CALLBACK, HWND_BROADCAST, PBT_APMRESUMEAUTOMATIC,
    SMTO_ABORTIFHUNG, WM_SETTINGCHANGE,
};
use windows_core::{implement, w, Result, PCWSTR, PWSTR};

use crate::hub::{Mic, Order, World};
use crate::words::Clock;

const THEMES: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
const APPS: PCWSTR = w!("AppsUseLightTheme");
const TASKBAR: PCWSTR = w!("SystemUsesLightTheme");
/// From 1601 to 1970, and how many of a file's units of time a second has.
const BEFORE_1970: u64 = 11_644_473_600;
const A_SECOND: u64 = 10_000_000;

pub struct Windows {
    to: Sender<Order>,
    awake: Option<Request>,
    /// None while Windows would not tell of it.
    sleep: Option<Sleep>,
    ear: Option<(IMMDeviceEnumerator, IMMNotificationClient)>,
    watched: HashMap<String, (IAudioEndpointVolume, IAudioEndpointVolumeCallback)>,
    // After everything of COM above.
    _com: Com,
}

/// COM on this thread, in the apartment where Windows tells of devices.
struct Com(bool, PhantomData<*const ()>);

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: undoes what `Windows::new` did on this thread. Every object of it is gone: they are dropped before this.
            unsafe { CoUninitialize() };
        }
    }
}

impl Windows {
    /// On the thread it is used on.
    pub fn new(to: Sender<Order>) -> Windows {
        // SAFETY: undone once by the drop where it succeeded.
        let com = Com(
            unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok(),
            PhantomData,
        );
        Windows {
            sleep: None,
            to,
            awake: None,
            ear: None,
            watched: HashMap::new(),
            _com: com,
        }
    }
}

/// Tells when the PC was asleep, for as long as it is there.
struct Sleep(HPOWERNOTIFY);

impl Sleep {
    fn new(to: Sender<Order>) -> Option<Sleep> {
        let to = Box::into_raw(Box::new(to));
        let how = DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS {
            Callback: Some(slept),
            Context: to.cast(),
        };
        let mut sleep = std::ptr::null_mut();
        // SAFETY: Windows copies `how`, and what it points to stays. The drop takes it back.
        let told = unsafe {
            PowerRegisterSuspendResumeNotification(
                DEVICE_NOTIFY_CALLBACK,
                HANDLE((&raw const how).cast_mut().cast()),
                &mut sleep,
            )
        };
        if told.is_err() {
            // SAFETY: made above, and nobody else has it.
            drop(unsafe { Box::from_raw(to) });
            return None;
        }
        // The sender is never freed, as Windows does not say that no call is under way once it is told to stop. There is one for the
        // process.
        Some(Sleep(HPOWERNOTIFY(sleep as _)))
    }
}

impl Drop for Sleep {
    fn drop(&mut self) {
        // SAFETY: registered in `new`.
        let _ = unsafe { PowerUnregisterSuspendResumeNotification(self.0) };
    }
}

/// Windows calls this on a thread of its own, where nothing may wait.
unsafe extern "system" fn slept(to: *const c_void, what: u32, _: *const c_void) -> u32 {
    if what == PBT_APMRESUMEAUTOMATIC {
        // SAFETY: the sender of `Sleep::new`, which is never freed and may be used from every thread.
        let _ = unsafe { &*to.cast::<Sender<Order>>() }.send(Order::Woke);
    }
    0
}

/// What keeps the PC awake for as long as it is there.
struct Request {
    handle: HANDLE,
    screen: bool,
}

impl Request {
    fn new() -> Result<Request> {
        // Shown by `powercfg /requests`, where people look for what keeps their PC awake.
        let mut why: Vec<u16> = std::ffi::OsStr::new("FinalTools Quick Switches: Keep Awake")
            .encode_wide()
            .chain([0])
            .collect();
        let context = REASON_CONTEXT {
            // POWER_REQUEST_CONTEXT_VERSION
            Version: 0,
            Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING,
            Reason: REASON_CONTEXT_0 {
                SimpleReasonString: PWSTR(why.as_mut_ptr()),
            },
        };
        // SAFETY: the text is there until the call is over, and Windows copies it. The drop closes the handle.
        let handle = unsafe { PowerCreateRequest(&context)? };
        let request = Request {
            handle,
            screen: false,
        };
        // SAFETY: a live request.
        unsafe { PowerSetRequest(request.handle, PowerRequestSystemRequired)? };
        Ok(request)
    }

    fn screen(&mut self, on: bool) -> Result<()> {
        if self.screen != on {
            // SAFETY: a live request; each one that is set is cleared once.
            unsafe {
                if on {
                    PowerSetRequest(self.handle, PowerRequestDisplayRequired)?;
                } else {
                    PowerClearRequest(self.handle, PowerRequestDisplayRequired)?;
                }
            }
            self.screen = on;
        }
        Ok(())
    }
}

impl Drop for Request {
    fn drop(&mut self) {
        // SAFETY: made in `new`; what was asked for with it ends with the handle.
        let _ = unsafe { CloseHandle(self.handle) };
    }
}

/// Tells of microphones that come and go. Windows calls this, and the next, on threads of its own, where nothing may wait.
#[implement(IMMNotificationClient)]
struct Ear(Sender<Order>);

/// Tells that this microphone can be heard again.
#[implement(IAudioEndpointVolumeCallback)]
struct Watch(Sender<Order>, String, u32);

impl Ear_Impl {
    fn tell(&self, order: Order) -> Result<()> {
        let _ = self.0.send(order);
        Ok(())
    }

    fn gone(&self, id: &PCWSTR) -> Result<()> {
        // SAFETY: Windows gives a text that is there until the call is over.
        let id = (!id.is_null()).then(|| unsafe { id.to_string() });
        self.tell(
            id.and_then(|id| id.ok())
                .map_or(Order::Devices, Order::Gone),
        )
    }
}

impl IMMNotificationClient_Impl for Ear_Impl {
    fn OnDeviceStateChanged(&self, id: &PCWSTR, state: DEVICE_STATE) -> Result<()> {
        if state == DEVICE_STATE_ACTIVE {
            self.tell(Order::Devices)
        } else {
            self.gone(id)
        }
    }

    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
        self.tell(Order::Devices)
    }

    fn OnDeviceRemoved(&self, id: &PCWSTR) -> Result<()> {
        self.gone(id)
    }

    fn OnDefaultDeviceChanged(&self, _: EDataFlow, _: ERole, _: &PCWSTR) -> Result<()> {
        Ok(())
    }

    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

impl IAudioEndpointVolumeCallback_Impl for Watch_Impl {
    fn OnNotify(&self, data: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        // SAFETY: Windows gives its own, which is there until the call is over, or none.
        let muted = unsafe { data.as_ref() }.map(|data| data.bMuted.as_bool());
        let _ = match muted {
            Some(true) => Ok(()),
            Some(false) => self.0.send(Order::Heard(self.1.clone(), self.2)),
            None => self.0.send(Order::Devices),
        };
        Ok(())
    }
}

fn devices() -> Result<IMMDeviceEnumerator> {
    // SAFETY: COM is entered on this thread for as long as `Windows` lives.
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}

fn volume(device: &IMMDevice) -> Result<IAudioEndpointVolume> {
    // SAFETY: a live object of this thread.
    unsafe { device.Activate(CLSCTX_ALL, None) }
}

fn volume_of(mic: &str) -> Result<IAudioEndpointVolume> {
    let id: Vec<u16> = mic.encode_utf16().chain([0]).collect();
    // SAFETY: the text ends with a zero and is there until the call is over.
    volume(&unsafe { devices()?.GetDevice(PCWSTR(id.as_ptr())) }?)
}

fn all_mics() -> Result<Vec<Mic>> {
    // SAFETY: calls on live objects of this thread; the text Windows gives is copied and then given back, once.
    unsafe {
        let all = devices()?.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)?;
        let one = |i| -> Result<Mic> {
            let device = all.Item(i)?;
            let given = device.GetId()?;
            let id = given.to_string();
            CoTaskMemFree(Some(given.0.cast()));
            let muted = volume(&device).and_then(|v| v.GetMute());
            Ok(Mic {
                id: id?,
                muted: muted.ok().map(|m| m.as_bool()),
            })
        };
        (0..all.GetCount()?).map(one).collect()
    }
}

fn is_light(name: PCWSTR) -> Option<bool> {
    let (mut value, mut size) = (0u32, 4u32);
    // SAFETY: the value and its size are as long as said, and are this function's own.
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            THEMES,
            name,
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut size),
        )
    };
    read.is_ok().then_some(value != 0)
}

fn set_light(name: PCWSTR, light: bool) -> bool {
    let value = u32::from(light);
    // SAFETY: the value is as long as said.
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            THEMES,
            name,
            REG_DWORD.0,
            Some((&raw const value).cast()),
            4,
        )
    }
    .is_ok()
}

/// Tells every window that the colours are other ones. Each has a moment for it, so this is not for the hub's thread.
fn tell_windows() {
    std::thread::spawn(|| {
        let what = w!("ImmersiveColorSet");
        // SAFETY: the text is a constant.
        unsafe {
            SendMessageTimeoutW(
                HWND_BROADCAST,
                WM_SETTINGCHANGE,
                WPARAM(0),
                LPARAM(what.0 as isize),
                SMTO_ABORTIFHUNG,
                200,
                None,
            )
        };
    });
}

/// A second since 1970 as a time here.
fn local(at: u64) -> Option<SYSTEMTIME> {
    let units = (at + BEFORE_1970) * A_SECOND;
    let time = FILETIME {
        dwLowDateTime: units as u32,
        dwHighDateTime: (units >> 32) as u32,
    };
    let (mut utc, mut here) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    // SAFETY: all three are this function's own.
    unsafe {
        FileTimeToSystemTime(&time, &mut utc).ok()?;
        SystemTimeToTzSpecificLocalTime(None, &utc, &mut here).ok()?;
    }
    Some(here)
}

/// How many days of the calendar lie between two times here; none where `to` is not later.
fn days(from: &SYSTEMTIME, to: &SYSTEMTIME) -> Option<u32> {
    let day = |time: &SYSTEMTIME| {
        let midnight = SYSTEMTIME {
            wYear: time.wYear,
            wMonth: time.wMonth,
            wDay: time.wDay,
            ..SYSTEMTIME::default()
        };
        let mut units = FILETIME::default();
        // SAFETY: both are this function's own.
        unsafe { SystemTimeToFileTime(&midnight, &mut units) }.ok()?;
        let units = u64::from(units.dwHighDateTime) << 32 | u64::from(units.dwLowDateTime);
        Some(units / A_SECOND / (24 * 60 * 60))
    };
    u32::try_from(day(to)?.saturating_sub(day(from)?)).ok()
}

/// Whether the person has Windows write times with AM and PM: `h` in the pattern for them, not `H`.
fn is_twelve() -> bool {
    let mut pattern = [0u16; 80];
    // SAFETY: the buffer's length goes with it. No name is the person's own locale.
    let long = unsafe { GetLocaleInfoEx(PCWSTR::null(), LOCALE_SSHORTTIME, Some(&mut pattern)) };
    pattern[..usize::try_from(long).unwrap_or(0)].contains(&u16::from(b'h'))
}

impl World for Windows {
    fn now(&self) -> u64 {
        // SAFETY: it only gives the time.
        let now = unsafe { GetSystemTimeAsFileTime() };
        ((u64::from(now.dwHighDateTime) << 32 | u64::from(now.dwLowDateTime)) / A_SECOND)
            .saturating_sub(BEFORE_1970)
    }

    fn clock(&self, at: u64) -> Clock {
        let (at, now) = (
            local(at).unwrap_or_default(),
            local(self.now()).unwrap_or_default(),
        );
        Clock {
            hour: at.wHour.into(),
            minute: at.wMinute.into(),
            days: days(&now, &at).unwrap_or(0),
            twelve: is_twelve(),
        }
    }

    fn login(&self) -> String {
        let (mut token, mut of, mut long) = (HANDLE::default(), TOKEN_STATISTICS::default(), 0);
        // SAFETY: the structure is of the length said, and the handle is closed once.
        let read = unsafe {
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
                return String::new();
            }
            let read = GetTokenInformation(
                token,
                TokenStatistics,
                Some((&raw mut of).cast()),
                size_of::<TOKEN_STATISTICS>() as u32,
                &mut long,
            );
            let _ = CloseHandle(token);
            read
        };
        if read.is_err() {
            return String::new();
        }
        let id = of.AuthenticationId;
        let mut data = std::ptr::null_mut();
        // SAFETY: what Windows gives is read before it is given back, once.
        let since = unsafe {
            if LsaGetLogonSessionData(&id, &mut data).is_err() {
                return String::new();
            }
            let since = (*data).LogonTime;
            let _ = LsaFreeReturnBuffer(data.cast());
            since
        };
        // The number alone is given out again after Windows was started anew.
        format!("{:x}-{:x}-{since:x}", id.HighPart, id.LowPart)
    }

    fn hold(&mut self, screen: Option<bool>) -> bool {
        let Some(screen) = screen else {
            self.awake = None;
            return true;
        };
        if let Some(request) = &mut self.awake {
            return request.screen(screen).is_ok();
        }
        // Without being told that the PC slept it would be said to be on when it is not any more.
        if self.sleep.is_none() {
            self.sleep = Sleep::new(self.to.clone());
        }
        if self.sleep.is_none() {
            return false;
        }
        // Kept only where it does all of it.
        self.awake = Request::new()
            .and_then(|mut request| request.screen(screen).map(|()| request))
            .ok();
        self.awake.is_some()
    }

    fn dark(&mut self) -> bool {
        is_light(APPS) == Some(false)
    }

    fn set_dark(&mut self, dark: bool, taskbar: bool) -> bool {
        let set = set_light(APPS, !dark) && (!taskbar || set_light(TASKBAR, !dark));
        tell_windows();
        set
    }

    fn mics(&mut self) -> Option<Vec<Mic>> {
        all_mics().ok()
    }

    fn mute(&mut self, mic: &str, muted: bool) -> bool {
        // SAFETY: a live object of this thread.
        volume_of(mic)
            .and_then(|v| unsafe { v.SetMute(muted, std::ptr::null()) })
            .is_ok()
    }

    fn listen(&mut self, on: bool) -> bool {
        if let Some((all, ear)) = self.ear.take_if(|_| !on) {
            // SAFETY: registered below.
            let _ = unsafe { all.UnregisterEndpointNotificationCallback(&ear) };
        }
        if on && self.ear.is_none() {
            let ear: IMMNotificationClient = Ear(self.to.clone()).into();
            // SAFETY: `ear` is kept until it is taken back.
            self.ear = devices()
                .ok()
                .filter(|all| unsafe { all.RegisterEndpointNotificationCallback(&ear) }.is_ok())
                .map(|all| (all, ear));
        }
        self.ear.is_some() == on
    }

    fn watch(&mut self, mics: &HashSet<String>, turn: u32) -> bool {
        self.watched.retain(|id, (volume, ear)| {
            let stays = mics.contains(id);
            if !stays {
                // SAFETY: registered below.
                let _ = unsafe { volume.UnregisterControlChangeNotify(&*ear) };
            }
            stays
        });
        for id in mics {
            if self.watched.contains_key(id) {
                continue;
            }
            let ear: IAudioEndpointVolumeCallback = Watch(self.to.clone(), id.clone(), turn).into();
            // SAFETY: a live object of this thread; `ear` is kept until it is taken back.
            let volume = volume_of(id)
                .and_then(|v| unsafe { v.RegisterControlChangeNotify(&ear) }.map(|()| v));
            let Ok(volume) = volume else { continue };
            // It may have been turned on before it was watched.
            // SAFETY: a live object of this thread.
            let _ = match unsafe { volume.GetMute() } {
                Ok(muted) if muted.as_bool() => Ok(()),
                Ok(_) => self.to.send(Order::Heard(id.clone(), turn)),
                Err(_) => self.to.send(Order::Devices),
            };
            self.watched.insert(id.clone(), (volume, ear));
        }
        self.watched.len() == mics.len()
    }
}

impl Drop for Windows {
    fn drop(&mut self) {
        self.listen(false);
        self.watch(&HashSet::new(), 0);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;

    use windows::Win32::System::Power::{CallNtPowerInformation, SystemExecutionState};

    use super::*;

    const SYSTEM: u32 = 1;
    const DISPLAY: u32 = 2;

    /// What the PC is kept from, by whoever it is: `ES_SYSTEM_REQUIRED` and `ES_DISPLAY_REQUIRED`.
    fn kept_from() -> u32 {
        let mut state = 0u32;
        // SAFETY: it is as long as said.
        let read = unsafe {
            CallNtPowerInformation(
                SystemExecutionState,
                None,
                0,
                Some((&raw mut state).cast()),
                4,
            )
        };
        read.ok().unwrap();
        state & (SYSTEM | DISPLAY)
    }

    #[test]
    fn windows_is_kept_awake_for_as_long_as_it_is_held() {
        let mut windows = Windows::new(channel().0);
        let before = kept_from();
        assert!(windows.hold(Some(true)));
        assert_eq!(kept_from(), SYSTEM | DISPLAY);
        assert!(windows.hold(Some(false)) && windows.awake.as_ref().is_some_and(|r| !r.screen));
        assert_eq!(kept_from() & SYSTEM, SYSTEM);
        assert!(windows.hold(None) && windows.awake.is_none());
        // Another program may keep it awake as well.
        println!("before {before}, after {}", kept_from());
    }

    /// Nothing is set: this may be a computer in use.
    #[test]
    fn what_is_there_is_found() {
        let mut windows = Windows::new(channel().0);
        assert!(windows.listen(true));
        let mics = windows.mics().expect("a list");
        println!(
            "{} microphones, {} muted",
            mics.len(),
            mics.iter().filter(|m| m.muted == Some(true)).count()
        );
        let ids = mics.iter().map(|m| m.id.clone()).collect();
        assert!(windows.watch(&ids, 1) && windows.watched.len() == mics.len());
        assert!(!windows.watch(&HashSet::from(["no such microphone".into()]), 1));
        assert!(windows.watched.is_empty());
        assert!(!windows.mute("no such microphone", true));
        assert!(windows.listen(false) && windows.ear.is_none());
        assert_eq!(windows.dark(), is_light(APPS) == Some(false));
        assert_eq!(is_light(w!("NoSuchValue")), None);
    }

    /// Each is set to what it was a moment ago.
    #[test]
    #[ignore = "a microphone the person mutes in that moment would be turned on again"]
    fn what_is_there_can_be_set() {
        let mut windows = Windows::new(channel().0);
        let mics = windows.mics().expect("a list");
        for mic in &mics {
            assert!(windows.mute(&mic.id, mic.muted.expect("read")));
        }
        assert_eq!(windows.mics().as_ref(), Some(&mics));
        if let Some(light) = is_light(APPS) {
            assert!(set_light(APPS, light));
            assert_eq!(is_light(APPS), Some(light));
        }
    }

    #[test]
    fn it_is_told_that_the_pc_was_asleep() {
        let (to, told) = channel();
        let mut windows = Windows::new(to.clone());
        assert!(windows.hold(Some(false)) && windows.sleep.is_some());
        // As Windows calls it, going to sleep (`PBT_APMSUSPEND`) and after that.
        for what in [4, PBT_APMRESUMEAUTOMATIC] {
            // SAFETY: a sender that is there until the call is over.
            unsafe { slept((&raw const to).cast(), what, std::ptr::null()) };
        }
        assert!(matches!(told.try_recv(), Ok(Order::Woke)) && told.try_recv().is_err());
    }

    #[test]
    fn days_are_those_of_the_calendar() {
        let at = |year, month, day, hour| SYSTEMTIME {
            wYear: year,
            wMonth: month,
            wDay: day,
            wHour: hour,
            ..SYSTEMTIME::default()
        };
        // The clocks went forward on the 14th: 24 hours from 23:30 are 0:30 of the day after tomorrow.
        for (from, to, days_between) in [
            (at(2027, 3, 13, 23), at(2027, 3, 15, 0), 2),
            (at(2027, 12, 31, 23), at(2028, 1, 1, 0), 1),
            (at(2028, 2, 28, 1), at(2028, 2, 28, 23), 0),
            (at(2028, 2, 28, 1), at(2028, 2, 27, 23), 0),
        ] {
            assert_eq!(days(&from, &to), Some(days_between));
        }
    }

    #[test]
    fn the_time_and_the_sign_in_are_read() {
        let windows = Windows::new(channel().0);
        assert!(!windows.login().is_empty() && windows.login() == windows.login());
        let (now, day) = (windows.now(), 24 * 60 * 60);
        let since = std::time::UNIX_EPOCH.elapsed().unwrap().as_secs();
        assert!(now.abs_diff(since) < 5);
        let (today, next) = (windows.clock(now), windows.clock(now + day));
        assert!(today.hour < 24 && today.minute < 60 && (1..=2).contains(&next.days));
        println!("{today:?}");
    }
}
