//! 崩溃记录 (04-preferences' REQ-455, REQ-456, SAFE-414): what a program notes of its own failure, how the notes are
//! kept, and the text a person can report.
//!
//! A failing program writes one small [`Crash`] ([`Crash::encode`]) and nothing else; the main program takes these
//! into its [`Record`]s later ([`take`]). A note never holds the text of an error: there is no field for one.

use std::collections::hash_map::Entry;
use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::{tr, trf};

/// The most records kept, and for how long (REQ-455 ④).
pub const KEPT: usize = 20;
pub const KEPT_SECS: u64 = 30 * 24 * 60 * 60;
/// The most calls a note holds.
pub const FRAMES: usize = 48;
/// The longest address handed to the browser. The report leaves out calls until it fits (REQ-456 ④).
pub const ADDRESS: usize = 7000;
/// Where a new report about FinalTools is written, by anyone with a GitHub account.
pub const NEW_ISSUE: &str = "https://github.com/finalseries/FinalTools/issues/new";
const HEAD: &str = "ft-crash 1";
/// The longest name or position read from a note, in characters.
const WORD: usize = 255;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Program {
    Main,
    Screenshot,
    Files,
}

impl Program {
    const ALL: [Program; 3] = [Program::Main, Program::Screenshot, Program::Files];

    fn word(self) -> &'static str {
        match self {
            Program::Main => "main",
            Program::Screenshot => "screenshot",
            Program::Files => "files",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Program::Main => tr!("主程序", "Main program"),
            Program::Screenshot => tr!("截图", "Screenshot"),
            Program::Files => tr!("文件搜索", "File search"),
        }
    }
}

/// Whether the program ended, or caught the failure and went on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    Ended,
    WentOn,
}

/// The kind of failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Fault {
    /// The program's own check failed. What it said about it is never noted.
    Panic,
    /// An exception of Windows, by its code.
    Exception(u32),
}

/// A position in the code: a module's file name, and where in it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Place {
    module: String,
    at: String,
}

impl Place {
    /// `module` may come with its folder, which is dropped.
    pub fn offset(module: &str, offset: u64) -> Place {
        Place { module: module_name(module), at: format!("0x{offset:x}") }
    }

    /// A line of the source, whose folder is dropped, and its name too when it is none that could be read back.
    pub fn line(module: &str, source: &str, line: u32) -> Place {
        let place = Place { module: module_name(module), at: format!("{}:{line}", file_name(source)) };
        if place.is_line() {
            place
        } else {
            Place { at: format!("_.rs:{line}"), ..place }
        }
    }

    fn read(text: &str) -> Option<Place> {
        let (module, at) = text.split_once('\t')?;
        let place = Place { module: file_name(module), at: at.to_string() };
        (is_word(module) && is_word(&place.module) && (place.is_offset() || place.is_line())).then_some(place)
    }

    fn is_offset(&self) -> bool {
        self.at.strip_prefix("0x").is_some_and(|n| (1..=16).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_hexdigit()))
    }

    /// `at` goes into a report whatever the module is, so nothing but a source file of ours may stand there.
    fn is_line(&self) -> bool {
        let Some((file, line)) = self.at.split_once(".rs:") else { return false };
        is_word(&self.at) && !file.is_empty() && file.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b)) && line.len() <= 10 && line.parse::<u32>().is_ok()
    }

    /// As the report says it: a module that is not [`KNOWN`] has no name there.
    fn told(&self) -> String {
        format!("{} {}", known(&self.module).unwrap_or(tr!("其他模块", "Another module")), self.at)
    }
}

/// The last part of a path, whichever way its slashes lean.
fn file_name(path: &str) -> String {
    path.rsplit(['\\', '/']).next().unwrap_or_default().to_string()
}

fn is_word(text: &str) -> bool {
    !text.is_empty() && text.chars().count() <= WORD && !text.chars().any(char::is_control)
}

/// As a note may hold it: a name that could not be read back would take the whole note along.
fn module_name(path: &str) -> String {
    Some(file_name(path)).filter(|name| is_word(name)).unwrap_or_else(|| "?".to_string())
}

