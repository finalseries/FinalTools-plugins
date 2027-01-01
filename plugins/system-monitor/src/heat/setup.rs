//! Puts the driver and the service into place, and takes them away again. It runs as an administrator, once for each time
//! the person has agreed, and does one of these and nothing else. In which order is [`plan`]'s.
//!
//! All it needs is in this program itself, so nothing is taken from the folder of the plug-in, which any program of the
//! person's can write to; and what stays is in a folder only administrators can write to. A driver that somebody else has
//! put there before is used and stays when ours goes.

use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use windows::core::{w, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR};
use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_DELAY_UNTIL_REBOOT};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Services::*;
use windows::Win32::UI::Shell::{FOLDERID_ProgramFiles, SHGetKnownFolderPath, KF_FLAG_DEFAULT};

use super::ask::Outcome;
use super::plan::{self, Failed, Hands, PAWNIO_NAME};
use super::{EDITION, SERVICE};
use crate::words;

/// Version 2.2.0, as its maker has published and signed it. It may be given on unchanged (pawnio/README.md).
const PAWNIO: &[u8] = include_bytes!("../../pawnio/PawnIO_setup.exe");

/// What is known of the driver by all who use it.
const PAWNIO_KEY: PCWSTR = w!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\PawnIO");
/// Among the programs that Windows lists, so that it can be removed without the plug-in.
const OWN_KEY: PCWSTR =
    w!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\FinalToolsSystemMonitorReader");
/// Whether the driver came with it.
const BROUGHT: PCWSTR = w!("BroughtPawnIO");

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

/// Whether the driver is there, and whether it came with the service. Anybody may see that. None when it cannot be told.
pub fn driver() -> Option<(bool, bool)> {
    let is = is_there(PAWNIO_KEY).ok()?;
    Some((is, number(BROUGHT).ok()? == Some(1)))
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

    fn brought(&self) -> Result<bool, Failed> {
        Ok(number(BROUGHT)? == Some(1))
    }

    fn set_brought(&self, is: bool) -> Result<(), Failed> {
        Ok(set_number(BROUGHT, is.into())?)
    }

    fn later(&self, of: &Path) {
        // SAFETY: a name that outlives the call.
        let _ = unsafe { MoveFileExW(&HSTRING::from(of), None, MOVEFILE_DELAY_UNTIL_REBOOT) };
    }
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
fn number(name: PCWSTR) -> windows::core::Result<Option<u32>> {
    let (mut value, mut long) = (0_u32, size_of::<u32>() as u32);
    // SAFETY: the names and places outlive the call.
    let read = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            OWN_KEY,
            name,
            RRF_RT_REG_DWORD,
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

/// Until it has stopped, and its process with it: the driver is not free before.
fn stop() -> windows::core::Result<()> {
    let Some(own) = service()? else {
        return Ok(());
    };
    let mut status = SERVICE_STATUS::default();
    // SAFETY: the service is open, and the place outlives the calls. That it does not run already is no failure.
    unsafe {
        let _ = ControlService(own.0, SERVICE_CONTROL_STOP, &mut status);
        let since = Instant::now();
        loop {
            QueryServiceStatus(own.0, &mut status)?;
            if status.dwCurrentState == SERVICE_STOPPED {
                std::thread::sleep(Duration::from_millis(500));
                return Ok(());
            }
            if since.elapsed() > Duration::from_secs(15) {
                return Err(ERROR_SERVICE_REQUEST_TIMEOUT.to_hresult().into());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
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
