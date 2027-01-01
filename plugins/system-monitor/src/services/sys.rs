//! What Windows is asked about its services. With the right to list them and with that to read what is written of one, and
//! that to see which others need it, and no other: nothing here can start, stop or change one, or send it anything
//! (SM-REQ-834). What does is in `src/acts/services.rs`.

use windows::core::{HSTRING, PWSTR};
use windows::Win32::Foundation::{
    ERROR_INSUFFICIENT_BUFFER, ERROR_MORE_DATA, ERROR_SERVICE_DOES_NOT_EXIST,
};
use windows::Win32::System::Services::*;

use crate::metrics::sys::lack;
use crate::source::Lack;

/// Of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Raw {
    pub name: Vec<u16>,
    pub display: Vec<u16>,
    pub kind: u32,
    pub state: u32,
    pub pid: u32,
    /// It can be told to stop, as it says itself.
    pub stops: bool,
}

/// What is written of one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawConfig {
    pub start: u32,
    pub is_late: Result<bool, Lack>,
    pub has_trigger: Result<bool, Lack>,
    pub description: Result<Vec<u16>, Lack>,
    pub command: Vec<u16>,
    pub account: Vec<u16>,
}

struct Handle(SC_HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: opened by this, and closed once. What it says does not matter any more.
        let _ = unsafe { CloseServiceHandle(self.0) };
    }
}

// SAFETY: a number that any thread may use.
unsafe impl Send for Handle {}

pub struct Manager(Handle);

/// The most Windows gives at once.
const PART: usize = 256 << 10;

/// # Safety
/// `text` is null or ends with a 0.
unsafe fn units(text: PWSTR) -> Vec<u16> {
    match text.is_null() {
        true => Vec::new(),
        // SAFETY: as the caller says.
        false => unsafe { text.as_wide() }.to_vec(),
    }
}

impl Manager {
    pub fn open() -> Result<Manager, Lack> {
        // SAFETY: no name is that of this computer.
        let manager = unsafe {
            OpenSCManagerW(
                None,
                None,
                SC_MANAGER_CONNECT | SC_MANAGER_ENUMERATE_SERVICE,
            )
        };
        let manager = manager.map_err(|e| lack(e.code()))?;
        Ok(Manager(Handle(manager)))
    }

    /// All of them, but for drivers.
    pub fn list(&self) -> Result<Vec<Raw>, Lack> {
        let mut all = Vec::new();
        let mut buffer = vec![0u64; PART / 8];
        let mut from = 0;
        loop {
            let (mut needed, mut count) = (0, 0);
            // SAFETY: the place is as long as it says, and is written to only during the call.
            let done = unsafe {
                let place = std::slice::from_raw_parts_mut(buffer.as_mut_ptr().cast::<u8>(), PART);
                EnumServicesStatusExW(
                    self.0 .0,
                    SC_ENUM_PROCESS_INFO,
                    SERVICE_WIN32,
                    SERVICE_STATE_ALL,
                    Some(place),
                    &mut needed,
                    &mut count,
                    Some(&mut from),
                    None,
                )
            };
            let has_more = match done {
                Ok(()) => false,
                Err(e) if e.code() == ERROR_MORE_DATA.to_hresult() => true,
                Err(e) => return Err(lack(e.code())),
            };
            if has_more && count == 0 {
                return Err(Lack::Unreasonable);
            }
            // SAFETY: so many are at the beginning of it, and their texts behind them.
            unsafe {
                let first = buffer.as_ptr().cast::<ENUM_SERVICE_STATUS_PROCESSW>();
                for of in std::slice::from_raw_parts(first, count as usize) {
                    let status = &of.ServiceStatusProcess;
                    all.push(Raw {
                        name: units(of.lpServiceName),
                        display: units(of.lpDisplayName),
                        kind: status.dwServiceType.0,
                        state: status.dwCurrentState.0,
                        pid: status.dwProcessId,
                        stops: status.dwControlsAccepted & SERVICE_ACCEPT_STOP != 0,
                    });
                }
            }
            if !has_more {
                return Ok(all);
            }
        }
    }

    /// Those that run and need it, as people know them. Without an answer nobody is known to.
    pub fn needed_by(&self, name: &[u16]) -> Vec<Vec<u16>> {
        // SAFETY: a text of this function's.
        let service = unsafe {
            let name = HSTRING::from_wide(name);
            OpenServiceW(self.0 .0, &name, SERVICE_ENUMERATE_DEPENDENTS)
        };
        let Ok(service) = service.map(Handle) else {
            return Vec::new();
        };
        let (mut buffer, mut long, mut count) = (Vec::<u64>::new(), 0, 0);
        // More may come between two times.
        for _ in 0..4 {
            let place = (!buffer.is_empty()).then(|| buffer.as_mut_ptr().cast());
            let room = (buffer.len() * 8) as u32;
            // SAFETY: the place is as long as it says, and is written to only during the call.
            let done = unsafe {
                EnumDependentServicesW(
                    service.0,
                    SERVICE_ACTIVE,
                    place,
                    room,
                    &mut long,
                    &mut count,
                )
            };
            match done {
                // SAFETY: so many are at the beginning of it, and their texts behind them.
                Ok(()) if !buffer.is_empty() => unsafe {
                    let first = buffer.as_ptr().cast::<ENUM_SERVICE_STATUSW>();
                    let all = std::slice::from_raw_parts(first, count as usize);
                    return all.iter().map(|of| units(of.lpDisplayName)).collect();
                },
                Err(e) if e.code() == ERROR_MORE_DATA.to_hresult() => {
                    buffer = vec![0; (long as usize).div_ceil(8) + 32];
                }
                _ => return Vec::new(),
            }
        }
        Vec::new()
    }

