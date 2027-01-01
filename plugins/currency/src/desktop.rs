//! What the panel asks of Windows: the clipboard, the time, and the currency of the person's region.

use std::time::{SystemTime, UNIX_EPOCH};

use lang::Lang;
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::Globalization::{GetLocaleInfoEx, LOCALE_SINTLSYMBOL};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
use windows_core::PCWSTR;

use crate::history::month;
use crate::panel::Desktop;

#[path = "../../../shared/clipboard_text.rs"]
mod clipboard_text;

pub struct Windows;

impl Desktop for Windows {
    fn copy(&self, text: &str) -> bool {
        clipboard_text::copy(text).is_ok()
    }

    fn now(&self) -> i64 {
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        now.map_or(0, |n| n.as_secs() as i64)
    }

    fn currency(&self) -> Option<String> {
        // Three letters, as ISO 4217 has them, and the zero at the end. No name means the person's own region.
        let mut code = [0; 9];
        // SAFETY: the place for the code lives through the call, which is told its length.
        let length =
            unsafe { GetLocaleInfoEx(PCWSTR::null(), LOCALE_SINTLSYMBOL, Some(&mut code)) };
        let length = usize::try_from(length).ok()?.checked_sub(1)?;
        String::from_utf16(&code[..length]).ok()
    }

    fn clock(&self, at: i64) -> String {
        clock(at, self.now())
    }
}

/// A time by the person's clock: `09:01`, and on another day than `now` `12-24 09:01` or `Dec 24, 09:01`.
fn clock(at: i64, now: i64) -> String {
    let (Some(at), Some(now)) = (local(at), local(now)) else {
        return String::new();
    };
    let time = format!("{:02}:{:02}", at.wHour, at.wMinute);
    match (at.wYear, at.wMonth, at.wDay) == (now.wYear, now.wMonth, now.wDay) {
        true => time,
        false if lang::current() == Lang::En => {
            format!("{} {}, {time}", month(at.wMonth.into()), at.wDay)
        }
        false => format!("{:02}-{:02} {time}", at.wMonth, at.wDay),
    }
}

fn local(at: i64) -> Option<SYSTEMTIME> {
    // Tenths of a microsecond since 1601.
    let ticks = u64::try_from(at.checked_add(11_644_473_600)?.checked_mul(10_000_000)?).ok()?;
    let time = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let (mut world, mut here) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    // SAFETY: all three live through the calls.
    unsafe {
        FileTimeToSystemTime(&time, &mut world).ok()?;
        SystemTimeToTzSpecificLocalTime(None, &world, &mut here).ok()?;
    }
    Some(here)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_of_another_day_has_its_day() {
        let at = 1_798_160_460;
        let (today, later) = (clock(at, at + 1), clock(at, at + 3 * 24 * 3600));
        // Not everywhere the hours are whole ones away.
        assert!(today.len() == 5 && &today[2..3] == ":", "{today}");
        assert!(
            later.starts_with("12-2") && later.ends_with(&today),
            "{later}"
        );
        assert_eq!(clock(i64::MAX, at), "");
        let later = lang::with(Lang::En, || clock(at, at + 3 * 24 * 3600));
        assert!(
            later.starts_with("Dec 2") && later.ends_with(&format!(", {today}")),
            "{later}"
        );
    }
}
