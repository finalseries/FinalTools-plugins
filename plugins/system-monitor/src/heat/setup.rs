//! Puts the driver and the service into place, and takes them away again. It runs as an administrator, once for each time
//! the person has agreed, and does one of these and nothing else. In which order is [`plan`]'s.
//!
//! All it needs is in this program itself, so nothing is taken from the folder of the plug-in, which any program of the
//! person's can write to; and what stays is in a folder only administrators can write to. A driver that somebody else has
//! put there before is used and stays when ours goes.

use std::ffi::OsString;
use std::fs::File;
use std::io::{self, Write};
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use windows::core::{w, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR};
use windows::Win32::Storage::FileSystem::{
    FileIdInfo, GetFileInformationByHandleEx, MoveFileExW, FILE_ID_INFO, FILE_SHARE_READ,
    MOVEFILE_DELAY_UNTIL_REBOOT,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::ProcessStatus::K32GetMappedFileNameW;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Services::*;
use windows::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, QueryFullProcessImageNameW, WaitForSingleObject,
    PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
};
use windows::Win32::UI::Shell::{FOLDERID_ProgramFiles, SHGetKnownFolderPath, KF_FLAG_DEFAULT};

use super::ask::Outcome;
use super::plan::{self, Failed, Hands, PAWNIO_NAME};
use super::{sys, EDITION, PROGRAM, SERVICE};
use crate::words;

/// Version 2.2.0, as its maker has published and signed it. It may be given on unchanged (pawnio/README.md).
const PAWNIO: &[u8] = include_bytes!("../../pawnio/PawnIO_setup.exe");

/// What is known of the driver by all who use it.
const PAWNIO_KEY: PCWSTR = w!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\PawnIO");
/// Among the programs that Windows lists, so that it can be removed without the plug-in.
const OWN_KEY: PCWSTR =
    w!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\FinalToolsSystemMonitorReader");
/// At the driver's entry: it came with the service. Whoever removes the driver removes its entry, and this with it.
const OURS: PCWSTR = w!("BroughtByFinalToolsSystemMonitor");

/// People who are signed in may start it and see how it is. All else is for the system and for administrators.
const WHO: PCWSTR =
    w!("D:(A;;CCLCSWRPWPDTLOCRRC;;;SY)(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;BA)(A;;CCLCSWRPLORC;;;IU)");

fn folder() -> Option<PathBuf> {
    // Not from the environment, which the person's programs can change.
    // SAFETY: the text is copied and then freed, once.
    unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, None).ok()?;
        let text = path.to_string();
        CoTaskMemFree(Some(path.0.cast()));
        Some(
            Path::new(&text.ok()?)
                .join("FinalTools")
                .join("SystemMonitor"),
        )
    }
}

/// Where the program of the service is, if it is.
pub fn program() -> Option<PathBuf> {
    folder().map(|folder| folder.join(super::PROGRAM))
}

pub fn install(with_driver: bool) -> Outcome {
    go(|hands, folder, own| plan::install(hands, folder, own, with_driver))
}

pub fn remove() -> Outcome {
    go(plan::remove)
}

pub fn remove_driver() -> Outcome {
    go(|hands, folder, _| plan::remove_driver(hands, folder))
}

/// How Windows lists it, for where the person is told to look for it there: in the language it was put there in, by whichever
/// account that was. As it would be listed now where it is not.
pub fn listed_as() -> String {
    // What the tests find is not to depend on the computer, and the trial puts nothing there.
    let is_real = cfg!(not(any(test, feature = "trial")));
    #[cfg(all(feature = "trial", not(test)))]
    let is_real = is_real || crate::trial::wants("heat-real");
    let listed = is_real.then(|| text(OWN_KEY, w!("DisplayName"))).flatten();
    listed.unwrap_or_else(|| words::HEAT_PROGRAM.text().to_string())
}

/// Whether the driver is there, and whether it came with the service. Anybody may see that. None when it cannot be told.
pub fn driver() -> Option<(bool, bool)> {
    let is = is_there(PAWNIO_KEY).ok()?;
    Some((is, number(PAWNIO_KEY, OURS).ok()? == Some(1)))
}

/// Whether the service was put there by a program before this one. Anybody may see that. One that cannot be told is taken for
/// older: nothing is said to be read that may not be, and putting it there anew does no harm.
pub fn is_older() -> bool {
    is_before(number(OWN_KEY, w!("Edition")))
}