    /// None in the place of a reason when there is no such service any more.
    pub fn config(&self, name: &[u16]) -> Result<RawConfig, Option<Lack>> {
        // SAFETY: a text of this function's.
        let service =
            unsafe { OpenServiceW(self.0 .0, &HSTRING::from_wide(name), SERVICE_QUERY_CONFIG) };
        let service = match service {
            Ok(service) => Handle(service),
            Err(e) if e.code() == ERROR_SERVICE_DOES_NOT_EXIST.to_hresult() => return Err(None),
            Err(e) => return Err(Some(lack(e.code()))),
        };
        let mut buffer = Vec::new();
        read(&mut buffer, |place, long, needed| {
            // SAFETY: the place is as long as it says.
            unsafe { QueryServiceConfigW(service.0, Some(place.cast()), long, needed) }
        })?;
        let mut more = Vec::new();
        // SAFETY: Windows wrote these, with the texts they point to behind them in the same place, which is there as long
        // as they are used.
        unsafe {
            let of = &*buffer.as_ptr().cast::<QUERY_SERVICE_CONFIGW>();
            Ok(RawConfig {
                start: of.dwStartType.0,
                command: units(of.lpBinaryPathName),
                account: units(of.lpServiceStartName),
                is_late: also(&service, SERVICE_CONFIG_DELAYED_AUTO_START_INFO, &mut more)
                    .map(|of: &SERVICE_DELAYED_AUTO_START_INFO| of.fDelayedAutostart.as_bool()),
                has_trigger: also(&service, SERVICE_CONFIG_TRIGGER_INFO, &mut more)
                    .map(|of: &SERVICE_TRIGGER_INFO| of.cTriggers > 0),
                description: also(&service, SERVICE_CONFIG_DESCRIPTION, &mut more)
                    .map(|of: &SERVICE_DESCRIPTIONW| units(of.lpDescription)),
            })
        }
    }
}

/// Has it written into `buffer`, which becomes as long as that needs.
fn read(
    buffer: &mut Vec<u64>,
    ask: impl Fn(*mut u8, u32, *mut u32) -> windows::core::Result<()>,
) -> Result<(), Lack> {
    buffer.clear();
    buffer.resize(128, 0);
    for _ in 0..8 {
        let mut needed = 0;
        let long = (buffer.len() * 8) as u32;
        match ask(buffer.as_mut_ptr().cast(), long, &mut needed) {
            Ok(()) => return Ok(()),
            Err(e) if e.code() == ERROR_INSUFFICIENT_BUFFER.to_hresult() => {
                buffer.resize((needed.max(long) as usize).div_ceil(8) + 32, 0);
            }
            Err(e) => return Err(lack(e.code())),
        }
    }
    // It has become longer each time.
    Err(Lack::Unknown)
}

/// # Safety
/// `T` is what Windows writes for `what`.
unsafe fn also<'a, T>(
    service: &Handle,
    what: SERVICE_CONFIG,
    buffer: &'a mut Vec<u64>,
) -> Result<&'a T, Lack> {
    read(buffer, |place, long, needed| {
        // SAFETY: the place is as long as it says.
        unsafe {
            let place = std::slice::from_raw_parts_mut(place, long as usize);
            QueryServiceConfig2W(service.0, what, Some(place), needed)
        }
    })?;
    // SAFETY: as the caller says; it is no longer than what the buffer has at least.
    Ok(unsafe { &*buffer.as_ptr().cast() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_tells_of_its_services() {
        let manager = Manager::open().unwrap();
        let all = manager.list().unwrap();
        assert!(all.len() > 50, "{}", all.len());
        let events = "EventLog".encode_utf16().collect::<Vec<u16>>();
        let own = all
            .iter()
            .find(|s| super::super::key(&s.name) == super::super::key(&events))
            .unwrap();
        assert_eq!(own.state, 4);
        assert_ne!(own.pid, 0);
        let config = manager.config(&events).unwrap();
        assert_eq!(config.start, 2);
        let command = String::from_utf16_lossy(&config.command).to_lowercase();
        assert!(command.contains("svchost.exe"), "{command}");
        assert!(!command.contains('%'), "{command}");
        assert_eq!(config.is_late, Ok(false));
        assert!(!config.description.unwrap().is_empty());
        let none: Vec<u16> = "there is no such service".encode_utf16().collect();
        assert_eq!(manager.config(&none), Err(None));
        // Not of every one this may be asked, but of most.
        let is_needed = |s: &Raw| s.state == 4 && !manager.needed_by(&s.name).is_empty();
        assert!(all.iter().filter(|s| is_needed(s)).count() > 1);
        // Nearly everything needs this one, and it cannot be stopped.
        let calls = "RpcSs".encode_utf16().collect::<Vec<u16>>();
        assert!(manager.needed_by(&none).is_empty());
        let calls = super::super::key(&calls);
        let calls = all.iter().find(|s| super::super::key(&s.name) == calls);
        assert!(!calls.unwrap().stops);
        assert!(all.iter().any(|s| s.stops));
    }
}