/// One failure, as the failing program notes it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Crash {
    pub version: String,
    pub program: Program,
    /// The version of Windows, in numbers.
    pub windows: [u32; 4],
    /// Seconds since 1970.
    pub at: u64,
    pub outcome: Outcome,
    pub fault: Fault,
    pub place: Place,
    pub calls: Vec<Place>,
}

impl Crash {
    /// The note as the failing program writes it.
    pub fn encode(&self) -> String {
        let [a, b, c, d] = self.windows;
        let outcome = match self.outcome {
            Outcome::Ended => "ended",
            Outcome::WentOn => "wenton",
        };
        let fault = match self.fault {
            Fault::Panic => "panic".to_string(),
            Fault::Exception(code) => format!("{code:x}"),
        };
        let mut out = format!(
            "{HEAD}\nversion {}\nprogram {}\nwindows {a}.{b}.{c}.{d}\nat {}\noutcome {outcome}\nfault {fault}\nplace {}\t{}\n",
            self.version,
            self.program.word(),
            self.at,
            self.place.module,
            self.place.at
        );
        for c in self.calls.iter().take(FRAMES) {
            out.push_str(&format!("call {}\t{}\n", c.module, c.at));
        }
        out
    }

    /// A note read back. It is only data: whatever does not read as a note is none, and a line it does not know, or
    /// one that was cut off at the end, is left out.
    pub fn decode(text: &str) -> Option<Crash> {
        // What follows the last line break was cut off, or is nothing.
        let mut lines = text.rsplit_once('\n')?.0.split('\n');
        if lines.next()? != HEAD {
            return None;
        }
        let mut field = |name: &str| lines.next()?.strip_prefix(name)?.strip_prefix(' ');
        let version = field("version")?;
        if version.is_empty() || version.len() > 32 || !version.bytes().all(|b| b.is_ascii_alphanumeric() || b".-+".contains(&b)) {
            return None;
        }
        let word = field("program")?;
        let program = Program::ALL.into_iter().find(|p| p.word() == word)?;
        let mut numbers = field("windows")?.split('.').map(|n| n.parse().ok());
        let windows = [numbers.next()??, numbers.next()??, numbers.next()??, numbers.next()??];
        let at = field("at")?.parse().ok()?;
        let outcome = match field("outcome")? {
            "ended" => Outcome::Ended,
            "wenton" => Outcome::WentOn,
            _ => return None,
        };
        let fault = match field("fault")? {
            "panic" => Fault::Panic,
            code => Fault::Exception(u32::from_str_radix(code, 16).ok()?),
        };
        let place = Place::read(field("place")?)?;
        let calls = lines.filter_map(|l| Place::read(l.strip_prefix("call ")?).filter(Place::is_offset)).take(FRAMES).collect();
        Some(Crash { version: version.to_string(), program, windows, at, outcome, fault, place, calls })
    }

    /// Whether both are kept as one record (REQ-455 ④).
    pub fn same(&self, other: &Crash) -> bool {
        self.what() == other.what()
    }

    fn what(&self) -> (&str, Program, Outcome, &Place) {
        (&self.version, self.program, self.outcome, &self.place)
    }
}

/// A failure as it is kept: the last one at its place, and how often it came.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub crash: Crash,
    pub times: u32,
    /// The person was told of it, or it is none to tell of.
    pub told: bool,
    /// Which of one second is the later ([`take`]).
    #[serde(default)]
    pub turn: (u64, u64),
}

/// A file of records that says its version, whatever that is and whatever else is in it.
#[derive(Deserialize)]
pub struct Versioned {
    pub v: serde::de::IgnoredAny,
}

/// Takes `new` into the records, the newest first (REQ-455 ④). One that is too old already changes nothing, and one that
/// comes late only counts: the record keeps what the last one said. Which is the later the clock tells, to the second, and
/// within one the greater `turn`. After the clock was set back that may be the wrong one, which is left so.
pub fn take(records: &mut Vec<Record>, new: Crash, turn: (u64, u64), now: u64) {
    tidy(records, now);
    if too_old(&new, now) {
        return;
    }
    let told = !(new.program == Program::Main && new.outcome == Outcome::Ended);
    let mut record = Record { crash: new, times: 1, told, turn };
    if let Some(at) = records.iter().position(|r| r.crash.same(&record.crash)) {
        if rank(&records[at]) > rank(&record) {
            records[at].times = records[at].times.saturating_add(1);
            return;
        }
        record.times = records.remove(at).times.saturating_add(1);
    }
    // Before those of the same second.
    records.insert(0, record);
    tidy(records, now);
}

