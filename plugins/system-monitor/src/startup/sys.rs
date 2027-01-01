//! Where Windows keeps what it starts and the switches of it. All that this program ever writes there goes through
//! [`Roots::set`], which writes or removes one switch of the person's own and can write nothing else (SM-REQ-712). Those that
//! are there for every account have [`Roots::set_for_all`], which only the program uses that Windows has asked about (C20).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use windows::core::{Free, HSTRING, PCWSTR, PWSTR};
use windows::Wdk::System::Registry::*;
use windows::Wdk::System::SystemServices::{RtlUpcaseUnicodeChar, KEY_VALUE_PARTIAL_INFORMATION};
use windows::Win32::Foundation::*;
use windows::Win32::Globalization::{MultiByteToWideChar, CP_ACP};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{
    PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_DUPLICATE, TOKEN_QUERY,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock};
use windows::Win32::System::Registry::*;
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows::Win32::System::Threading::{
    CreateMutexW, GetCurrentProcess, OpenProcessToken, ReleaseMutex, WaitForSingleObject,
};
use windows::Win32::UI::Shell::{
    FOLDERID_CommonStartup, FOLDERID_Startup, SHGetKnownFolderPath, KF_FLAG_DONT_VERIFY,
};

use super::switch::{Saved, Task};
use super::{Key, Origin};
use crate::metrics::sys::{lack, refused};
use crate::source::Lack;

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_32: &str = r"Software\Wow6432Node\Microsoft\Windows\CurrentVersion\Run";
const SWITCHES: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";
const POLICIES: &str = r"Software\Microsoft\Windows\CurrentVersion\Policies\Explorer";
const RULES: &str = r"Software\Microsoft\Windows\CurrentVersion\Policies\System";
const TASKS: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\SystemAppData";

/// How the names of the locks begin.
const LOCK: &str = "FinalTools.SystemMonitor";

/// The most of one value that is read. A command is far below, and more is not taken into memory for whoever puts it there.
const MOST: usize = 16 << 20;
/// The most of what is saved for a switch: what is longer is none that is known here.
const MOST_SWITCH: usize = 64 << 10;

/// The registry's own numbers for texts.
pub const TEXT: u32 = 1;
pub const TEXT_WITH_NAMES: u32 = 2;

/// The two halves of the registry and the two folders, or what stands for them in a test.
pub struct Roots {
    user: HKEY,
    machine: HKEY,
    folders: [Option<Vec<u16>>; 2],
    /// Of the lock.
    name: String,
    /// They were loaded and are to be closed.
    is_own: bool,
}

// SAFETY: a key's handle is the process's and not a thread's.
unsafe impl Send for Roots {}
// SAFETY: as above; nothing in it changes.
unsafe impl Sync for Roots {}

impl Drop for Roots {
    fn drop(&mut self) {
        if self.is_own {
            // SAFETY: nothing else closes them.
            unsafe {
                self.user.free();
                self.machine.free();
            }
        }
    }
}

/// Closed when it is dropped.
struct Open(HKEY);

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: nothing else closes it.
        unsafe { self.0.free() };
    }
}

/// A value: its name, its type and its content. None in the place of a content that is longer than what is read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Value {
    pub name: Vec<u16>,
    pub kind: u32,
    pub bytes: Option<Vec<u8>>,
}

fn told(error: WIN32_ERROR) -> Result<(), WIN32_ERROR> {
    match error {
        ERROR_SUCCESS => Ok(()),
        e => Err(e),
    }
}

fn why(error: WIN32_ERROR) -> Lack {
    lack(error.to_hresult())
}

fn open(root: HKEY, path: &str, rights: REG_SAM_FLAGS) -> Result<Option<Open>, WIN32_ERROR> {
    let mut key = HKEY::default();
    let rights = rights | KEY_WOW64_64KEY;
    // SAFETY: all outlive the call.
    let asked = unsafe { RegOpenKeyExW(root, &HSTRING::from(path), None, rights, &mut key) };
    match told(asked) {
        Ok(()) => Ok(Some(Open(key))),
        Err(ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND) => Ok(None),
        Err(e) => Err(e),
    }
}

/// How many values the key has, and when it was last changed.
fn state(key: &Open) -> Result<(u32, FILETIME), WIN32_ERROR> {
    let (mut count, mut at) = (0, FILETIME::default());
    // SAFETY: the two outlive the call.
    let asked = unsafe {
        RegQueryInfoKeyW(
            key.0,
            None,
            None,
            None,
            None,
            None,
            None,
            Some(&mut count),
            None,
            None,
            None,
            Some(&mut at),
        )
    };
    told(asked).map(|()| (count, at))
}