fn is_before(edition: windows::core::Result<Option<u32>>) -> bool {
    !edition.is_ok_and(|of| of.is_some_and(|of| of >= EDITION))
}

fn go(does: impl FnOnce(&Windows, &Path, &Path) -> Outcome) -> Outcome {
    if !crate::system::is_elevated() {
        return Outcome::NotAdministrator;
    }
    match (folder(), std::env::current_exe()) {
        (Some(folder), Ok(own)) => does(&Windows, &folder, &own),
        _ => Outcome::Files,
    }
}

/// This computer.
struct Windows;

impl Hands for Windows {
    fn has_service(&self) -> Result<bool, Failed> {
        Ok(service()?.is_some())
    }

    fn stop(&self) -> Result<(), Failed> {
        Ok(stop()?)
    }

    fn delete(&self) -> Result<(), Failed> {
        // Should the service have been ended by force once.
        crate::flows::trace::end_left(crate::flows::SESSION);
        Ok(delete()?)
    }

    fn create(&self, program: &Path) -> Result<(), Failed> {
        Ok(create(program)?)
    }

    fn has_driver(&self) -> Result<bool, Failed> {
        Ok(is_there(PAWNIO_KEY)?)
    }

    fn driver(&self, folder: &Path, what: &str) -> Result<i32, Failed> {
        Ok(pawnio(folder, what)?)
    }

    fn is_listed(&self) -> Result<bool, Failed> {
        Ok(is_there(OWN_KEY)?)
    }

    fn list(&self, program: &Path) -> Result<(), Failed> {
        Ok(list(program)?)
    }

    fn unlist(&self) -> Result<(), Failed> {
        // SAFETY: a name that outlives the call.
        match unsafe { RegDeleteTreeW(HKEY_LOCAL_MACHINE, OWN_KEY) } {
            ERROR_FILE_NOT_FOUND => Ok(()),
            gone => Ok(gone.ok()?),
        }
    }

    fn is_ours(&self) -> Result<bool, Failed> {
        Ok(number(PAWNIO_KEY, OURS)? == Some(1))
    }

    fn make_ours(&self) -> Result<(), Failed> {
        Ok(make_ours()?)
    }

    fn is_running(&self, file: &File) -> Result<bool, Failed> {
        // SAFETY: no name is that of this program, which is there as long as it runs.
        let own = unsafe { GetModuleHandleW(None) }?;
        Ok(is_mapped(own, file)?)
    }

    fn later(&self, of: &Path) {
        // SAFETY: a name that outlives the call.
        let _ = unsafe { MoveFileExW(&HSTRING::from(of), None, MOVEFILE_DELAY_UNTIL_REBOOT) };
    }
}

/// Whether this is the file that was loaded there. Windows has the name that one is called by now, also after it was renamed
/// and another one put in its place. That may be a short name or have other capitals, so the files are compared and not their
/// names. This one is to be open in a way that nobody can rename it.
fn is_mapped(module: HMODULE, file: &File) -> io::Result<bool> {
    let name = || {
        let mut name = vec![0; 32768];
        // SAFETY: the place outlives the call.
        let long = unsafe { K32GetMappedFileNameW(GetCurrentProcess(), module.0, &mut name) };
        match long {
            0 => Err(io::Error::last_os_error()),
            _ => Ok(OsString::from_wide(&name[..long as usize])),
        }
    };
    let loaded = name()?;
    let mut path = OsString::from(r"\\?\GLOBALROOT");
    path.push(&loaded);
    let there = File::options()
        .read(true)
        .share_mode(FILE_SHARE_READ.0)
        .open(path)?;
    // Another one may have been put there meanwhile; from now on none can.
    Ok(name()? == loaded && number_of(&there)? == number_of(file)?)
}

/// No two files that are there at the same time have the same.
fn number_of(file: &File) -> io::Result<(u64, [u8; 16])> {
    let mut is = FILE_ID_INFO::default();
    // SAFETY: the file is open, and the structure is as long as said and outlives the call.
    unsafe {
        GetFileInformationByHandleEx(
            HANDLE(file.as_raw_handle()),
            FileIdInfo,
            (&raw mut is).cast(),
            size_of::<FILE_ID_INFO>() as u32,
        )
    }?;
    Ok((is.VolumeSerialNumber, is.FileId.Identifier))
}