/// The records of a file, each held to what a note may hold, and those of one failure as one: whatever wrote them.
pub fn checked(read: impl IntoIterator<Item = Record>, now: u64) -> Vec<Record> {
    let mut all: Vec<Record> = Vec::new();
    // Where each is in `all`: a file may hold far more of them than this program ever writes.
    let mut places = HashMap::<_, usize>::new();
    // What is too old says nothing of the others any more.
    for r in read.into_iter().filter_map(Record::checked).filter(|r| !too_old(&r.crash, now)) {
        let (version, program, outcome, place) = r.crash.what();
        match places.entry((version.to_string(), program, outcome, place.clone())) {
            Entry::Occupied(at) => {
                let a = &mut all[*at.get()];
                let (times, told) = (a.times.saturating_add(r.times), a.told && r.told);
                if rank(&r) > rank(a) {
                    *a = r;
                }
                (a.times, a.told) = (times, told);
            }
            Entry::Vacant(free) => {
                free.insert(all.len());
                all.push(r);
            }
        }
    }
    all
}

/// A crash from the future, after the clock was set back, is not.
fn too_old(crash: &Crash, now: u64) -> bool {
    now.saturating_sub(crash.at) > KEPT_SECS
}

/// The later one is the greater.
fn rank(r: &Record) -> (u64, (u64, u64)) {
    (r.crash.at, r.turn)
}

/// Drops what is too old or too many.
pub fn tidy(records: &mut Vec<Record>, now: u64) {
    records.retain(|r| !too_old(&r.crash, now));
    records.sort_by_key(|r| std::cmp::Reverse(rank(r)));
    records.truncate(KEPT);
}

impl Record {
    /// A record read from a file, held to what a note may hold; none when it is no such record.
    fn checked(mut self) -> Option<Record> {
        // A note is lines and fields, and these would make others of them.
        let plain = |p: &Place| !(p.module.contains(char::is_control) || p.at.contains(char::is_control));
        if self.crash.version.contains(char::is_control) || !plain(&self.crash.place) {
            return None;
        }
        self.crash.calls.retain(plain);
        Some(Record { crash: Crash::decode(&self.crash.encode())?, times: self.times.max(1), ..self })
    }

    /// Whether it is one that this program could have written.
    pub fn is_sound(&self) -> bool {
        self.clone().checked().as_ref() == Some(self)
    }

    /// Whether the person sees the same in both.
    pub fn says_the_same(&self, other: &Record) -> bool {
        (&self.crash, self.times) == (&other.crash, other.times)
    }

    /// What is reported, to the letter. The time and the names of modules that are not [`KNOWN`] are not in it.
    pub fn report(&self) -> String {
        let mut calls = self.crash.calls.len();
        loop {
            let text = self.text(calls);
            if calls == 0 || address(&text).len() <= ADDRESS {
                return text;
            }
            calls -= 1;
        }
    }

    fn text(&self, calls: usize) -> String {
        let c = &self.crash;
        let [a, b, build, d] = c.windows;
        let outcome = match c.outcome {
            Outcome::Ended => tr!("意外退出", "Quit unexpectedly"),
            Outcome::WentOn => tr!("出错后继续运行", "Failed and went on"),
        };
        let fault = match c.fault {
            Fault::Panic => tr!("内部错误", "Internal error").to_string(),
            Fault::Exception(code) => trf!("系统异常 0x{code:08X}", "Windows exception 0x{code:08X}"),
        };
        let mut out = trf!(
            "版本：{}\n程序：{}\nWindows：{a}.{b}.{build}.{d}\n情形：{outcome}\n次数：{}\n错误：{fault}\n出错处：{}\n",
            "Version: {}\nProgram: {}\nWindows: {a}.{b}.{build}.{d}\nWhat happened: {outcome}\nTimes: {}\nError: {fault}\nPlace: {}\n",
            c.version,
            c.program.name(),
            self.times,
            c.place.told()
        );
        if calls > 0 {
            out.push_str(tr!("调用经过：\n", "Calls:\n"));
            for call in &c.calls[..calls] {
                out.push_str(&format!("  {}\n", call.told()));
            }
        }
        out
    }