fn all(key: &Open) -> Result<Vec<Value>, WIN32_ERROR> {
    let mut out = Vec::new();
    let mut name = vec![0_u16; 16_384];
    let mut bytes = vec![0_u8; 4096];
    loop {
        let (mut named, mut kind, mut long) = (name.len() as u32, 0, bytes.len() as u32);
        // SAFETY: the buffers are as long as said, and all outlive the call.
        let asked = unsafe {
            RegEnumValueW(
                key.0,
                out.len() as u32,
                Some(PWSTR(name.as_mut_ptr())),
                &mut named,
                None,
                Some(&mut kind),
                Some(bytes.as_mut_ptr()),
                Some(&mut long),
            )
        };
        let long = long as usize;
        let is_known = match asked {
            ERROR_SUCCESS => true,
            ERROR_NO_MORE_ITEMS => return Ok(out),
            ERROR_MORE_DATA if long > bytes.len() && long <= MOST => {
                bytes.resize(long, 0);
                continue;
            }
            // Once more without its content, for the name is not given with too little room.
            ERROR_MORE_DATA => {
                named = name.len() as u32;
                // SAFETY: as above.
                told(unsafe {
                    RegEnumValueW(
                        key.0,
                        out.len() as u32,
                        Some(PWSTR(name.as_mut_ptr())),
                        &mut named,
                        None,
                        Some(&mut kind),
                        None,
                        None,
                    )
                })?;
                false
            }
            e => return Err(e),
        };
        out.push(Value {
            name: name[..named as usize].to_vec(),
            kind,
            bytes: is_known.then(|| bytes[..long].to_vec()),
        });
    }
}

/// All values of a key. While others write to it one may be passed over or come twice, so it is read again then.
fn values(root: HKEY, path: &str) -> Result<Vec<Value>, Lack> {
    let Some(key) = open(root, path, KEY_QUERY_VALUE).map_err(why)? else {
        return Ok(Vec::new());
    };
    for _ in 0..8 {
        let before = state(&key).map_err(why)?;
        let all = all(&key).map_err(why)?;
        if state(&key).map_err(why)? == before && all.len() == before.0 as usize {
            return Ok(all);
        }
    }
    Err(Lack::Unknown)
}

fn keys(root: HKEY, path: &str) -> Result<Vec<Vec<u16>>, Lack> {
    let Some(key) = open(root, path, KEY_ENUMERATE_SUB_KEYS).map_err(why)? else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    let mut name = [0; 256];
    loop {
        let mut long = name.len() as u32;
        // SAFETY: the buffer is as long as said, and all outlive the call.
        let asked = unsafe {
            RegEnumKeyExW(
                key.0,
                out.len() as u32,
                Some(PWSTR(name.as_mut_ptr())),
                &mut long,
                None,
                None,
                None,
                None,
            )
        };
        match told(asked) {
            Ok(()) => out.push(name[..long as usize].to_vec()),
            Err(ERROR_NO_MORE_ITEMS) => return Ok(out),
            Err(e) => return Err(why(e)),
        }
    }
}

/// The name as Windows' own calls take it: whole, whatever is in it.
fn counted(name: &[u16]) -> Result<UNICODE_STRING, NTSTATUS> {
    let long = u16::try_from(name.len() * 2).map_err(|_| STATUS_NAME_TOO_LONG)?;
    Ok(UNICODE_STRING {
        Length: long,
        MaximumLength: long,
        Buffer: PWSTR(name.as_ptr().cast_mut()),
    })
}

fn handle(key: &Open) -> HANDLE {
    HANDLE(key.0 .0)
}

/// The type of the value and its content, of which no more than `most` is read.
fn value(key: &Open, name: &[u16], most: usize) -> Result<Option<Value>, NTSTATUS> {
    let named = counted(name)?;
    // Where the content begins.
    const HEAD: usize = std::mem::offset_of!(KEY_VALUE_PARTIAL_INFORMATION, Data);
    // On a boundary for the numbers at its beginning.
    let mut buffer = vec![0_u64; 64];
    loop {
        let mut long = 0;
        // SAFETY: the buffer is as long as said; all outlive the call.
        let asked = unsafe {
            NtQueryValueKey(
                handle(key),
                &named,
                KeyValuePartialInformation,
                Some(buffer.as_mut_ptr().cast()),
                size_of_val(&buffer[..]) as u32,
                &mut long,
            )
        };
        match asked {
            STATUS_OBJECT_NAME_NOT_FOUND => return Ok(None),
            STATUS_SUCCESS | STATUS_BUFFER_OVERFLOW => {}
            e => return Err(e),
        }
        // SAFETY: at least that is there, on its boundary.
        let of = unsafe { &*buffer.as_ptr().cast::<KEY_VALUE_PARTIAL_INFORMATION>() };
        let (kind, content) = (of.Type, of.DataLength as usize);
        let found = |bytes| Value {
            name: name.to_vec(),
            kind,
            bytes,
        };
        if content > most {
            return Ok(Some(found(None)));
        }
        if asked == STATUS_BUFFER_OVERFLOW {
            buffer.resize((HEAD + content).div_ceil(8), 0);
            continue;
        }
        // SAFETY: all of the content is there, as Windows has just said.
        let bytes =
            unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>().add(HEAD), content) };
        return Ok(Some(found(Some(bytes.to_vec()))));
    }
}