/// Runs its own setup, from where nobody can put anything beside it, and waits however long it takes: until it has ended it
/// is not known what became of the driver, and nobody else may begin.
fn pawnio(folder: &Path, what: &str) -> io::Result<i32> {
    let setup = folder.join(PAWNIO_NAME);
    let mut to = File::create(&setup)?;
    to.write_all(PAWNIO)?;
    to.sync_all()?;
    drop(to);
    let mut own = Command::new(&setup);
    let ended = own.args([what, "-silent"]).current_dir(folder).status()?;
    Ok(ended.code().unwrap_or(-1))
}

fn is_there(key: PCWSTR) -> windows::core::Result<bool> {
    let mut open = HKEY::default();
    // SAFETY: a name and a place that outlive the call; what is opened is closed.
    unsafe {
        let read = KEY_READ | KEY_WOW64_64KEY;
        match RegOpenKeyExW(HKEY_LOCAL_MACHINE, key, None, read, &mut open) {
            ERROR_SUCCESS => {
                let _ = RegCloseKey(open);
                Ok(true)
            }
            ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Ok(false),
            other => Err(other.into()),
        }
    }
}

fn set(name: PCWSTR, kind: REG_VALUE_TYPE, value: &[u8]) -> windows::core::Result<()> {
    let from = Some(value.as_ptr().cast());
    // SAFETY: the names and the value outlive the call, and it is as long as said.
    unsafe {
        RegSetKeyValueW(
            HKEY_LOCAL_MACHINE,
            OWN_KEY,
            name,
            kind.0,
            from,
            value.len() as u32,
        )
    }
    .ok()
}

fn set_number(name: PCWSTR, value: u32) -> windows::core::Result<()> {
    set(name, REG_DWORD, &value.to_le_bytes())
}

fn set_text(name: PCWSTR, value: &str) -> windows::core::Result<()> {
    let units = value.encode_utf16().chain([0]).flat_map(u16::to_le_bytes);
    set(name, REG_SZ, &units.collect::<Vec<_>>())
}

/// None when it was never written.
fn number(key: PCWSTR, name: PCWSTR) -> windows::core::Result<Option<u32>> {
    let (mut value, mut long) = (0_u32, size_of::<u32>() as u32);
    // SAFETY: the names and places outlive the call.
    let read = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key,
            name,
            RRF_RT_REG_DWORD | RRF_SUBKEY_WOW6464KEY,
            None,
            Some((&raw mut value).cast()),
            Some(&mut long),
        )
    };
    match read {
        ERROR_SUCCESS => Ok(Some(value)),
        ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Ok(None),
        other => Err(other.into()),
    }
}

/// None when it cannot be read, or nothing is written there. Of more than anybody would write it is none, too.
fn text(key: PCWSTR, name: PCWSTR) -> Option<String> {
    let mut value = [0_u16; 256];
    let mut long = size_of_val(&value) as u32;
    // SAFETY: the names and places outlive the call, and the place is as long as said.
    let read = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key,
            name,
            RRF_RT_REG_SZ | RRF_SUBKEY_WOW6464KEY,
            None,
            Some(value.as_mut_ptr().cast()),
            Some(&mut long),
        )
    };
    let units = value.split(|unit| *unit == 0).next()?;
    (read == ERROR_SUCCESS && !units.is_empty()).then(|| String::from_utf16_lossy(units))
}

/// Never makes the entry: that there is one says that the driver is there.
fn make_ours() -> windows::core::Result<()> {
    let mut open = HKEY::default();
    let write = KEY_SET_VALUE | KEY_WOW64_64KEY;
    // SAFETY: names and places that outlive the calls; what is opened is closed.
    unsafe {
        RegOpenKeyExW(HKEY_LOCAL_MACHINE, PAWNIO_KEY, None, write, &mut open).ok()?;
        let set = RegSetValueExW(open, OURS, None, REG_DWORD, Some(&1_u32.to_le_bytes()));
        let _ = RegCloseKey(open);
        set.ok()
    }
}