    /// The names of the modules the report leaves out, for this computer's eyes only.
    pub fn others(&self) -> Vec<&str> {
        let mut names: Vec<&str> = Vec::new();
        for p in std::iter::once(&self.crash.place).chain(&self.crash.calls) {
            if known(&p.module).is_none() && !names.contains(&p.module.as_str()) {
                names.push(&p.module);
            }
        }
        names
    }
}

/// The page for a new issue with `report` filled in, in a block that shows it as it is.
pub fn address(report: &str) -> String {
    let mut out = format!("{NEW_ISSUE}?title=");
    escape(tr!("崩溃报告", "Crash report"), &mut out);
    out.push_str("&body=");
    escape(&format!("```\n{report}```\n"), &mut out);
    out
}

fn escape(text: &str, out: &mut String) {
    for b in text.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => out.push(b.into()),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
}

/// The name as the list has it, so that nothing of the name found reaches a report, not even its capitals.
pub(crate) fn known(module: &str) -> Option<&'static str> {
    KNOWN.iter().copied().find(|k| k.eq_ignore_ascii_case(module))
}

/// The modules a report names (REQ-455 ③): the same list for everybody.
pub const KNOWN: &[&str] = &[
    // FinalTools.
    "finaltools.exe",
    "ft-screenshot.exe",
    "ft-files.exe",
    // Windows.
    "advapi32.dll",
    "bcrypt.dll",
    "bcryptprimitives.dll",
    "clbcatq.dll",
    "combase.dll",
    "comctl32.dll",
    "comdlg32.dll",
    "coremessaging.dll",
    "coreuicomponents.dll",
    "crypt32.dll",
    "d2d1.dll",
    "d3d10warp.dll",
    "d3d11.dll",
    "d3d12.dll",
    "d3d12core.dll",
    "d3dcompiler_47.dll",
    "dcomp.dll",
    "dwmapi.dll",
    "dwrite.dll",
    "dxcore.dll",
    "dxgi.dll",
    "gdi32.dll",
    "gdi32full.dll",
    "imm32.dll",
    "kernel32.dll",
    "kernelbase.dll",
    "mf.dll",
    "mfplat.dll",
    "mfreadwrite.dll",
    "mmdevapi.dll",
    "msctf.dll",
    "msvcp_win.dll",
    "msvcrt.dll",
    "ntdll.dll",
    "ole32.dll",
    "oleaut32.dll",
    "propsys.dll",
    "rpcrt4.dll",
    "sechost.dll",
    "shcore.dll",
    "shell32.dll",
    "shlwapi.dll",
    "textinputframework.dll",
    "twinapi.appcore.dll",
    "ucrtbase.dll",
    "uiautomationcore.dll",
    "user32.dll",
    "uxtheme.dll",
    "win32u.dll",
    "windows.storage.dll",
    "windowscodecs.dll",
    "winhttp.dll",
    "ws2_32.dll",
    // Display drivers.
    "amdxc64.dll",
    "amdxx64.dll",
    "atidxx64.dll",
    "igc64.dll",
    "igd10iumd64.dll",
    "igd10um64xe.dll",
    "igd12umd64.dll",
    "nvldumdx.dll",
    "nvoglv64.dll",
    "nvwgf2umx.dll",
    // Input methods, security programs, recorders and overlays.
    "aswhook.dll",
    "discordhook64.dll",
    "gameoverlayrenderer64.dll",
    "graphics-hook64.dll",
    "rtsshooks64.dll",
    "sogoupy.ime",
    "sogoutsf.ime",
    "sysfer.dll",
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::{with, Lang};

    const DAY: u64 = 24 * 60 * 60;

    fn crash(line: u32, at: u64) -> Crash {
        Crash {
            version: "0.19.0".into(),
            program: Program::Main,
            windows: [10, 0, 26100, 2314],
            at,
            outcome: Outcome::Ended,
            fault: Fault::Panic,
            place: Place::line(r"C:\Users\secret-名\FinalTools\finaltools.exe", "crates/ft-launcher-win/src/app.rs", line),
            calls: vec![Place::offset(r"C:\Windows\System32\NTDLL.dll", 0x1a2b), Place::offset(r"D:\secret-名\secret-名.dll", 0x10)],
        }
    }

    fn take(records: &mut Vec<Record>, new: Crash, now: u64) {
        super::take(records, new, (0, 0), now);
    }

    fn record(c: Crash) -> Record {
        let mut all = Vec::new();
        let at = c.at;
        take(&mut all, c, at);
        all.remove(0)
    }

    #[test]
    fn a_note_reads_back_as_it_was_written() {
        let c = crash(640, 1_800_000_000);
        assert_eq!(Crash::decode(&c.encode()), Some(c.clone()));
        let c = Crash { fault: Fault::Exception(0xC000_0005), outcome: Outcome::WentOn, program: Program::Files, calls: Vec::new(), ..c };
        assert_eq!(Crash::decode(&c.encode()), Some(c));
    }

    #[test]
    fn records_of_one_failure_are_one_when_they_are_read() {
        let of = |at, times, told| Record { times, told, ..record(crash(1, at)) };
        let all = checked([of(5, 2, true), record(crash(2, 6)), of(9, u32::MAX, false), of(7, 1, true)], 9);
        assert!(all.iter().map(|r| (r.crash.at, r.times, r.told)).eq([(9, u32::MAX, false), (6, 1, false)]), "{all:?}");
        // One that is over: as with a new one.
        let late = 5 + KEPT_SECS + 1;
        assert!(checked([of(5, 2, false), of(late, 1, true)], late).iter().map(|r| (r.crash.at, r.times, r.told)).eq([(late, 1, true)]));
        // As many as a file can hold take no time to speak of.
        let (many, from) = ((0..20_000).chain(0..20_000).map(|line| record(crash(line, 5))), std::time::Instant::now());
        let all = checked(many, 9);
        assert!(all.len() == 20_000 && all.iter().all(|r| r.times == 2) && from.elapsed().as_secs() < 20);
    }

    #[test]
    fn a_place_of_any_name_reads_back() {
        for (module, source) in [("a.dll", "src/输入.rs"), ("", ""), ("a\nb.dll", "a.txt"), (&*"长".repeat(WORD + 1), &*format!("{}.rs", "a".repeat(WORD)))] {
            for place in [Place::line(module, source, 7), Place::offset(module, u64::MAX)] {
                let c = Crash { place, ..crash(1, 5) };
                assert_eq!(Crash::decode(&c.encode()), Some(c));
            }
        }
        assert_eq!(Place::line("a.dll", "src/输入.rs", 7).at, "_.rs:7");
    }

    #[test]
    fn a_note_that_was_cut_off_keeps_its_whole_lines_and_a_stranger_is_none() {
        let text = crash(1, 5).encode();
        let cut = &text[..text.len() - 3];
        assert_eq!(Crash::decode(cut).unwrap().calls.len(), 1);
        let place = text.find("\ncall ").unwrap();
        assert!(Crash::decode(&text[..=place]).is_some() && Crash::decode(&text[..place]).is_none() && Crash::decode(&text[..place - 1]).is_none());
        for bad in ["", "ft-crash 2\n", "ft-crash 1\nversion \n", &text.replace("program main", "program ../x"), &text.replace("0.19.0", "0.19 0")] {
            assert_eq!(Crash::decode(bad), None, "{bad:?}");
        }
        let many = format!("{text}{}", "call a.dll\t0x1\n".repeat(500));
        assert_eq!(Crash::decode(&many).unwrap().calls.len(), FRAMES);
        let folder = text.replace("call NTDLL.dll", r"call C:\Users\me\NTDLL.dll");
        assert_eq!(Crash::decode(&folder), Crash::decode(&text));
    }

    #[test]
    fn the_same_place_is_one_record_with_what_the_last_one_said() {
        let mut all = Vec::new();
        take(&mut all, crash(1, 100), 100);
        take(&mut all, crash(2, 200), 200);
        let last = Crash { calls: vec![Place::offset("d3d11.dll", 7)], fault: Fault::Exception(1), ..crash(1, 300) };
        take(&mut all, last.clone(), 300);
        assert_eq!(all.len(), 2);
        assert_eq!((&all[0].crash, all[0].times), (&last, 2));
        for other in [
            Crash { version: "0.20.0".into(), ..crash(1, 400) },
            Crash { program: Program::Screenshot, ..crash(1, 400) },
            Crash { outcome: Outcome::WentOn, ..crash(1, 400) },
        ] {
            let mut all = all.clone();
            take(&mut all, other, 400);
            assert_eq!(all.len(), 3);
        }
    }

    #[test]
    fn one_that_comes_late_counts_and_says_nothing_and_one_too_old_is_none() {
        let mut all = Vec::new();
        take(&mut all, crash(1, 40 * DAY), 40 * DAY);
        all[0].told = true;
        let before = all.clone();
        take(&mut all, crash(1, 5 * DAY), 40 * DAY);
        assert_eq!(all, before, "too old");
        take(&mut all, Crash { calls: Vec::new(), ..crash(1, 20 * DAY) }, 40 * DAY);
        assert_eq!(all, [Record { times: 2, ..before[0].clone() }]);
    }

    #[test]
    fn of_one_second_the_greater_turn_is_the_last_whenever_it_comes() {
        for turns in [[(7, 9), (7, 10)], [(7, 10), (7, 9)]] {
            let mut all = Vec::new();
            for turn in turns {
                super::take(&mut all, Crash { fault: Fault::Exception(turn.1 as u32), ..crash(1, 500) }, turn, 500);
            }
            assert_eq!((all.len(), all[0].times, all[0].crash.fault), (1, 2, Fault::Exception(10)));
        }
    }

    #[test]
    fn a_record_from_a_file_holds_no_more_than_a_note_may() {
        let good = record(crash(1, 1));
        assert_eq!(good.clone().checked(), Some(good.clone()));
        let long = "长".repeat(WORD + 1);
        for bad in [
            Crash { version: "9".repeat(33), ..crash(1, 1) },
            Crash { place: Place { module: "a.dll".into(), at: long.clone() }, ..crash(1, 1) },
            Crash { place: Place { module: String::new(), at: "0x1".into() }, ..crash(1, 1) },
            Crash { place: Place { module: "a.dll".into(), at: "my words".into() }, ..crash(1, 1) },
            Crash { place: Place { module: "a.dll".into(), at: "0x1\nbad".into() }, ..crash(1, 1) },
            Crash { place: Place { module: "a.dll\t0x1\nb".into(), at: "0x1".into() }, ..crash(1, 1) },
            Crash { version: "1\nprogram main".into(), ..crash(1, 1) },
            Crash { place: Place { module: "a.dll".into(), at: "my words.rs:1".into() }, ..crash(1, 1) },
            Crash { place: Place { module: "a.dll".into(), at: "a.rs:1 and more".into() }, ..crash(1, 1) },
            Crash { place: Place { module: "a.dll".into(), at: "0xwords".into() }, ..crash(1, 1) },
        ] {
            assert_eq!(Record { crash: bad, ..good.clone() }.checked(), None);
        }
        let mut calls = vec![Place { module: r"C:\Users\me\a.dll".into(), at: "0x1".into() }; 10_000];
        calls[0].at = long;
        calls[1].at = "words".into();
        calls[2].at = "a.rs:1".into();
        calls[3].at = "0x1\ncall b.dll\t0x2".into();
        let read = Record { crash: Crash { calls, ..crash(1, 1) }, times: 0, told: true, turn: (0, 0) }.checked().unwrap();
        assert_eq!((read.crash.calls.len(), read.times), (FRAMES - 3, 1));
        assert!(read.crash.calls.iter().all(|c| c.module == "a.dll"));
        // What had to be cleaned is not as this program wrote it; what came of it is.
        assert!(good.is_sound() && read.is_sound());
        for at in ["0x1\nmy words", "words", "a.rs:1"] {
            let calls = vec![Place { module: "a.dll".into(), at: at.into() }];
            assert!(!Record { crash: Crash { calls, ..crash(1, 1) }, ..good.clone() }.is_sound(), "{at}");
        }
        // The longest a note may hold still fits, with no call left to leave out.
        let most = Crash { version: "9".repeat(32), place: Place { module: "a.dll".into(), at: format!("{}.rs:{}", "a".repeat(WORD - 14), u32::MAX) }, windows: [u32::MAX; 4], ..crash(1, 1) };
        let most = Record { crash: most, times: u32::MAX, told: true, turn: (0, 0) }.checked().unwrap();
        for lang in [Lang::Zh, Lang::En] {
            with(lang, || assert!(address(&most.report()).len() <= ADDRESS));
        }
    }

    #[test]
    fn only_a_main_program_that_ended_is_told_of_and_again_when_it_ends_again() {
        assert!(!record(crash(1, 1)).told);
        assert!(record(Crash { outcome: Outcome::WentOn, ..crash(1, 1) }).told);
        assert!(record(Crash { program: Program::Screenshot, ..crash(1, 1) }).told);
        let mut all = vec![Record { told: true, ..record(crash(1, 1)) }];
        take(&mut all, crash(1, 2), 2);
        assert!(!all[0].told);
    }

    #[test]
    fn at_most_twenty_are_kept_for_thirty_days() {
        let mut all = Vec::new();
        for i in 0..25 {
            take(&mut all, crash(i, 1000 + u64::from(i)), 2000);
        }
        assert_eq!((all.len(), all[0].crash.at, all[KEPT - 1].crash.at), (KEPT, 1024, 1005));
        tidy(&mut all, 1005 + 30 * DAY);
        assert_eq!(all.len(), KEPT);
        tidy(&mut all, 1006 + 30 * DAY);
        assert_eq!(all.len(), KEPT - 1);
        tidy(&mut all, 1000 + 31 * DAY);
        assert!(all.is_empty());
        take(&mut all, crash(1, 5000), 10);
        assert_eq!(all.len(), 1, "the clock was set back");
        let mut all = Vec::new();
        for i in 0..21 {
            take(&mut all, crash(i, 500), 500);
        }
        assert!(all.len() == KEPT && all[0].crash.same(&crash(20, 500)) && all[KEPT - 1].crash.same(&crash(1, 500)), "all in one second");
        // One that comes again is the newest again.
        take(&mut all, crash(1, 500), 500);
        take(&mut all, crash(21, 500), 500);
        assert!(all.iter().any(|r| r.crash.same(&crash(1, 500)) && r.times == 2) && !all.iter().any(|r| r.crash.same(&crash(2, 500))));
    }

    #[test]
    fn the_report_names_no_folder_no_stranger_and_no_time() {
        let r = record(crash(640, 1_812_345_678));
        for lang in [Lang::Zh, Lang::En] {
            with(lang, || {
                let text = r.report();
                for secret in ["secret", "名", "Users", "\\", "1812345678", "ft-launcher-win"] {
                    assert!(!text.contains(secret), "{secret}: {text}");
                }
                assert!(text.contains("finaltools.exe app.rs:640"), "{text}");
                assert!(text.contains("ntdll.dll 0x1a2b"), "{text}");
            });
        }
        with(Lang::Zh, || assert!(r.report().contains("  其他模块 0x10\n")));
        assert_eq!(r.others(), ["secret-名.dll"]);
    }

    #[test]
    fn the_address_holds_the_report_and_a_long_one_loses_its_last_calls() {
        let mut c = crash(1, 1);
        c.calls = (0..FRAMES as u32).map(|i| Place::line("a.dll", &format!("{}.rs", "a".repeat(200)), i)).collect();
        let r = record(c);
        with(Lang::Zh, || {
            let text = r.report();
            assert!(address(&text).len() <= ADDRESS);
            assert!(text.contains(".rs:0\n") && !text.contains(&format!(".rs:{}\n", FRAMES - 1)), "{text}");
        });
        assert!(address("a b\n&#").ends_with("body=%60%60%60%0Aa%20b%0A%26%23%60%60%60%0A"));
    }

    #[test]
    fn the_list_is_of_plain_file_names() {
        for (i, k) in KNOWN.iter().enumerate() {
            assert!(k.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b)), "{k}");
            assert!(!KNOWN[..i].contains(k), "{k} twice");
        }
    }
}
