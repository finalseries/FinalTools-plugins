//! Puts the driver and the service into place, and takes them away again. It runs as an administrator, once for each time
//! the person has agreed, and does one of these two and nothing else.
//!
//! All it needs is in this program itself, so nothing is taken from the folder of the plug-in, which any program of the
//! person's can write to; and what stays is in a folder only administrators can write to. A driver that somebody else has
//! put there before is used and stays when ours goes.

use std::fs::{self, File};
use std::io::{self, Write};
use std::os::windows::fs::OpenOptionsExt;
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
    MoveFileExW, FILE_SHARE_READ, MOVEFILE_DELAY_UNTIL_REBOOT,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Services::*;
use windows::Win32::UI::Shell::{FOLDERID_ProgramFiles, SHGetKnownFolderPath, KF_FLAG_DEFAULT};

use super::ask::Outcome;
use super::{PROGRAM, SERVICE};
use crate::words;

/// Version 2.2.0, as its maker has published and signed it. It may be given on unchanged (pawnio/README.md).
const PAWNIO: &[u8] = include_bytes!("../../pawnio/PawnIO_setup.exe");
const PAWNIO_NAME: &str = "PawnIO_setup.exe";
/// How the name of one begins that is only still there because it ran as it was removed.
const OLD: &str = "removed-";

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

const LIMIT: Duration = Duration::from_secs(180);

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

/// Only one at a time: the file is held as long as this is.
fn alone(folder: &Path) -> io::Result<File> {
    fs::create_dir_all(folder)?;
    let mut options = File::options();
    options
        .create(true)
        .truncate(true)
        .write(true)
        .share_mode(0);
    options.open(folder.join("busy"))
}

pub fn install() -> Outcome {
    if !crate::system::is_elevated() {
        return Outcome::NotAdministrator;
    }
    let Some(folder) = folder() else {
        return Outcome::Files;
    };
    let busy = match alone(&folder) {
        Ok(busy) => busy,
        Err(e) if e.raw_os_error() == Some(ERROR_SHARING_VIOLATION.0 as i32) => {
            return Outcome::Busy
        }
        Err(_) => return Outcome::Files,
    };
    let done = put_into_place(&folder);
    drop(busy);
    if !matches!(done, Outcome::Done | Outcome::NeedsRestart) {
        // Half of it is of no use to anybody.
        take_away(&folder);
    }
    done
}

fn put_into_place(folder: &Path) -> Outcome {
    if stop().is_err() {
        return Outcome::Service;
    }
    let program = folder.join(PROGRAM);
    if copy_own_to(&program).is_err() {
        return Outcome::Files;
    }
    if list(&program).is_err() {
        return Outcome::Files;
    }
    let mut needs_restart = false;
    if !has_pawnio() {
        // First, so that it is known whose it is even if this ends in the middle.
        if set_number(BROUGHT, 1).is_err() {
            return Outcome::Files;
        }
        match pawnio(folder, "-install") {
            Ok(0) => {}
            Ok(code) if code == ERROR_SUCCESS_REBOOT_REQUIRED.0 as i32 => needs_restart = true,
            _ => return Outcome::Driver,
        }
        if !has_pawnio() {
            return Outcome::Driver;
        }
    }
    if create(&program).is_err() {
        return Outcome::Service;
    }
    match needs_restart {
        true => Outcome::NeedsRestart,
        false => Outcome::Done,
    }
}

pub fn remove() -> Outcome {
    if !crate::system::is_elevated() {
        return Outcome::NotAdministrator;
    }
    let Some(folder) = folder() else {
        return Outcome::Files;
    };
    // Where somebody has deleted the files the rest may still be there.
    if folder.exists() {
        match alone(&folder) {
            Ok(busy) => drop(busy),
            Err(_) => return Outcome::Busy,
        }
    }
    take_away(&folder)
}

fn take_away(folder: &Path) -> Outcome {
    if stop().and_then(|()| delete()).is_err() {
        return Outcome::Service;
    }
    // Should the service have been ended by force once.
    crate::flows::trace::end_left(crate::flows::SESSION);
    let mut outcome = Outcome::Done;
    if number(BROUGHT) == Some(1) && has_pawnio() {
        match pawnio(folder, "-uninstall") {
            Ok(0) => {}
            Ok(code) if code == ERROR_SUCCESS_REBOOT_REQUIRED.0 as i32 => {
                outcome = Outcome::NeedsRestart;
            }
            // Another program uses it just now.
            _ => return Outcome::KeptDriver,
        }
    }
    let key = OWN_KEY;
    // SAFETY: a name that outlives the call.
    let gone = unsafe { RegDeleteTreeW(HKEY_LOCAL_MACHINE, key) };
    if !matches!(gone, ERROR_SUCCESS | ERROR_FILE_NOT_FOUND) {
        return Outcome::Files;
    }
    let runs_there = std::env::current_exe().is_ok_and(|own| own.starts_with(folder));
    for name in [PAWNIO_NAME, "busy", PROGRAM] {
        let file = folder.join(name);
        match deleted(&file, !(runs_there && name == PROGRAM)) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            // It cannot delete itself: Windows does it when it starts the next time. Under another name, so that one that is
            // put there again before that is not deleted with it.
            Err(_) if runs_there && name == PROGRAM => {
                let old = folder.join(format!("{OLD}{}", std::process::id()));
                let old = fs::rename(&file, &old).map_or(file, |()| old);
                later(&old);
                // Only if it is empty by then.
                later(folder);
                return outcome;
            }
            Err(_) => return Outcome::Files,
        }
    }
    let _ = fs::remove_dir(folder);
    // Only when nothing else of FinalTools is in it.
    if let Some(all) = folder.parent() {
        let _ = fs::remove_dir(all);
    }
    outcome
}

