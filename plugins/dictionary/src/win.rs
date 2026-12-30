//! What is asked of Windows besides sound: the clipboard, the browser and the clock.

use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use windows::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};

#[path = "../../../shared/clipboard_text.rs"]
mod clipboard_text;

/// Puts a text on the clipboard. Whether it is there.
pub fn copy(text: &str) -> bool {
    clipboard_text::copy(text).is_ok()
}

/// Opens a page in the person's browser, which stays when the plug-in ends. Whether it was an `https` address, percent-encoded,
/// and Windows was asked.
pub fn browse(url: &str) -> bool {
    if !is_page(url) {
        return false;
    }
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    let system = Path::new(&root).join("System32");
    let mut command = Command::new(system.join("rundll32.exe"));
    // It reads the rest of its line as the address, quotes and all.
    command.raw_arg("url.dll,FileProtocolHandler").raw_arg(url);
    ft_plugin_guest::outlive(command.current_dir(system), 0)
        .spawn()
        .is_ok()
}

/// Windows would open a file or a program just as well.
fn is_page(url: &str) -> bool {
    url.strip_prefix("https://").is_some_and(|rest| {
        rest.starts_with(|c: char| c.is_ascii_alphanumeric())
            && rest.bytes().all(|b| b.is_ascii_graphic() && b != b'"')
    })
}

/// In seconds since 1970.
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |n| n.as_secs())
}

/// Seconds the person's clock is ahead of UTC today.
pub fn east() -> i64 {
    let mut zone = TIME_ZONE_INFORMATION::default();
    // SAFETY: it is written into what is given, which is of its size.
    let now = unsafe { GetTimeZoneInformation(&mut zone) };
    let summer = match now {
        1 => zone.StandardBias,
        2 => zone.DaylightBias,
        _ => 0,
    };
    -60 * i64::from(zone.Bias + summer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_page_is_opened() {
        assert!(is_page(
            "https://www.youdao.com/result?word=%E5%B9%82&lang=en"
        ));
        for odd in [
            "",
            "https://",
            "http://www.youdao.com/",
            "file:///C:/Windows/System32/calc.exe",
            r"C:\Windows\System32\calc.exe",
            "https:///share",
            "https://www.youdao.com/ calc",
            "https://www.youdao.com/\"",
            "https://www.youdao.com/\n",
            "https://www.youdao.com/幂",
        ] {
            assert!(!is_page(odd), "{odd}");
        }
    }
}