/// The name as Windows compares two of them (SM-REQ-705).
pub fn caseless(name: &[u16]) -> Arc<[u16]> {
    // SAFETY: a call by value.
    name.iter()
        .map(|u| unsafe { RtlUpcaseUnicodeChar(*u) })
        .collect()
}

/// Where the switches for a place are.
fn switches(of: Origin) -> Option<String> {
    let name = match of {
        Origin::UserRun | Origin::MachineRun => "Run",
        Origin::MachineRun32 => "Run32",
        Origin::UserFolder | Origin::MachineFolder => "StartupFolder",
        Origin::Tasks => return None,
    };
    Some(format!(r"{SWITCHES}\{name}"))
}

/// The number of a rule. None when there is none, and Some(None) when what is there is no number.
fn rule(root: HKEY, path: &str, name: &str) -> Result<Option<Option<u32>>, Lack> {
    let Some(key) = open(root, path, KEY_QUERY_VALUE).map_err(why)? else {
        return Ok(None);
    };
    dword(&key, name)
}

/// None where there is nothing, and Some(None) where something is that is no number.
fn dword(key: &Open, name: &str) -> Result<Option<Option<u32>>, Lack> {
    let name: Vec<u16> = name.encode_utf16().collect();
    let of = value(key, &name, 8).map_err(|_| Lack::Unknown)?;
    Ok(of.map(|of| {
        let bytes = of.bytes.filter(|_| of.kind == REG_DWORD.0)?;
        Some(u32::from_le_bytes(bytes.try_into().ok()?))
    }))
}

/// Whether a rule of an organization settles something in place of the person.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Rule {
    #[default]
    None,
    Settles,
    /// It cannot be read, or says something nobody knows.
    Unsure,
}

/// The rules for each kind of tasks of packages (SM-REQ-727).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ruled {
    /// Those of programs that may do whatever the person may.
    pub full: Rule,
    pub other: Rule,
}

/// What the rules of an organization have Windows pass over (SM-REQ-730).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Passed {
    pub user_run: bool,
    pub machine_run: bool,
}

/// The one lock of a scope, for as long as something is changed there (SM-REQ-717). It belongs to the thread that has it.
pub struct Held(HANDLE);

impl Drop for Held {
    fn drop(&mut self) {
        // SAFETY: this thread has it, and nothing else closes it.
        unsafe {
            let _ = ReleaseMutex(self.0);
            self.0.free();
        }
    }
}

impl Roots {
    /// Those of Windows, for the account this process runs as.
    pub fn of_windows() -> Roots {
        let folder = |of| {
            // SAFETY: Windows' own text, which is copied before it is freed, once. Nothing is opened for it.
            unsafe {
                let path = SHGetKnownFolderPath(of, KF_FLAG_DONT_VERIFY, None).ok()?;
                let copy = path.as_wide().to_vec();
                CoTaskMemFree(Some(path.0.cast()));
                Some(copy)
            }
        };
        Roots {
            user: HKEY_CURRENT_USER,
            machine: HKEY_LOCAL_MACHINE,
            folders: [folder(&FOLDERID_Startup), folder(&FOLDERID_CommonStartup)],
            name: "startup".into(),
            is_own: false,
        }
    }

    /// Some that Windows knows nothing of, in a folder of a test: nothing in them is ever started.
    #[cfg(any(test, feature = "trial"))]
    pub fn apart(folder: &std::path::Path) -> Roots {
        let units = |path: std::path::PathBuf| path.to_string_lossy().encode_utf16().collect();
        let mut root = HKEY::default();
        let hive = HSTRING::from(folder.join("registry").as_path());
        // SAFETY: all outlive the calls; the root is closed once its two halves are open.
        let [user, machine] = unsafe {
            let loaded = RegLoadAppKeyW(&hive, &mut root, KEY_ALL_ACCESS.0, 0, None);
            assert_eq!(loaded, ERROR_SUCCESS, "a hive for a test");
            let root = Open(root);
            ["user", "machine"].map(|half| create(root.0, half).expect("a key for a test"))
        };
        let folders = ["user", "machine"].map(|of| {
            let folder = folder.join(of);
            let _ = std::fs::create_dir_all(&folder);
            Some(units(folder))
        });
        use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
        let number = BuildHasherDefault::<DefaultHasher>::default().hash_one(folder);
        Roots {
            user,
            machine,
            folders,
            name: format!("startup-test-{number:x}"),
            is_own: true,
        }
    }

    fn root(&self, of: Origin) -> HKEY {
        match of.is_machine() {
            true => self.machine,
            false => self.user,
        }
    }