/// Tells Windows how it is called and how it is removed.
fn list(program: &Path) -> windows::core::Result<()> {
    let program = program.display();
    set_text(w!("DisplayName"), &words::HEAT_PROGRAM.text())?;
    set_text(w!("DisplayVersion"), env!("CARGO_PKG_VERSION"))?;
    set_text(w!("Publisher"), "FinalTools")?;
    set_text(w!("DisplayIcon"), &format!("{program}"))?;
    set_text(w!("UninstallString"), &format!("\"{program}\" uninstall"))?;
    set_number(w!("NoModify"), 1)?;
    set_number(w!("NoRepair"), 1)?;
    // Last, as it says that all of it is this one.
    set_number(w!("Edition"), EDITION)
}

struct Handle(SC_HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: opened by this, and closed once.
        let _ = unsafe { CloseServiceHandle(self.0) };
    }
}

fn manager() -> windows::core::Result<Handle> {
    // SAFETY: no name is that of this computer.
    unsafe { OpenSCManagerW(None, None, SC_MANAGER_CONNECT | SC_MANAGER_CREATE_SERVICE) }
        .map(Handle)
}

/// None when there is none.
fn service() -> windows::core::Result<Option<Handle>> {
    let manager = manager()?;
    // SAFETY: a name that outlives the call.
    match unsafe { OpenServiceW(manager.0, &HSTRING::from(SERVICE), SERVICE_ALL_ACCESS) } {
        Ok(own) => Ok(Some(Handle(own))),
        Err(e) if e.code() == ERROR_SERVICE_DOES_NOT_EXIST.to_hresult() => Ok(None),
        Err(e) => Err(e),
    }
}

