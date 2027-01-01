//! What the panel asks of Windows: the clipboard, the local time and a browser started.

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use ft_plugin_guest::outlive;
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
use windows::Win32::UI::Shell::{AssocQueryStringW, ASSOCF_IS_PROTOCOL, ASSOCSTR_EXECUTABLE};
use windows_core::{w, Result, HSTRING, PWSTR};

use crate::panel::{Desktop, Local};

#[path = "../../../shared/clipboard_text.rs"]
mod clipboard_text;

pub struct Windows;

/// The host starts the plug-in in a job. Even with ample system commit, that job
/// can cap memory for one process or all of them. Keep the default if unsure.
pub(crate) fn room_for_history_cache() -> bool {
    use windows::Win32::System::JobObjects::{
        JobObjectBasicLimitInformation, QueryInformationJobObject,
        JOBOBJECT_BASIC_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_JOB_MEMORY,
        JOB_OBJECT_LIMIT_PROCESS_MEMORY,
    };
    use windows::Win32::System::Threading::{
        GetCurrentProcess, GetProcessInformation, ProcessAppMemoryInfo, APP_MEMORY_INFORMATION,
    };

    let mut job = JOBOBJECT_BASIC_LIMIT_INFORMATION::default();
    let mut memory = APP_MEMORY_INFORMATION::default();
    // SAFETY: query our own job and process into the corresponding fixed-size structures.
    unsafe {
        QueryInformationJobObject(
            None,
            JobObjectBasicLimitInformation,
            std::ptr::from_mut(&mut job).cast(),
            size_of_val(&job) as u32,
            None,
        )
        .is_ok()
            && !job.LimitFlags.contains(JOB_OBJECT_LIMIT_PROCESS_MEMORY)
            && !job.LimitFlags.contains(JOB_OBJECT_LIMIT_JOB_MEMORY)
            && GetProcessInformation(
                GetCurrentProcess(),
                ProcessAppMemoryInfo,
                std::ptr::from_mut(&mut memory).cast(),
                size_of_val(&memory) as u32,
            )
            .is_ok()
            // Leave room for the visits and the merged list as well as the cache.
            && memory.AvailableCommit >= 256 << 20
    }
}

impl Desktop for Windows {
    fn open(&self, url: &str) -> bool {
        command(default_browser(protocol(url)), url)
            .is_some_and(|mut c| outlive(&mut c, 0).spawn().is_ok())
    }

    fn copy(&self, text: &str) -> bool {
        clipboard_text::copy(text).is_ok()
    }

    fn now(&self) -> i64 {
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        now.map_or(0, |n| n.as_secs() as i64)
    }

    fn local(&self, time: i64) -> Local {
        local(time).unwrap_or_default()
    }
}

/// A person may have chosen another browser for each of the two. A file is a page of the usual one.
fn protocol(url: &str) -> &'static str {
    if url.starts_with("http:") {
        "http"
    } else {
        "https"
    }
}

/// The program Windows opens the pages of a protocol with, as the person chose it.
fn default_browser(protocol: &str) -> Option<PathBuf> {
    let mut path = [0; 1024];
    let mut length = path.len() as u32;
    // SAFETY: the texts and the place for the path, which is as long as said, live through the call.
    unsafe {
        AssocQueryStringW(
            ASSOCF_IS_PROTOCOL,
            ASSOCSTR_EXECUTABLE,
            &HSTRING::from(protocol),
            w!("open"),
            Some(PWSTR(path.as_mut_ptr())),
            &mut length,
        )
    }
    .ok()
    .ok()?;
    let end = path.iter().position(|c| *c == 0)?;
    let path = PathBuf::from(OsString::from_wide(&path[..end]));
    path.is_file().then_some(path)
}

/// Starts the default browser itself, or when Windows names no program for it, asks Windows to open the page. Never a file
/// that way: Windows would open it with whatever program it is for, or run it.
fn command(browser: Option<PathBuf>, url: &str) -> Option<Command> {
    if let Some(browser) = browser {
        let mut command = Command::new(browser);
        command.arg(url);
        return Some(command);
    }
    if url.starts_with("file:") {
        return None;
    }
    let windows = std::env::var_os("SystemRoot")?;
    let mut command = Command::new(Path::new(&windows).join(r"System32\rundll32.exe"));
    command.args(["url.dll,FileProtocolHandler", url]);
    Some(command)
}

fn local(time: i64) -> Result<Local> {
    // Windows counts tenths of a millionth of a second since 1601.
    let time = (time.saturating_add(11_644_473_600)).saturating_mul(10_000_000);
    let file = FILETIME {
        dwLowDateTime: time as u32,
        dwHighDateTime: (time >> 32) as u32,
    };
    let (mut utc, mut at) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    // SAFETY: every place lives through the calls.
    unsafe {
        FileTimeToSystemTime(&file, &mut utc)?;
        SystemTimeToTzSpecificLocalTime(None, &utc, &mut at)?;
    }
    Ok(Local {
        year: at.wYear,
        month: at.wMonth,
        day: at.wDay,
        hour: at.wHour,
        minute: at.wMinute,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(command: &Command) -> Vec<String> {
        let args = command.get_args().map(|a| a.to_string_lossy().into_owned());
        let program = command.get_program().to_string_lossy().into_owned();
        [program].into_iter().chain(args).collect()
    }

    #[test]
    fn a_page_is_opened_in_the_default_browser_or_with_what_windows_has() {
        let browser = Some(r"C:\a b\browser.exe".into());
        let said = line(&command(browser, "https://a/?b&c").unwrap());
        assert_eq!(said, [r"C:\a b\browser.exe", "https://a/?b&c"]);
        let said = line(&command(None, "https://a/").unwrap());
        assert!(said[0].ends_with(r"\System32\rundll32.exe"), "{said:?}");
        assert_eq!(said[1..], ["url.dll,FileProtocolHandler", "https://a/"]);
        assert!(command(None, "file:///C:/a.exe").is_none());
        // Whichever this computer has.
        for of in ["http", "https"] {
            println!("the default browser for {of}: {:?}", default_browser(of));
        }
        assert!(default_browser("no-such-protocol").is_none());
        let of = ["http://a/", "https://a/", "file:///C:/a.html"].map(protocol);
        assert_eq!(of, ["http", "https", "https"]);
    }

    #[test]
    fn local_time_is_windows_own() {
        // Every time zone is a whole number of quarters of an hour away, and less than a day.
        let at = local(1_700_000_000).unwrap();
        assert_eq!((at.year, at.month), (2023, 11));
        assert_eq!(at.minute % 15, 13);
        assert!((14..=15).contains(&at.day));
        assert!(local(i64::MAX).is_err());
    }
}
