//! Opens a file with the program it belongs to. That is done by a process of its own, for three reasons: it may take any time,
//! it runs what others have added to Windows, and it is outside of the job that ends what this program started, so that what
//! it opens stays.

use std::ffi::{OsStr, OsString};
use std::io::{self, Read, Write};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};

use windows::core::PCWSTR;
use windows::Win32::System::Com::{
    CoInitializeEx, CoTaskMemFree, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use crate::desk::{Subject, What};
use crate::kinds::{self, Kind};
use crate::system::{is_risky, wide};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    /// With what Windows opens it with.
    Open,
    /// With what the person picks.
    With,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum Came {
    /// It was opened; or Windows asked what with, and does not say what was picked, or whether anything was.
    Done = 0,
    Failed = 1,
    /// It would run, so it was left alone.
    Program = 2,
}

/// Whether the button is there. What it leads to is looked at when it is pressed.
pub fn may(subject: &Subject) -> Kind {
    match subject.what {
        What::File => kinds::of(&subject.name, is_risky),
        What::Folder | What::Other => Kind::Plain,
    }
}

/// Starts `program` with `argument` to open it, and waits for that. Not on a thread that has windows.
pub fn open(program: &Path, argument: &str, how: How, subject: &Subject) -> Came {
    let tried = || -> io::Result<Came> {
        const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let start = |flags| {
            Command::new(program)
                .arg(argument)
                .arg(if how == How::With { "with" } else { "open" })
                .arg(if subject.what == What::File {
                    "file"
                } else {
                    "other"
                })
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(CREATE_NO_WINDOW | flags)
                .spawn()
        };
        // Whoever started this program may not let anything out.
        let mut process = start(CREATE_BREAKAWAY_FROM_JOB).or_else(|_| start(0))?;
        // Not in the arguments, which everyone on the computer can read.
        let name = match &subject.path {
            Some(path) => path.clone(),
            None => OsString::from_wide(&subject.id),
        };
        let name: Vec<u8> = name.encode_wide().flat_map(u16::to_le_bytes).collect();
        let sent = process.stdin.take().map(|mut to| to.write_all(&name));
        let ended = process.wait()?.code();
        sent.transpose()?;
        Ok(match ended {
            Some(0) => Came::Done,
            Some(2) => Came::Program,
            _ => Came::Failed,
        })
    };
    tried().unwrap_or(Came::Failed)
}

/// The whole of that process's `main`.
pub fn run(arguments: &[OsString]) -> ! {
    let is = |n: usize, what: &str| arguments.get(n).is_some_and(|a| a == what);
    let mut name = Vec::new();
    let read = io::stdin().read_to_end(&mut name);
    let units = name.as_chunks::<2>().0.iter();
    let name: Vec<u16> = units.map(|&unit| u16::from_le_bytes(unit)).collect();
    let came = match read {
        Ok(_) if !name.is_empty() && !name.contains(&0) => {
            let name = OsString::from_wide(&name);
            if is(1, "file") && would_run(Path::new(&name)) {
                Came::Program
            } else {
                let how = if is(0, "with") { How::With } else { How::Open };
                ask(how, &name)
            }
        }
        _ => Came::Failed,
    };
    std::process::exit(came as i32)
}

/// By its name, and by that of what it leads to.
fn would_run(path: &Path) -> bool {
    let mut path = path.to_path_buf();
    for _ in 0..32 {
        let name = path.file_name().unwrap_or(path.as_os_str());
        if kinds::of(name, is_risky) != Kind::Plain {
            return true;
        }
        // It says where that is without going there.
        let Ok(target) = std::fs::read_link(&path) else {
            return false;
        };
        path = path.parent().map_or(target.clone(), |p| p.join(&target));
    }
    true
}

fn ask(how: How, name: &OsStr) -> Came {
    let name = wide(name);
    let name = PCWSTR(name.as_ptr());
    // SAFETY: the names end with a 0 and outlive the calls, the structures say how long they are, and the list is freed.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        if how == How::With {
            let what = OPENASINFO {
                pcszFile: name,
                pcszClass: PCWSTR::null(),
                oaifInFlags: OAIF_EXEC,
            };
            return came(SHOpenWithDialog(None, &what).is_ok());
        }
        // Windows' own words about what went wrong would come in a window of their own. What it asks before it opens
        // something, it asks still.
        let mut what = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            nShow: SW_SHOWNORMAL.0,
            ..SHELLEXECUTEINFOW::default()
        };
        // By its place among all there is, which has no limit to its length, and is all that some have.
        let mut list = std::ptr::null_mut();
        if SHParseDisplayName(name, None, &mut list, 0, None).is_err() {
            return Came::Failed;
        }
        what.fMask |= SEE_MASK_IDLIST;
        what.lpIDList = list.cast();
        let done = ShellExecuteExW(&mut what).is_ok();
        CoTaskMemFree(Some(list.cast_const().cast()));
        came(done)
    }
}

fn came(done: bool) -> Came {
    if done {
        Came::Done
    } else {
        Came::Failed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_leads_to_a_program_is_one() {
        let folder = std::env::temp_dir().join(format!("preview-open-{}", std::process::id()));
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("a.txt"), "").unwrap();
        assert!(!would_run(&folder.join("a.txt")));
        assert!(!would_run(&folder.join("missing.txt")));
        assert!(would_run(&folder.join("a.TXT.exe")));
        assert!(would_run(&folder.join("a.txt ")), "another file's name");
        // Not everybody may make links.
        let link = |to: &str, name: &str| {
            std::os::windows::fs::symlink_file(to, folder.join(name)).is_ok()
        };
        if link("nowhere.exe", "photo.jpg") && link("photo.jpg", "b.jpg") && link("a.txt", "c.jpg")
        {
            assert!(would_run(&folder.join("photo.jpg")));
            assert!(would_run(&folder.join("b.jpg")));
            assert!(!would_run(&folder.join("c.jpg")));
        }
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
