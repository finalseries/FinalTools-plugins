//! What went wrong lately, as Windows took it down: when it stopped, was cut off, or a device or a program failed. Only the
//! fields named here are used; the whole of an event has the names of the computer and the account in it.
#![allow(unsafe_code)]
use gpui::SharedString;
use windows::core::HSTRING;
use windows::Win32::System::EventLog::*;

use super::public;
use crate::processes::copy::Names;
use crate::words;

/// Thirty days, in milliseconds.
const LATELY: u64 = 30 * 24 * 60 * 60 * 1000;
const MOST: usize = 200;

struct Handle(EVT_HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: nothing else closes it.
        unsafe {
            let _ = EvtClose(self.0);
        }
    }
}

/// The newest first.
fn events(channel: &str, which: &str) -> Vec<String> {
    let query = format!("*[System[({which}) and TimeCreated[timediff(@SystemTime) <= {LATELY}]]]");
    let flags = EvtQueryChannelPath.0 | EvtQueryReverseDirection.0;
    let mut out = Vec::new();
    // SAFETY: each handle is closed once, and the buffer is as long as said.
    unsafe {
        let (channel, query) = (HSTRING::from(channel), HSTRING::from(query));
        let Ok(found) = EvtQuery(None, &channel, &query, flags) else {
            return out;
        };
        let found = Handle(found);
        let mut text = vec![0_u16; 32 * 1024];
        while out.len() < MOST {
            let (mut next, mut count) = ([0_isize; 1], 0);
            if EvtNext(found.0, &mut next, 2000, 0, &mut count).is_err() || count == 0 {
                break;
            }
            let event = Handle(EVT_HANDLE(next[0]));
            let (mut used, mut parts) = (0, 0);
            let size = size_of_val(&text[..]) as u32;
            let buffer = Some(text.as_mut_ptr().cast());
            let flag = EvtRenderEventXml.0;
            if EvtRender(None, event.0, flag, size, buffer, &mut used, &mut parts).is_ok() {
                let long = (used as usize / 2).min(text.len());
                let text = String::from_utf16_lossy(&text[..long]);
                out.push(text.trim_end_matches('\0').to_owned());
            }
        }
    }
    out
}

/// What is between `from` and the next `to`.
fn between<'a>(text: &'a str, from: &str, to: &str) -> Option<&'a str> {
    let at = text.find(from)? + from.len();
    text[at..].split(to).next()
}

/// The field of that name, or the one at that place where they have no names.
fn field(event: &str, name: &str, place: usize) -> Option<String> {
    let named = between(event, &format!("<Data Name='{name}'>"), "</Data>");
    let text = named.or_else(|| {
        let all = event.split("<Data>").skip(1).nth(place)?;
        all.split("</Data>").next()
    })?;
    let plain = text
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&");
    Some(plain.trim().to_owned()).filter(|t| !t.is_empty())
}

/// Milliseconds since 1970 of `2026-12-30T01:02:03.…Z`.
fn moment(event: &str) -> Option<i64> {
    let text = between(event, "SystemTime='", "'")?;
    let part = |at: std::ops::Range<usize>| text.get(at)?.parse::<i64>().ok();
    let (year, month, day) = (part(0..4)?, part(5..7)?, part(8..10)?);
    let (h, m, s) = (part(11..13)?, part(14..16)?, part(17..19)?);
    // Years begin in March here, so that a leap day is the last of one.
    let (y, mo) = match month > 2 {
        true => (year, month - 3),
        false => (year - 1, month + 9),
    };
    let days = 365 * y + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400);
    let days = days + (153 * mo + 2) / 5 + day - 1 - 719_468;
    Some((((days * 24 + h) * 60 + m) * 60 + s) * 1000)
}

fn when(event: &str) -> SharedString {
    let at = moment(event).map(|at| crate::time::text(crate::system::local(at)));
    at.unwrap_or_default().into()
}

fn id(event: &str) -> Option<u32> {
    let at = event.find("<EventID")?;
    between(&event[at..], ">", "<")?.parse().ok()
}

/// When, and what.
pub(super) fn of_windows(events: &[String]) -> Vec<Vec<SharedString>> {
    let what = |event: &String| {
        let provider = between(event, "Provider Name='", "'")?;
        let what = match (provider, id(event)?) {
            ("Microsoft-Windows-WER-SystemErrorReporting", _) => {
                let code = field(event, "param1", 0)?;
                let code = code.split_whitespace().next()?.to_owned();
                words::SYS_BLUE_SCREEN.with(&[&code])
            }
            ("Microsoft-Windows-Kernel-Power", _) => words::SYS_CUT_OFF.text(),
            ("Microsoft-Windows-WHEA-Logger", id) => words::SYS_WHEA.with(&[&id.to_string()]),
            (_, id) => words::SYS_DISK_ERROR.with(&[&id.to_string()]),
        };
        Some((when(event), what))
    };
    together(events.iter().filter_map(what))
}

pub(super) fn of_programs(events: &[String], names: &Names) -> Vec<Vec<SharedString>> {
    let what = |event: &String| {
        let program = public(&field(event, "AppName", 0)?, names);
        let what = match id(event)? {
            1002 => words::SYS_HUNG.with(&[&program]),
            _ => {
                let module = field(event, "ModuleName", 3).unwrap_or_default();
                let code = field(event, "ExceptionCode", 6).unwrap_or_default();
                words::SYS_CRASHED.with(&[&program, &public(&module, names), &public(&code, names)])
            }
        };
        Some((when(event), what))
    };
    together(events.iter().filter_map(what))
}

/// The same thing once, with how often it was and when last.
fn together(all: impl Iterator<Item = (SharedString, SharedString)>) -> Vec<Vec<SharedString>> {
    let mut out: Vec<(SharedString, SharedString, usize)> = Vec::new();
    for (when, what) in all {
        match out.iter_mut().find(|(_, known, _)| *known == what) {
            Some((_, _, count)) => *count += 1,
            None => out.push((when, what, 1)),
        }
    }
    out.into_iter()
        .map(|(when, what, count)| vec![when, what, count.to_string().into()])
        .collect()
}

/// Of Windows and its devices, and of programs.
pub(super) fn read(names: &Names) -> [Vec<Vec<SharedString>>; 2] {
    let windows = events(
        "System",
        "(Provider[@Name='Microsoft-Windows-Kernel-Power'] and EventID=41) or \
         Provider[@Name='Microsoft-Windows-WER-SystemErrorReporting'] or \
         (Provider[@Name='Microsoft-Windows-WHEA-Logger'] and Level<=3) or \
         (Provider[@Name='disk'] and (EventID=7 or EventID=11 or EventID=51 or EventID=153))",
    );
    let programs = events(
        "Application",
        "(Provider[@Name='Application Error'] and EventID=1000) or \
         (Provider[@Name='Application Hang'] and EventID=1002)",
    );
    [of_windows(&windows), of_programs(&programs, names)]
}