/// Until it has stopped, and its process is gone: what that holds is not free before.
fn stop() -> windows::core::Result<()> {
    let Some(own) = service()? else {
        return Ok(());
    };
    let late = || windows::core::Error::from(ERROR_SERVICE_REQUEST_TIMEOUT.to_hresult());
    let end = Instant::now() + Duration::from_secs(20);
    // Each it has run in since: a window may have it begin anew between two looks.
    let mut all: Vec<(u32, Process)> = Vec::new();
    loop {
        if Instant::now() > end {
            return Err(late());
        }
        let (state, number) = sys::state(own.0)?;
        if state == SERVICE_STOPPED {
            break;
        }
        if number != 0 && all.last().is_none_or(|(of, _)| *of != number) {
            if let Some(process) = Process::open(number)? {
                if is_of_service(number, sys::state(own.0)?, || process.is(PROGRAM))? {
                    all.push((number, process));
                }
            }
            // Looked at once more before anything is said: only one that will be waited for is told to end.
            std::thread::sleep(Duration::from_millis(10));
            continue;
        }
        // While it begins it takes no word, and it is told again once it does.
        if state != SERVICE_START_PENDING && state != SERVICE_STOP_PENDING {
            let mut status = SERVICE_STATUS::default();
            // SAFETY: the service is open, and the place outlives the call.
            match unsafe { ControlService(own.0, SERVICE_CONTROL_STOP, &mut status) } {
                Err(e) if !is_between(&e) => return Err(e),
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    match all.iter().all(|(_, process)| process.ends(end)) {
        true => Ok(()),
        false => Err(late()),
    }
}

/// Whether the process that was opened by `number` is to be waited for. Opened after that was asked, the number may be another
/// program's by then. It is the service's own if that still has it, as `now` says, and may be if the service has just stopped or
/// begun anew: then it is told by its name. One of anybody else is let go of.
fn is_of_service(
    number: u32,
    now: (SERVICE_STATUS_CURRENT_STATE, u32),
    is_named: impl FnOnce() -> windows::core::Result<bool>,
) -> windows::core::Result<bool> {
    let (state, of) = now;
    match state != SERVICE_STOPPED && of == number {
        true => Ok(true),
        false => is_named(),
    }
}

/// It has just begun or ended, and the next look tells which.
fn is_between(e: &windows::core::Error) -> bool {
    [ERROR_SERVICE_NOT_ACTIVE, ERROR_SERVICE_CANNOT_ACCEPT_CTRL]
        .iter()
        .any(|of| of.to_hresult() == e.code())
}

/// To wait for, and to see what it is.
struct Process(OwnedHandle);

impl Process {
    /// None when it is gone.
    fn open(number: u32) -> windows::core::Result<Option<Process>> {
        // SAFETY: what is opened is closed by its owner, once.
        let rights = PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION;
        match unsafe { OpenProcess(rights, false, number) } {
            Ok(own) => Ok(Some(Process(unsafe {
                OwnedHandle::from_raw_handle(own.0)
            }))),
            Err(e) if e.code() == ERROR_INVALID_PARAMETER.to_hresult() => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Whether it runs the program of this name. Of one that is gone it does not matter any more.
    fn is(&self, program: &str) -> windows::core::Result<bool> {
        let mut path = vec![0; 32768];
        let mut long = path.len() as u32;
        let handle = HANDLE(self.0.as_raw_handle());
        let to = PWSTR(path.as_mut_ptr());
        // SAFETY: the process is open, and the place is as long as said and outlives the call.
        match unsafe { QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, to, &mut long) } {
            Ok(()) => {
                let path = PathBuf::from(OsString::from_wide(&path[..long as usize]));
                Ok(path
                    .file_name()
                    .is_some_and(|n| n.eq_ignore_ascii_case(program)))
            }
            Err(_) if self.ends(Instant::now()) => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// Whether it does until then.
    fn ends(&self, end: Instant) -> bool {
        let left = end.saturating_duration_since(Instant::now());
        // SAFETY: the process is open.
        let waited =
            unsafe { WaitForSingleObject(HANDLE(self.0.as_raw_handle()), left.as_millis() as u32) };
        waited == WAIT_OBJECT_0
    }
}

fn delete() -> windows::core::Result<()> {
    let Some(own) = service()? else {
        return Ok(());
    };
    // SAFETY: the service is open.
    match unsafe { DeleteService(own.0) } {
        Err(e) if e.code() != ERROR_SERVICE_MARKED_FOR_DELETE.to_hresult() => Err(e),
        _ => Ok(()),
    }
}

/// Or has one that is there be as this one would be: it is never without one in between, and if that fails the one before is
/// still there. It is not begun by Windows, but by a window that asks for it.
fn create(program: &Path) -> windows::core::Result<()> {
    let command = format!("\"{}\" service", program.display());
    let (name, shown) = (HSTRING::from(SERVICE), words::HEAT_PROGRAM.text());
    let (command, shown) = (HSTRING::from(command), HSTRING::from(shown.as_str()));
    let since = Instant::now();
    loop {
        let before = service()?;
        let is_new = before.is_none();
        // SAFETY: all texts outlive the calls. Without an account it is that of the system, which the driver asks for.
        let made = unsafe {
            match before {
                Some(own) => ChangeServiceConfigW(
                    own.0,
                    SERVICE_WIN32_OWN_PROCESS,
                    SERVICE_DEMAND_START,
                    SERVICE_ERROR_NORMAL,
                    &command,
                    None,
                    None,
                    None,
                    // Said here, as otherwise it would keep another one that somebody has given it, which the driver refuses.
                    w!("LocalSystem"),
                    None,
                    &shown,
                )
                .map(|()| own),
                None => CreateServiceW(
                    manager()?.0,
                    &name,
                    &shown,
                    SERVICE_ALL_ACCESS,
                    SERVICE_WIN32_OWN_PROCESS,
                    SERVICE_DEMAND_START,
                    SERVICE_ERROR_NORMAL,
                    &command,
                    None,
                    None,
                    None,
                    None,
                    None,
                )
                .map(Handle),
            }
        };
        match made {
            Ok(own) => {
                let done = restrict(&own);
                if done.is_err() && is_new {
                    // SAFETY: the service is open.
                    let _ = unsafe { DeleteService(own.0) };
                }
                return done;
            }
            // One that was removed is gone only when nobody has it open any more.
            Err(e)
                if e.code() == ERROR_SERVICE_MARKED_FOR_DELETE.to_hresult()
                    && since.elapsed() < Duration::from_secs(10) =>
            {
                std::thread::sleep(Duration::from_millis(200));
            }
            Err(e) => return Err(e),
        }
    }
}

/// Of all the rights the system has it keeps the one nobody can do without.
fn restrict(own: &Handle) -> windows::core::Result<()> {
    let mut what: Vec<u16> = words::HEAT_PROGRAM_WHAT.text().encode_utf16().collect();
    what.push(0);
    let mut rights: Vec<u16> = "SeChangeNotifyPrivilege".encode_utf16().collect();
    rights.extend([0, 0]);
    let what = SERVICE_DESCRIPTIONW {
        lpDescription: PWSTR(what.as_mut_ptr()),
    };
    let rights = SERVICE_REQUIRED_PRIVILEGES_INFOW {
        pmszRequiredPrivileges: PWSTR(rights.as_mut_ptr()),
    };
    // SAFETY: the texts and structures outlive the calls; what is made of `WHO` is freed.
    unsafe {
        ChangeServiceConfig2W(
            own.0,
            SERVICE_CONFIG_DESCRIPTION,
            Some((&raw const what).cast()),
        )?;
        ChangeServiceConfig2W(
            own.0,
            SERVICE_CONFIG_REQUIRED_PRIVILEGES_INFO,
            Some((&raw const rights).cast()),
        )?;
        let mut who = PSECURITY_DESCRIPTOR::default();
        ConvertStringSecurityDescriptorToSecurityDescriptorW(WHO, SDDL_REVISION_1, &mut who, None)?;
        let set = SetServiceObjectSecurity(own.0, DACL_SECURITY_INFORMATION, who);
        LocalFree(Some(HLOCAL(who.0)));
        set
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// They are given on unchanged: the driver's setup as its maker published it, and the modules as they were signed.
    #[test]
    fn what_has_no_number_or_a_lower_one_is_older() {
        assert!(is_before(Ok(None)), "0.2.0");
        assert!(is_before(Ok(Some(EDITION - 1))));
        assert!(!is_before(Ok(Some(EDITION))));
        assert!(!is_before(Ok(Some(EDITION + 1))), "of a later program");
        assert!(
            is_before(Err(ERROR_SERVICE_REQUEST_TIMEOUT.into())),
            "not told"
        );
    }

    #[test]
    fn whoever_got_the_number_of_the_service_is_not_waited_for() {
        let is = |now, is_named| is_of_service(7, now, || Ok(is_named)).unwrap();
        // The service still has it: nobody needs to look at its name.
        let asked = is_of_service(7, (SERVICE_RUNNING, 7), || panic!("asked"));
        assert_eq!(asked, Ok(true));
        // It runs in another one by now, or in none: what has the number may be anybody, and is only kept by its name.
        for now in [
            (SERVICE_RUNNING, 8),
            (SERVICE_START_PENDING, 0),
            (SERVICE_STOPPED, 0),
            (SERVICE_STOPPED, 7),
        ] {
            assert!(!is(now, false), "{now:?}");
            assert!(is(now, true), "{now:?}");
        }
    }

    #[test]
    fn what_is_brought_is_what_was_published() {
        use windows::Win32::Security::Cryptography::{BCryptHash, BCRYPT_SHA256_ALG_HANDLE};
        let sum = |of: &[u8]| {
            let mut sum = [0; 32];
            // SAFETY: both outlive the call.
            unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, of, &mut sum) }.unwrap();
            sum.iter().map(|b| format!("{b:02x}")).collect::<String>()
        };
        assert_eq!(
            sum(PAWNIO),
            "1f519a22e47187f70a1379a48ca604981c4fcf694f4e65b734aaa74a9fba3032"
        );
        assert_eq!(
            sum(include_bytes!("../../pawnio/IntelMSR.bin")),
            "30a5a302283de1e080dfee99e686eca91d7e53e911095cb91a320fb961f1ce12"
        );
        assert_eq!(
            sum(include_bytes!("../../pawnio/AMDFamily17.bin")),
            "dae74615761b78bdf064dfb3e136252ddcc6fc727d88f14738d0e5800d427a91"
        );
    }

    /// Loaded as Windows loads a program, and then renamed, with another one in its place.
    #[test]
    fn what_was_loaded_is_known_whatever_it_is_called() {
        use std::fs;
        use windows::Win32::Storage::FileSystem::*;
        use windows::Win32::System::LibraryLoader::*;
        use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
        let temp = crate::disk::tests::Temp::new();
        let at = |name: &str| temp.0.join(name);
        let open = |path: &Path| File::options().read(true).share_mode(1).open(path).unwrap();
        // SAFETY: a library of the system's, of which nothing is run.
        let load = |path: &Path| unsafe {
            let how = LOAD_LIBRARY_AS_DATAFILE | LOAD_LIBRARY_AS_IMAGE_RESOURCE;
            let own = LoadLibraryExW(&HSTRING::from(path), None, how).unwrap();
            // Its lowest bits say how it was loaded.
            (own, HMODULE((own.0 as usize & !3) as *mut _))
        };
        let this = open(&std::env::current_exe().unwrap());
        assert!(Windows.is_running(&this).is_ok_and(|is| is));
        let (own, other) = (at("the program.dll"), at("another one.dll"));
        let mut system = [0; 1024];
        // SAFETY: the place outlives the call.
        let long = unsafe { GetSystemDirectoryW(Some(&mut system)) } as usize;
        let system = PathBuf::from(String::from_utf16_lossy(&system[..long]));
        fs::copy(system.join("version.dll"), &own).unwrap();
        fs::copy(&own, &other).unwrap();
        let (module, place) = load(&own);
        assert!(is_mapped(place, &open(&own)).unwrap());
        assert!(!is_mapped(place, &open(&other)).unwrap());
        fs::rename(&own, at("aside.dll")).unwrap();
        fs::rename(&other, &own).unwrap();
        assert!(!is_mapped(place, &open(&own)).unwrap());
        assert!(is_mapped(place, &open(&at("aside.dll"))).unwrap());
        let mut short = [0; 1024];
        // SAFETY: both outlive the call.
        let long = unsafe { GetShortPathNameW(&HSTRING::from(own.as_path()), Some(&mut short)) };
        let short = PathBuf::from(String::from_utf16_lossy(&short[..long as usize]));
        let (by_short, place) = load(&short);
        assert!(is_mapped(place, &open(&short)).unwrap(), "{short:?}");
        let capitals = at("THE PROGRAM.DLL");
        // Unless the folder of this person's is one where that is another file.
        let by_capitals = capitals.exists().then(|| {
            let (module, place) = load(&capitals);
            assert!(is_mapped(place, &open(&capitals)).unwrap());
            module
        });

        // A folder where such names are those of two files. Not every Windows can have one.
        let folder = at("exact");
        fs::create_dir(&folder).unwrap();
        let exact = FILE_CASE_SENSITIVE_INFO { Flags: 1 };
        let set = File::options()
            .access_mode(FILE_WRITE_ATTRIBUTES.0)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
            .open(&folder)
            .unwrap();
        // SAFETY: the folder is open, and the structure is as long as said and outlives the call.
        let is_exact = unsafe {
            SetFileInformationByHandle(
                HANDLE(set.as_raw_handle()),
                FileCaseSensitiveInfo,
                (&raw const exact).cast(),
                size_of_val(&exact) as u32,
            )
        };
        drop(set);
        let mut modules = vec![module, by_short];
        modules.extend(by_capitals);
        match is_exact {
            Ok(()) => {
                let (small, large) = (folder.join("own.dll"), folder.join("OWN.dll"));
                fs::copy(&own, &small).unwrap();
                let (module, place) = load(&small);
                modules.push(module);
                fs::rename(&small, &large).unwrap();
                fs::copy(&own, &small).unwrap();
                assert!(!is_mapped(place, &open(&small)).unwrap());
                assert!(is_mapped(place, &open(&large)).unwrap());
            }
            Err(e) => eprintln!("not tried in a folder where capitals count: {e}"),
        }
        for module in modules {
            // SAFETY: loaded above, and let go of once.
            unsafe { FreeLibrary(module) }.unwrap();
        }
    }

    #[test]
    fn a_process_is_waited_for_until_it_is_gone() {
        use std::process::Stdio;
        // It reads what it is given until there is no more.
        let mut child = Command::new("findstr")
            .arg("x")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let process = Process::open(child.id()).unwrap().unwrap();
        assert!(!process.ends(Instant::now() + Duration::from_millis(100)));
        assert!(process.is("FINDSTR.exe").unwrap() && !process.is(PROGRAM).unwrap());
        drop(child.stdin.take());
        assert!(process.ends(Instant::now() + Duration::from_secs(10)));
        child.wait().unwrap();
        assert!(!process.is(PROGRAM).unwrap());
    }

    #[test]
    fn it_is_put_where_only_administrators_write() {
        let folder = folder().unwrap();
        let text = folder.to_string_lossy().to_lowercase();
        assert!(text.contains("program files"), "{text}");
    }

    /// A person without the rights of an administrator gets nowhere, and nothing is begun.
    #[test]
    fn without_the_rights_nothing_is_begun() {
        if !crate::system::is_elevated() {
            assert_eq!(install(true), Outcome::NotAdministrator);
            assert_eq!(remove(), Outcome::NotAdministrator);
        }
    }
}
