//! FinalTools, which started this program, found and brought up again.

use std::ffi::OsString;
use std::mem::size_of;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::process::Command;

use windows::core::PWSTR;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;

/// The process that started this one, and its program.
pub fn host() -> Option<(u32, PathBuf)> {
    // SAFETY: the list says how long each entry is, which lives through the calls, and each handle is closed when it is
    // dropped. At most `length` characters are written to `path`.
    unsafe {
        let all = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let list = OwnedHandle::from_raw_handle(all.0);
        let all = HANDLE(list.as_raw_handle());
        let mut one = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut there = Process32FirstW(all, &mut one).is_ok();
        while there && one.th32ProcessID != std::process::id() {
            there = Process32NextW(all, &mut one).is_ok();
        }
        let id = there.then_some(one.th32ParentProcessID)?;
        let parent = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id).ok()?;
        let parent = OwnedHandle::from_raw_handle(parent.0);
        let mut path = [0u16; 1024];
        let mut length = path.len() as u32;
        let (of, to) = (HANDLE(parent.as_raw_handle()), PWSTR(path.as_mut_ptr()));
        QueryFullProcessImageNameW(of, PROCESS_NAME_WIN32, to, &mut length).ok()?;
        Some((id, OsString::from_wide(&path[..length as usize]).into()))
    }
}

/// Brings its input window up, as starting it a second time does. `folder` is the plug-in's. Whether it was started.
pub fn summon(host: &Path, folder: &Path) -> bool {
    if !host.is_file() {
        return false;
    }
    let mut command = Command::new(host);
    // The plug-in's folder is in `plugin-data` in FinalTools' own. Told of the one it uses anyway it would take
    // itself for a run for work on it.
    let data = folder.parent().and_then(Path::parent);
    let usual = std::env::var_os("LOCALAPPDATA")
        .map(|local| Path::new(&local).join("FinalTools").join("launcher"));
    if let Some(data) = data.filter(|d| Some(*d) != usual.as_deref()) {
        command.arg("--data-dir").arg(data);
    }
    let Ok(child) = command.spawn() else {
        return false;
    };
    // SAFETY: takes no pointer.
    let _ = unsafe { AllowSetForegroundWindow(child.id()) };
    true
}