    /// The path of the folder, or None when Windows does not say it.
    pub fn folder(&self, of: Origin) -> Option<&[u16]> {
        let [user, machine] = &self.folders;
        match of {
            Origin::UserFolder => user.as_deref(),
            Origin::MachineFolder => machine.as_deref(),
            _ => None,
        }
    }

    fn run(of: Origin) -> Option<&'static str> {
        match of {
            Origin::UserRun | Origin::MachineRun => Some(RUN),
            Origin::MachineRun32 => Some(RUN_32),
            _ => None,
        }
    }

    /// Where it is, as people write it.
    pub fn at(&self, of: Origin) -> Vec<u16> {
        let root = if of.is_machine() { "HKLM" } else { "HKCU" };
        match Roots::run(of) {
            Some(run) => format!(r"{root}\{run}").encode_utf16().collect(),
            None => self.folder(of).unwrap_or_default().to_vec(),
        }
    }

    /// What is in one of the keys of the registry.
    pub fn values(&self, of: Origin) -> Result<Vec<Value>, Lack> {
        let run = Roots::run(of).ok_or(Lack::Unknown)?;
        values(self.root(of), run)
    }

    /// The one with that name as it is now. The number of the error when that is not known.
    pub fn value(&self, key: &Key) -> Result<Option<Value>, i32> {
        let run = Roots::run(key.origin).ok_or(0)?;
        let Some(open) = open(self.root(key.origin), run, KEY_QUERY_VALUE).map_err(number)? else {
            return Ok(None);
        };
        value(&open, &key.name, MOST).map_err(|e| e.0)
    }

    /// Its switch as it is now.
    pub fn saved(&self, key: &Key) -> Result<Saved, i32> {
        self.all_saved(key.origin)?.of(&key.name)
    }

    /// The switches of all that are in one place.
    pub fn all_saved(&self, of: Origin) -> Result<Switches, i32> {
        let path = switches(of).ok_or(0)?;
        let key = open(self.root(of), &path, KEY_QUERY_VALUE).map_err(number)?;
        Ok(Switches(key))
    }

    /// The one thing that is ever written. Only for what is the person's own.
    pub fn set(&self, key: &Key, to: &Saved) -> Result<(), i32> {
        match key.origin.is_own() {
            true => self.switch(key, to),
            false => Err(number(ERROR_ACCESS_DENIED)),
        }
    }

    /// The same for what is there for every account. Without the rights of an administrator Windows refuses it.
    pub fn set_for_all(&self, key: &Key, to: &Saved) -> Result<(), i32> {
        match key.origin.is_machine() {
            true => self.switch(key, to),
            false => Err(number(ERROR_ACCESS_DENIED)),
        }
    }

    fn switch(&self, key: &Key, to: &Saved) -> Result<(), i32> {
        let root = self.root(key.origin);
        let path = switches(key.origin).ok_or(ERROR_ACCESS_DENIED);
        let path = path.map_err(number)?;
        let open = match open(root, &path, KEY_SET_VALUE).map_err(number)? {
            Some(open) => open,
            None if *to == Saved::None => return Ok(()),
            // As Windows does when the first is switched.
            None => Open(create(root, &path).map_err(number)?),
        };
        let name = counted(&key.name).map_err(|e| e.0)?;
        // SAFETY: all outlive the calls.
        let done = unsafe {
            match to {
                Saved::None => match NtDeleteValueKey(handle(&open), &name) {
                    STATUS_OBJECT_NAME_NOT_FOUND => STATUS_SUCCESS,
                    done => done,
                },
                Saved::Value(kind, bytes) => NtSetValueKey(
                    handle(&open),
                    &name,
                    None,
                    *kind,
                    Some(bytes.as_ptr().cast()),
                    bytes.len() as u32,
                ),
            }
        };
        done.is_ok().then_some(()).ok_or(done.0)
    }

    /// Has the switches of that place on the disk, so that nothing that is written later is there before them.
    pub fn flush(&self, of: Origin) -> bool {
        let Some(path) = switches(of) else {
            return false;
        };
        match open(self.root(of), &path, KEY_QUERY_VALUE) {
            // SAFETY: the key is open.
            Ok(Some(key)) => unsafe { RegFlushKey(key.0) == ERROR_SUCCESS },
            Ok(None) => true,
            Err(_) => false,
        }
    }

    pub fn passed(&self) -> Passed {
        let is_set = |root, name| match rule(root, POLICIES, name) {
            Ok(Some(Some(number))) => number != 0,
            _ => false,
        };
        Passed {
            user_run: is_set(self.user, "DisableCurrentUserRun"),
            machine_run: is_set(self.machine, "DisableLocalMachineRun"),
        }
    }

    /// Windows has 2 for the first of a kind when it is left to each person, and nobody is asked with 0 for off and 1 for on.
    /// With 0 for the second all of them are off too.
    pub fn ruled(&self) -> Ruled {
        let of = |enable, support| {
            let enable = rule(self.machine, RULES, enable);
            let support = rule(self.machine, RULES, support);
            match (enable, support) {
                (Ok(Some(Some(0 | 1))), _) | (_, Ok(Some(Some(0)))) => Rule::Settles,
                (Ok(None | Some(Some(2))), Ok(None | Some(Some(1)))) => Rule::None,
                _ => Rule::Unsure,
            }
        };
        Ruled {
            full: of(
                "EnableFullTrustStartupTasks",
                "SupportFullTrustStartupTasks",
            ),
            other: of("EnableUwpStartupTasks", "SupportUwpStartupTasks"),
        }
    }

    /// The families of the packages that Windows has something of.
    pub fn families(&self) -> Result<Vec<Vec<u16>>, Lack> {
        keys(self.user, TASKS)
    }

    /// The full name of the family's package, as it is written down beside its tasks.
    pub fn package(&self, family: &str) -> Option<String> {
        let key = open(
            self.user,
            &format!(r"{TASKS}\{family}\Schemas"),
            KEY_QUERY_VALUE,
        )
        .ok()??;
        let name: Vec<u16> = "PackageFullName".encode_utf16().collect();
        let of = value(&key, &name, 1 << 10).ok()??;
        let bytes = of.bytes.filter(|_| of.kind == REG_SZ.0)?;
        let units = bytes.as_chunks::<2>().0.iter();
        let units: Vec<u16> = units.map(|b| u16::from_le_bytes(*b)).collect();
        Some(String::from_utf16_lossy(&units))
    }

    /// The tasks of the family that Windows has a state of, and how each is.
    pub fn tasks(&self, family: &[u16]) -> Result<Vec<(String, Task)>, Lack> {
        let family = String::from_utf16_lossy(family);
        let mut out = Vec::new();
        for task in keys(self.user, &format!(r"{TASKS}\{family}"))? {
            let task = String::from_utf16_lossy(&task);
            let path = format!(r"{TASKS}\{family}\{task}");
            let Some(key) = open(self.user, &path, KEY_QUERY_VALUE).map_err(why)? else {
                continue;
            };
            // Other keys are there too, and only those of tasks have this.
            if let Some(state) = dword(&key, "State")? {
                out.push((task, Task::of(state, dword(&key, "ShowNotification")?)));
            }
        }
        Ok(out)
    }

    /// Waits for whoever changes something in the person's scope, in any window of the account. None when that takes
    /// longer; the number of the error when there is no telling.
    pub fn hold(&self, wait: Duration) -> Result<Option<Held>, i32> {
        let sid = crate::system::account().map_err(|e| e.code().0)?;
        // For the account from any of its rights, as `system::claim` has it.
        let rights = HSTRING::from(format!("D:(A;;GA;;;{sid})S:(ML;;NW;;;ME)"));
        let name = HSTRING::from(format!(r"Global\{LOCK}-{}-{sid}", self.name));
        // SAFETY: the descriptor is freed once, after the call that reads it; all else lives through its call.
        let mutex = unsafe {
            let mut descriptor = PSECURITY_DESCRIPTOR::default();
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                &rights,
                SDDL_REVISION_1,
                &mut descriptor,
                None,
            )
            .map_err(|e| e.code().0)?;
            let attributes = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: descriptor.0,
                bInheritHandle: false.into(),
            };
            let made = CreateMutexW(Some(&attributes), false, &name);
            LocalFree(Some(HLOCAL(descriptor.0)));
            made.map_err(|e| e.code().0)?
        };
        // SAFETY: the handle is open.
        match unsafe { WaitForSingleObject(mutex, wait.as_millis() as u32) } {
            // One that had it was ended: it holds nothing up any more.
            WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(Some(Held(mutex))),
            other => {
                let mut mutex = mutex;
                // SAFETY: nothing else closes it, and this thread does not have it.
                unsafe { mutex.free() };
                match other {
                    WAIT_TIMEOUT => Ok(None),
                    _ => Err(-1),
                }
            }
        }
    }

    /// Puts something there to be started, or takes it away: never in what is Windows' own.
    #[cfg(any(test, feature = "trial"))]
    pub fn plant(&self, key: &Key, of: Option<(u32, &[u8])>) {
        assert!(self.is_own);
        let run = Roots::run(key.origin).unwrap();
        self.write(key.origin, run, &key.name, of);
    }

    /// The same for a switch, as if Windows' settings or another program had set it.
    #[cfg(any(test, feature = "trial"))]
    pub fn turn(&self, key: &Key, of: Option<(u32, &[u8])>) {
        assert!(self.is_own);
        self.write(key.origin, &switches(key.origin).unwrap(), &key.name, of);
    }

    #[cfg(any(test, feature = "trial"))]
    fn write(&self, origin: Origin, path: &str, name: &[u16], of: Option<(u32, &[u8])>) {
        let open = Open(create(self.root(origin), path).unwrap());
        let name = counted(name).unwrap();
        // SAFETY: all outlive the calls.
        let done = unsafe {
            match of {
                Some((kind, bytes)) => NtSetValueKey(
                    handle(&open),
                    &name,
                    None,
                    kind,
                    Some(bytes.as_ptr().cast()),
                    bytes.len() as u32,
                ),
                None => NtDeleteValueKey(handle(&open), &name),
            }
        };
        assert!(done.is_ok(), "{done:?}");
    }
}

