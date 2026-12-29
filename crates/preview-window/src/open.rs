//! Opens a file, or the address of a link, with the program it belongs to. That is done by a process of its own, for three
//! reasons: it may take any time, it runs what others have added to Windows, and it is outside of the job that ends what this
//! program started, so that what it opens stays.

use std::ffi::{OsStr, OsString};
use std::io::{self, Read, Write};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};

use safe_read::location::is_hidden;
use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::System::Com::{
    CoInitializeEx, CoTaskMemFree, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use crate::body::LONGEST_ADDRESS;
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
    let how = if how == How::With { "with" } else { "open" };
    let is_file = subject.what == What::File;
    let what = if is_file { "file" } else { "other" };
    let name = match &subject.path {
        Some(path) => path.clone(),
        None => OsString::from_wide(&subject.id),
    };
    start(program, &[argument, how, what], &name)
}

/// The same for an address of the web or of a mail, that the person saw and wants to be opened.
pub fn lead(program: &Path, argument: &str, to: &str) -> Came {
    if may_lead(to) {
        start(program, &[argument, LINK], to.as_ref())
    } else {
        Came::Failed
    }
}

const LINK: &str = "link";

/// Whether that can be given to whatever Windows opens it with. It was looked at when it was shown; this is only so that
/// nothing else ever gets there, whoever asks.
fn may_lead(to: &str) -> bool {
    let starts = |with: &str| {
        let start = to.get(..with.len());
        start.is_some_and(|start| start.eq_ignore_ascii_case(with)) && to.len() > with.len()
    };
    let is_odd = |c: char| matches!(c, '"' | '<' | '>' | '\\') || c.is_whitespace() || is_hidden(c);
    (starts("http://") || starts("https://") || starts("mailto:"))
        && !to.contains(is_odd)
        && to.chars().nth(LONGEST_ADDRESS).is_none()
}

fn start(program: &Path, arguments: &[&str], name: &OsStr) -> Came {
    let tried = || -> io::Result<Came> {
        const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let start = |flags| {
            Command::new(program)
                .args(arguments)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(CREATE_NO_WINDOW | flags)
                .spawn()
        };
        // Whoever started this program may not let anything out.
        let mut process = start(CREATE_BREAKAWAY_FROM_JOB).or_else(|_| start(0))?;
        // Not in the arguments, which everyone on the computer can read.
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
            if is(0, LINK) {
                name.to_str().map_or(Came::Failed, follow)
            } else if is(1, "file") && would_run(Path::new(&name)) {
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
        let mut what = quietly();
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

/// Windows' own words about what went wrong would come in a window of their own. What it asks before it opens something, it
/// asks still.
fn quietly() -> SHELLEXECUTEINFOW {
    SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        nShow: SW_SHOWNORMAL.0,
        ..SHELLEXECUTEINFOW::default()
    }
}

fn follow(to: &str) -> Came {
    // Without a program Windows would offer to look for one.
    if !may_lead(to) || !to.split(':').next().is_some_and(has_program) {
        return Came::Failed;
    }
    let to = wide(to.as_ref());
    // SAFETY: the address ends with a 0 and outlives the call, and the structure says how long it is.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let mut what = quietly();
        what.lpFile = PCWSTR(to.as_ptr());
        came(ShellExecuteExW(&mut what).is_ok())
    }
}

/// Whether anything opens addresses that begin like this: a program, or an app from the store.
fn has_program(scheme: &str) -> bool {
    let scheme = wide(scheme.as_ref());
    let has = |what| {
        let mut length = 0;
        // SAFETY: the names end with a 0 and outlive the call, which only says how long the answer would be.
        let asked = unsafe {
            let (scheme, none) = (PCWSTR(scheme.as_ptr()), PWSTR::null());
            AssocQueryStringW(
                ASSOCF_IS_PROTOCOL,
                what,
                scheme,
                w!("open"),
                Some(none),
                &mut length,
            )
        };
        asked.is_ok() && length > 1
    };
    has(ASSOCSTR_COMMAND) || has(ASSOCSTR_DELEGATEEXECUTE)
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
    fn only_what_was_shown_as_an_address_gets_out() {
        let long = |n: usize| format!("https://a.example/{}", "a".repeat(n - 18));
        for to in [
            "http://a.example",
            "HTTPS://a.example/?b=%22&c#d",
            "MailTo:a@b.example?subject=c",
            &long(2_048),
        ] {
            assert!(may_lead(to), "{to}");
        }
        for to in [
            "",
            "https:",
            "https://",
            "mailto:",
            "https:a.example",
            "file:///C:/Windows/System32/calc.exe",
            r"C:\Windows\System32\calc.exe",
            "calc.exe",
            "ms-settings:display",
            "javascript:alert(1)",
            "https://a.example/\" --more",
            "https://a.example/ b",
            "https://a.example/\nb",
            "https://a.example/\u{202E}b",
            r"https://a.example\b",
            " https://a.example",
            &long(2_049),
        ] {
            assert!(!may_lead(to), "{to}");
            assert_eq!(follow(to), Came::Failed, "{to}");
        }
    }

    #[test]
    fn a_program_is_there_or_not() {
        assert!(has_program("https"));
        assert!(!has_program("nobody-opens-this"));
    }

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
