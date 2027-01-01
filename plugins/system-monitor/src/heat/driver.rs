//! The driver, PawnIO, as the service asks it. It does only what one of its own signed modules lets it do; the two that are
//! used can read registers of the processor. They could write some as well: nothing here can ask for that.

use std::mem::size_of_val;

use windows::core::{w, BOOL, PCWSTR};
use windows::Win32::Foundation::{
    CloseHandle, LocalFree, GENERIC_READ, GENERIC_WRITE, HANDLE, HLOCAL,
};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    OPEN_EXISTING,
};
use windows::Win32::System::Threading::{
    CreateMutexW, GetCurrentThread, ReleaseMutex, SetThreadAffinityMask, WaitForSingleObject,
};
use windows::Win32::System::IO::DeviceIoControl;

use super::sensor::{self, Maker, Model};
use super::Said;

/// Of release 0.2.12 of its modules, as their maker signed them (pawnio/README.md).
const INTEL: &[u8] = include_bytes!("../../pawnio/IntelMSR.bin");
const AMD: &[u8] = include_bytes!("../../pawnio/AMDFamily17.bin");

const LOAD: u32 = 0xa1b2_2084;
const EXECUTE: u32 = 0xa1b2_2104;
/// How long the name of a function is in a question.
const NAME: usize = 32;

/// The two functions that are asked for, and no others.
#[derive(Clone, Copy)]
enum Function {
    Register,
    /// Of AMD's inner network.
    Node,
}

impl Function {
    fn name(self) -> &'static str {
        match self {
            Function::Register => "ioctl_read_msr",
            Function::Node => "ioctl_read_smn",
        }
    }
}

struct Handle(HANDLE);

// SAFETY: a handle is the process's and not a thread's.
unsafe impl Send for Handle {}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: opened by this, and closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

pub struct Driver {
    own: Handle,
    model: Model,
}

impl Driver {
    /// Why not, when it cannot be asked.
    pub fn open(model: Model) -> Result<Driver, Said> {
        let module = match model.maker {
            Maker::Intel => INTEL,
            Maker::Amd => AMD,
            Maker::Other => return Err(Said::NotProvided),
        };
        // SAFETY: a call with a name that outlives it.
        let handle = unsafe {
            CreateFileW(
                w!(r"\\?\GLOBALROOT\Device\PawnIO"),
                (GENERIC_READ | GENERIC_WRITE).0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_FLAGS_AND_ATTRIBUTES(0),
                None,
            )
        };
        let own = Handle(handle.map_err(|_| Said::NoDriver)?);
        // SAFETY: the module outlives the call, which writes nothing.
        let loaded = unsafe {
            let (from, mut long) = (Some(module.as_ptr().cast()), 0);
            let length = module.len() as u32;
            // Without the place for a length Windows may fail, though nothing is written.
            DeviceIoControl(own.0, LOAD, from, length, None, 0, Some(&mut long), None)
        };
        // It refuses a processor that it is not for.
        loaded.map_err(|_| Said::NoDriver)?;
        Ok(Driver { own, model })
    }

    fn ask(&self, function: Function, of: u64) -> Result<u64, Said> {
        let mut question = [0_u8; NAME + 8];
        let name = function.name().as_bytes();
        question[..name.len()].copy_from_slice(name);
        question[NAME..].copy_from_slice(&of.to_le_bytes());
        let (mut answer, mut long) = (0_u64, 0);
        // SAFETY: both are as long as said and outlive the call.
        let done = unsafe {
            DeviceIoControl(
                self.own.0,
                EXECUTE,
                Some(question.as_ptr().cast()),
                question.len() as u32,
                Some((&raw mut answer).cast()),
                size_of_val(&answer) as u32,
                Some(&mut long),
                None,
            )
        };
        match done {
            Ok(()) if long as usize == size_of_val(&answer) => Ok(answer),
            Ok(()) => Err(Said::Unreasonable),
            Err(_) => Err(Said::NoDriver),
        }
    }

    pub fn temperature(&self) -> Said {
        let read = match self.model.maker {
            Maker::Intel if !self.model.has_package => return Said::NotProvided,
            Maker::Intel => self.of_intel(),
            Maker::Amd => self.of_amd(),
            Maker::Other => return Said::NotProvided,
        };
        read.unwrap_or_else(|why| why)
    }

    fn of_intel(&self) -> Result<Said, Said> {
        // Where there are two processors, always the same one is asked.
        // SAFETY: a call by value on this thread, which does nothing else.
        unsafe { SetThreadAffinityMask(GetCurrentThread(), 1) };
        let target = self.ask(Function::Register, sensor::TARGET)?;
        let status = self.ask(Function::Register, sensor::PACKAGE_STATUS)?;
        Ok(sensor::of_intel(status, target))
    }

    fn of_amd(&self) -> Result<Said, Said> {
        // Two steps make one question to it, and all programs that ask it have agreed on this name to take turns.
        let _turn = Turn::take(w!(r"Global\Access_PCI")).ok_or(Said::NoDriver)?;
        let control = self.ask(Function::Node, sensor::CONTROL)?;
        Ok(sensor::of_amd(control, &self.model.name))
    }
}

struct Turn(Handle);

/// Everybody may wait for it and give it back, and nobody but the system and administrators may change who may.
const ALL: PCWSTR = w!("D:(A;;GA;;;SY)(A;;GA;;;BA)(A;;0x00100001;;;WD)");

impl Turn {
    fn take(name: PCWSTR) -> Option<Turn> {
        // Whichever program is first makes it for all of them. With the rights the system gives by itself, one that is run by an
        // administrator could not take its turn. Whoever keeps it for good has nothing of it but that there is no temperature.
        let mut all = PSECURITY_DESCRIPTOR::default();
        // SAFETY: the texts, the structure and the place outlive the calls, and what is made for it is freed once.
        let own = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                ALL,
                SDDL_REVISION_1,
                &mut all,
                None,
            )
            .ok()?;
            let of = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: all.0,
                bInheritHandle: BOOL(0),
            };
            let own = CreateMutexW(Some(&of), false, name);
            LocalFree(Some(HLOCAL(all.0)));
            Handle(own.ok()?)
        };
        // SAFETY: the handle is open. One whose owner is gone is this program's now as well.
        let waited = unsafe { WaitForSingleObject(own.0, 200) }.0;
        matches!(waited, 0 | 0x80).then_some(Turn(own))
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        // SAFETY: taken by this thread.
        let _ = unsafe { ReleaseMutex(self.0 .0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Under a name of its own: the real one may be in use by another program.
    #[test]
    fn a_turn_is_taken_and_given_back() {
        let name = w!(r"Local\FinalTools.SystemMonitor.Turn");
        let first = Turn::take(name).expect("the rights can be read");
        let other = || {
            std::thread::spawn(move || {
                Turn::take(w!(r"Local\FinalTools.SystemMonitor.Turn")).is_some()
            })
        };
        assert!(!other().join().unwrap());
        drop(first);
        assert!(other().join().unwrap());
    }
}