fn number(error: WIN32_ERROR) -> i32 {
    error.0 as i32
}

fn create(root: HKEY, path: &str) -> Result<HKEY, WIN32_ERROR> {
    let mut key = HKEY::default();
    // SAFETY: all outlive the call.
    let made = unsafe {
        RegCreateKeyExW(
            root,
            &HSTRING::from(path),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_QUERY_VALUE | KEY_SET_VALUE | KEY_CREATE_SUB_KEY | KEY_WOW64_64KEY,
            None,
            &mut key,
            None,
        )
    };
    told(made).map(|()| key)
}

/// A text in the letters of this computer's language, as older programs write them.
pub fn letters(bytes: &[u8]) -> Vec<u16> {
    let mut out = vec![0; bytes.len()];
    // SAFETY: both outlive the call. There are never more units than bytes.
    let long = unsafe { MultiByteToWideChar(CP_ACP, Default::default(), bytes, Some(&mut out)) };
    out.truncate(long.max(0) as usize);
    out
}

/// The most units of a command: what Windows takes for one.
const MOST_PUT: usize = 32_767;

/// What the names between `%` stand for when the person signs in.
#[derive(Default)]
pub struct Names(HashMap<Arc<[u16]>, Vec<u16>>);

impl Names {
    pub fn now() -> Names {
        let mut out = Names::default();
        let (mut token, mut block) = (HANDLE::default(), std::ptr::null_mut());
        let rights = TOKEN_QUERY | TOKEN_DUPLICATE;
        // SAFETY: the block is Windows' own, texts one after the other each with a 0 at its end, and one more behind the
        // last. All are copied before it is freed, once, as the token is.
        unsafe {
            if OpenProcessToken(GetCurrentProcess(), rights, &mut token).is_err() {
                return out;
            }
            let made = CreateEnvironmentBlock(&mut block, Some(token), false);
            token.free();
            if made.is_err() {
                return out;
            }
            let mut at = PCWSTR(block.cast_const().cast());
            while *at.0 != 0 {
                let of = at.as_wide();
                // One that begins with it is none that has a name.
                if let Some(end) = of.iter().skip(1).position(|u| *u == u16::from(b'=')) {
                    out.0.insert(caseless(&of[..=end]), of[end + 2..].to_vec());
                }
                at = PCWSTR(at.0.add(of.len() + 1));
            }
            let _ = DestroyEnvironmentBlock(block);
        }
        out
    }