/// What was running a moment ago, or is being looked at by a virus scanner, is free again soon.
fn deleted(file: &Path, waits: bool) -> io::Result<()> {
    let since = Instant::now();
    loop {
        match fs::remove_file(file) {
            Err(e)
                if waits
                    && e.kind() != io::ErrorKind::NotFound
                    && since.elapsed() < Duration::from_secs(5) =>
            {
                std::thread::sleep(Duration::from_millis(200));
            }
            done => return done,
        }
    }
}

fn later(of: &Path) {
    // SAFETY: a name that outlives the call.
    let _ = unsafe { MoveFileExW(&HSTRING::from(of), None, MOVEFILE_DELAY_UNTIL_REBOOT) };
}

/// Whoever could change it before it was opened could have changed it before the person was asked, too: from then on nobody
/// can.
fn copy_own_to(program: &Path) -> io::Result<()> {
    let own = std::env::current_exe()?;
    if own == program {
        return Ok(());
    }
    let mut from = File::options()
        .read(true)
        .share_mode(FILE_SHARE_READ.0)
        .open(own)?;
    let mut to = File::create(program)?;
    io::copy(&mut from, &mut to)?;
    to.sync_all()
}

/// Runs its own setup, from where nobody can put anything beside it.
fn pawnio(folder: &Path, what: &str) -> io::Result<i32> {
    fs::create_dir_all(folder)?;
    let setup = folder.join(PAWNIO_NAME);
    let mut to = File::create(&setup)?;
    to.write_all(PAWNIO)?;
    to.sync_all()?;
    drop(to);
    let mut child = Command::new(&setup)
        .args([what, "-silent"])
        .current_dir(folder)
        .spawn()?;
    let since = Instant::now();
    let code = loop {
        if let Some(status) = child.try_wait()? {
            break status.code().unwrap_or(-1);
        }
        if since.elapsed() > LIMIT {
            // It is not ended in the middle of what it does to a driver.
            return Err(io::ErrorKind::TimedOut.into());
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let _ = fs::remove_file(&setup);
    Ok(code)
}

fn has_pawnio() -> bool {
    let mut key = HKEY::default();
    // SAFETY: a name and a place that outlive the call; what is opened is closed.
    unsafe {
        let read = KEY_READ | KEY_WOW64_64KEY;
        let is = RegOpenKeyExW(HKEY_LOCAL_MACHINE, PAWNIO_KEY, None, read, &mut key);
        if is == ERROR_SUCCESS {
            let _ = RegCloseKey(key);
        }
        is == ERROR_SUCCESS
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

fn number(name: PCWSTR) -> Option<u32> {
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
    (read == ERROR_SUCCESS).then_some(value)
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
    set_number(w!("NoRepair"), 1)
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

/// Anew each time, so that nothing of an older one stays. It is not begun by Windows, but by a window that asks for it.
fn create(program: &Path) -> windows::core::Result<()> {
    delete()?;
    let command = format!("\"{}\" service", program.display());
    let manager = manager()?;
    let since = Instant::now();
    let own = loop {
        // SAFETY: all texts outlive the call. Without an account it is that of the system, which the driver asks for.
        let made = unsafe {
            CreateServiceW(
                manager.0,
                &HSTRING::from(SERVICE),
                &HSTRING::from(words::HEAT_PROGRAM.text().as_str()),
                SERVICE_ALL_ACCESS,
                SERVICE_WIN32_OWN_PROCESS,
                SERVICE_DEMAND_START,
                SERVICE_ERROR_NORMAL,
                &HSTRING::from(command.as_str()),
                None,
                None,
                None,
                None,
                None,
            )
        };
        match made {
            Ok(own) => break Handle(own),
            // The one before is gone as soon as nobody has it open any more.
            Err(e)
                if e.code() == ERROR_SERVICE_MARKED_FOR_DELETE.to_hresult()
                    && since.elapsed() < Duration::from_secs(10) =>
            {
                std::thread::sleep(Duration::from_millis(200));
            }
            Err(e) => return Err(e),
        }
    };
    let done = restrict(&own);
    if done.is_err() {
        // SAFETY: the service is open.
        let _ = unsafe { DeleteService(own.0) };
    }
    done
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
            assert_eq!(install(), Outcome::NotAdministrator);
            assert_eq!(remove(), Outcome::NotAdministrator);
        }
    }
}