    #[cfg(test)]
    pub fn of(all: &[(&str, &str)]) -> Names {
        let units = |text: &str| text.encode_utf16().collect::<Vec<_>>();
        let all = all.iter().map(|(n, v)| (caseless(&units(n)), units(v)));
        Names(all.collect())
    }

    /// The text with what they stand for. A name nobody has given stays as it is. None for one that would be longer than
    /// Windows takes for a command: a short name may stand for much, as often as somebody likes.
    pub fn put_into(&self, text: &[u16]) -> Option<Vec<u16>> {
        const PERCENT: u16 = b'%' as u16;
        let mut out = Vec::new();
        let mut rest = text;
        while let Some(at) = rest.iter().position(|u| *u == PERCENT) {
            if out.len() + at > MOST_PUT {
                return None;
            }
            out.extend(&rest[..at]);
            rest = &rest[at..];
            let end = rest[1..].iter().position(|u| *u == PERCENT);
            match end.map(|end| (end, self.0.get(&caseless(&rest[1..=end])))) {
                Some((end, Some(value))) => {
                    out.extend(value);
                    rest = &rest[end + 2..];
                }
                Some((end, None)) => {
                    out.extend(&rest[..=end]);
                    rest = &rest[end + 1..];
                }
                None => break,
            }
        }
        if out.len() + rest.len() > MOST_PUT {
            return None;
        }
        out.extend(rest);
        Some(out)
    }
}

/// The switches of one place. There is no key as long as none was ever set.
pub struct Switches(Option<Open>);

impl Switches {
    pub fn of(&self, name: &[u16]) -> Result<Saved, i32> {
        let Some(key) = &self.0 else {
            return Ok(Saved::None);
        };
        Ok(match value(key, name, MOST_SWITCH).map_err(|e| e.0)? {
            Some(of) => Saved::Value(of.kind, of.bytes.unwrap_or_default()),
            None => Saved::None,
        })
    }
}

/// Now, in tenths of microseconds since 1601, as Windows writes when something was switched off.
pub fn now() -> u64 {
    // SAFETY: a call by value.
    let at = unsafe { GetSystemTimeAsFileTime() };
    u64::from(at.dwHighDateTime) << 32 | u64::from(at.dwLowDateTime)
}

/// Why it was refused, by the number Windows gave.
pub fn is_refusal(code: i32) -> bool {
    code == number(ERROR_ACCESS_DENIED) || code == STATUS_ACCESS_DENIED.0
}

/// The same as a reason to show.
pub fn lack_by(code: i32) -> Lack {
    match is_refusal(code) {
        true => refused(),
        false => Lack::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::super::switch::{off, Switch, ON};
    use super::*;
    use crate::disk::tests::Temp;

    fn units(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    #[test]
    fn values_come_with_whatever_name_and_type_they_have() {
        let temp = Temp::new();
        let roots = Roots::apart(&temp.0);
        assert_eq!(roots.values(Origin::UserRun), Ok(vec![]));
        let long = "n".repeat(16_383);
        let mut all = vec![
            ("", TEXT, vec![1, 2]),
            ("a", TEXT, vec![0; 5000]),
            ("a\0b", TEXT_WITH_NAMES, vec![]),
            ("a\u{200b}", 4, vec![1, 0, 0, 0]),
            (&long, 3, vec![7; 100]),
        ];
        for (name, kind, bytes) in &all {
            let key = Key::new(Origin::UserRun, &units(name));
            roots.plant(&key, Some((*kind, bytes)));
            let found = roots.value(&key).unwrap().unwrap();
            assert_eq!((found.kind, found.bytes.as_ref()), (*kind, Some(bytes)));
        }
        let mut found = roots.values(Origin::UserRun).unwrap();
        found.sort_by(|a, b| a.name.cmp(&b.name));
        all.sort_by_key(|(name, ..)| units(name));
        assert_eq!(found.len(), all.len());
        for (found, (name, kind, bytes)) in found.iter().zip(all) {
            assert_eq!((&found.name, found.kind), (&units(name), kind));
            assert_eq!(found.bytes.as_ref(), Some(&bytes));
        }
        assert_eq!(roots.values(Origin::MachineRun), Ok(vec![]));
        let gone = Key::new(Origin::UserRun, &units("b"));
        assert_eq!(roots.value(&gone), Ok(None));
    }

    #[test]
    fn one_switch_is_set_and_no_other() {
        let temp = Temp::new();
        let roots = Roots::apart(&temp.0);
        let [a, b] = ["a", "a\0b"].map(|n| Key::new(Origin::UserRun, &units(n)));
        assert_eq!(roots.saved(&a), Ok(Saved::None));
        roots.set(&a, &Saved::None).unwrap();
        roots.set(&a, &Saved::of(&off(5))).unwrap();
        roots.set(&b, &Saved::of(&ON)).unwrap();
        assert_eq!(roots.saved(&a).unwrap().switch(), Switch::Off);
        assert_eq!(roots.saved(&b).unwrap(), Saved::of(&ON));
        // Whatever the letters are, as Windows has it.
        let upper = Key::new(Origin::UserRun, &units("A"));
        assert_eq!(roots.saved(&upper), roots.saved(&a));
        assert!(roots.flush(Origin::UserRun));
        roots.set(&a, &Saved::None).unwrap();
        assert_eq!(roots.saved(&a), Ok(Saved::None));
        assert_eq!(roots.saved(&b).unwrap(), Saved::of(&ON));
    }

    /// One that is saved in a way nobody knows is not taken for one that is not saved (SM-REQ-704).
    #[test]
    fn a_task_whose_state_is_no_number_is_not_left_out() {
        let temp = Temp::new();
        let roots = Roots::apart(&temp.0);
        const NUMBER: u32 = REG_DWORD.0;
        let two = [2, 0, 0, 0];
        let all: [(&str, &str, u32, &[u8]); 8] = [
            ("Fine", "State", NUMBER, &two),
            ("Long", "State", NUMBER, &[2, 0, 0, 0, 0]),
            ("None", "Other", NUMBER, &two),
            ("Short", "State", NUMBER, &[2]),
            ("Text", "State", TEXT, &two),
            ("Vast", "State", 3, &[2; 100]),
            ("Waits", "State", NUMBER, &two),
            ("Waits", "ShowNotification", TEXT, &two),
        ];
        for (task, name, kind, bytes) in all {
            let path = format!(r"{TASKS}\Family\{task}");
            roots.write(Origin::Tasks, &path, &units(name), Some((kind, bytes)));
        }
        let mut found = roots.tasks(&units("Family")).unwrap();
        found.sort_by(|a, b| a.0.cmp(&b.0));
        let found: Vec<_> = found.iter().map(|(id, task)| (&id[..], *task)).collect();
        let expected = [
            ("Fine", Task::On),
            ("Long", Task::Unsure),
            ("Short", Task::Unsure),
            ("Text", Task::Unsure),
            ("Vast", Task::Unsure),
            ("Waits", Task::Unsure),
        ];
        assert_eq!(found, expected);
    }

    #[test]
    fn names_stand_for_what_they_are_given() {
        let names = Names::of(&[("ProgramFiles", r"C:\Program Files"), ("a", "1")]);
        let of = |text: &str| String::from_utf16(&names.put_into(&units(text)).unwrap()).unwrap();
        assert_eq!(of(r"%programfiles%\x"), r"C:\Program Files\x");
        assert_eq!(of("%none%A%a%%"), "%none1a%%");
        assert_eq!(of("50% %A%"), "50% 1");
        assert_eq!(of("100%"), "100%");
        assert_eq!(of("%%a%"), "%1");
        let long = "x".repeat(1000);
        let names_of_long = Names::of(&[("long", &long)]);
        let times = |n: usize| names_of_long.put_into(&units(&"%long%".repeat(n)));
        assert_eq!(times(32).unwrap().len(), 32_000);
        assert_eq!((times(33), times(100_000)), (None, None));
        let now = Names::now();
        let windows = String::from_utf16(&now.put_into(&units("%SystemRoot%")).unwrap()).unwrap();
        assert_eq!(
            windows.to_lowercase(),
            std::env::var("SystemRoot").unwrap().to_lowercase()
        );
    }

    #[test]
    fn nothing_of_the_whole_computer_is_ever_switched() {
        let temp = Temp::new();
        let roots = Roots::apart(&temp.0);
        for of in Origin::ALL.into_iter().filter(|o| !o.is_own()) {
            let key = Key::new(of, &units("a"));
            assert!(roots.set(&key, &Saved::of(&off(1))).is_err());
            assert!(roots.set(&key, &Saved::None).is_err());
        }
    }

    #[test]
    fn one_after_the_other_changes_something() {
        let temp = Temp::new();
        let roots = Arc::new(Roots::apart(&temp.0));
        let held = roots.hold(Duration::ZERO).unwrap().unwrap();
        let other = roots.clone();
        let hold = move |wait| {
            let other = other.clone();
            std::thread::spawn(move || other.hold(wait).unwrap().is_some())
        };
        assert!(!hold(Duration::from_millis(20)).join().unwrap());
        let waiting = hold(Duration::from_secs(20));
        drop(held);
        assert!(waiting.join().unwrap());
        // Whoever ends without giving it back holds up nobody.
        let last = roots.clone();
        std::thread::spawn(move || std::mem::forget(last.hold(Duration::ZERO).unwrap().unwrap()))
            .join()
            .unwrap();
        assert!(roots.hold(Duration::ZERO).unwrap().is_some());
    }

    #[test]
    fn the_rules_of_an_organization_are_seen() {
        let temp = Temp::new();
        let roots = Roots::apart(&temp.0);
        assert_eq!(roots.passed(), Passed::default());
        let name = units("DisableLocalMachineRun");
        let of = Some((REG_DWORD.0, &[1, 0, 0, 0][..]));
        roots.write(Origin::MachineRun, POLICIES, &name, of);
        let expected = Passed {
            user_run: false,
            machine_run: true,
        };
        assert_eq!(roots.passed(), expected);
        assert_eq!(roots.ruled(), Ruled::default());
        let (kind, other) = (REG_DWORD.0, Rule::None);
        let all: [(u32, &[u8], Rule); 6] = [
            (kind, &[0; 4], Rule::Settles),
            (kind, &[1, 0, 0, 0], Rule::Settles),
            (kind, &[3, 0, 0, 0], Rule::Unsure),
            (kind, &[0], Rule::Unsure),
            (TEXT, &[0; 4], Rule::Unsure),
            (kind, &[2, 0, 0, 0], Rule::None),
        ];
        for (kind, bytes, full) in all {
            let name = units("EnableFullTrustStartupTasks");
            roots.write(Origin::MachineRun, RULES, &name, Some((kind, bytes)));
            assert_eq!(roots.ruled(), Ruled { full, other });
        }
        for (number, full) in [(0, Rule::Settles), (2, Rule::Unsure), (1, Rule::None)] {
            let name = units("SupportFullTrustStartupTasks");
            let of = Some((kind, &[number, 0, 0, 0][..]));
            roots.write(Origin::MachineRun, RULES, &name, of);
            assert_eq!(roots.ruled(), Ruled { full, other });
        }
        let name = units("EnableUwpStartupTasks");
        let of = Some((REG_DWORD.0, &[0, 0, 0, 0][..]));
        roots.write(Origin::MachineRun, RULES, &name, of);
        let (full, other) = (Rule::None, Rule::Settles);
        assert_eq!(roots.ruled(), Ruled { full, other });
    }
}
