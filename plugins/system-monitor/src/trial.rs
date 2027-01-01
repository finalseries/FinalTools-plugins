//! Only in a build for tests (`--features trial`): where it keeps its data, and the ways to make it fail that the
//! acceptance needs. A file of these names in the folder `SYSTEM_MONITOR_TRIAL` has each happen as long as it is there:
//!
//!   read-fails     the settings cannot be read: another program has them
//!   window-fails   where the window was cannot be read
//!   save-fails     the settings cannot be written: the disk is full
//!   keep-fails     what cannot be read cannot be kept elsewhere: the disk is full
//!   records-busy, records-full     the records of what was switched off cannot be read, or not be written
//!   history-fails  nothing of the history can be written or deleted: the disk is full. Each time is noted in history-fails.txt
//!   history-space  so many bytes and no more may the history take, as a number in the file at the start
//!   history-asleep the disk with the history sleeps. Whatever is read of it all the same is noted in history-reads.txt
//!   delete-fails   where the window was cannot be deleted
//!   page-fails     the page for tests breaks down as it is drawn
//!   source-hangs   the source for tests does not answer
//!   administrator  the program takes itself for an administrator's
//!   pseudo         the texts are those of the language for tests
//!   text-200       Windows has text at twice the usual size
//!   dark           Windows is dark
//!   contrast       Windows has a contrast theme
//!   icon-fails     there is no icon to be had in the taskbar
//!   waits          it does nothing at all yet: for whoever is to hear all of it from the start on
//!   as-released    the pages for tests are not among the others: for pictures
//!   behind         the window comes up without taking the keyboard from the person at this computer
//!   quiet          nothing is read and none of the others is looked for later on: for measuring
//!   flood          20 MB go to the log, once
//!   breaks         every kind of mistake is made once, with the words of that file in the panic
//!   clipboard      what the page of processes copies goes to copied.txt, and not into the clipboard of the person at this
//!                  computer; with clipboard-busy another program has that
//!
//! For the sources of `metrics` (processors, memory, battery, network, processes, titles, devices, disks, volumes, cards,
//! details, files), each by its name:
//!
//!   NAME-hangs     it does not answer
//!   NAME-late      it answers a second later
//!   NAME-refused   Windows refuses it
//!   NAME-fails     it fails at once
//!   NAME-odd       its numbers make no sense, or all of it when it has none that count
//!   NAME-zero      its numbers count from 0 again
//!   NAME-stops     its numbers stay what they were; of a disk only what it read and wrote
//!
//!   battery-unknown    Windows does not know of the battery
//!
//!   names          lines of `computer` or `account` and a name that is one of those not to be copied, too; with a line `only`
//!                  the real ones are not
//!   parents        lines of a number and the number of its parent, which is taken for certain
//!   private-hidden the memory of the process of that number is not known
//!
//!   paused         nothing is asked at all
//!   chosen         the process of that number is the one the page of values looks at
//!   power-asleep, power-unknown    what is said of the disks' power
//!   card-asleep, card-unknown      the same of the cards whose names in Windows' device manager have that file's text in them
//!   asks-fail      what is asked of a disk only once fails
//!   created-hidden, sequence-hidden   the process of that number does not say when it began, or which it is
//!   checks-hang, checks-undated    whether it is the same process: no answer, or its beginning cannot be read
//!                  with a number in the file it is only so for that process
//!   sequences-unsupported   Windows has no such numbers
//!   guard-critical, guard-unknown   the process of that number is one Windows stops with, or it is not known
//!   last-critical  the same, only at the last moment before it is ended
//!   end-waits      all was looked at, and nothing is ended yet
//!   end-fails      Windows does not end the process of that number
//!   end-late       it does and says that it does not
//!   end-ignored    it says that it does, and the process goes on
//!   end-slow       a tenth of a second passes before each
//!   rights         each right to a process that is asked for is noted in rights.txt
//!   reads          each reading and each question to a disk is noted in reads.txt
//!
//!   heat-tenths    there is a service for the temperature of the processor, and it says that number, in tenths of a degree.
//!                  Without this file there is none
//!   reader         the service is there without the driver: it says all else
//!   reader-older   there is a service, of a version before this one
//!   heat-offer     it is offered as in what is shipped
//!   heat-impossible    this processor is none for it
//!   heat-answer    what becomes of it when it is to be put into place or taken away: the number the other program ends with.
//!                  Without this file the person refuses. Each time is noted in heat-asked.txt
//!   heat-real      none of these: it is this computer's own, and really done. Only in a virtual machine
//!
//!   made-up.json   a computer that is made up (see [`fake`])
//!   processes.json the processes that are made up (see [`processes`])
//!   draws          what is painted of each curve is noted in drawn.txt
//!
//! For what is started when the person signs in: [`startup`]. For services and connections: [`services`] and [`links`].
//!
//! `SYSTEM_MONITOR_DATA` is the folder of the data. What it has to say it writes to the first folder.

pub(crate) mod fake;
pub mod links;
pub(crate) mod processes;
pub mod services;
pub mod startup;

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{Error, Write as _};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::thread::ThreadId;
use std::time::Duration;

use crate::disk::{Folder, Step};
use crate::metrics::identity::Identity;
use crate::metrics::sys::device::Power;
use crate::metrics::sys::end::Asked;
use crate::metrics::sys::list::Raw;
use crate::metrics::sys::refused;
use crate::metrics::Counters;
use crate::processes::copy::Names;
use crate::settings::store::FILE;
use crate::source::Lack;
use crate::startup::records::FILE as RECORDS;
use crate::system::{Contrast, Look};

fn place() -> Option<&'static PathBuf> {
    static PLACE: OnceLock<Option<PathBuf>> = OnceLock::new();
    PLACE
        .get_or_init(|| std::env::var_os("SYSTEM_MONITOR_TRIAL").map(PathBuf::from))
        .as_ref()
}

pub fn wants(name: &str) -> bool {
    place().is_some_and(|p| p.join(name).exists())
}

/// A line more in the file `name`.
pub fn say(name: &str, line: &str) {
    if let Some(place) = place() {
        let file = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(place.join(name));
        // At once, so that those of several threads do not mix.
        let line = format!("{line}\n");
        let _ = file.and_then(|mut f| f.write_all(line.as_bytes()));
    }
}

/// Before anything of the history is listed or read.
pub fn reads_history(what: &str) {
    if wants("history-asleep") {
        say("history-reads.txt", &format!("{} {what}", now()));
    }
}

/// Microseconds since 1970.
pub fn now() -> u128 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    since.map_or(0, |d| d.as_micros())
}

pub fn is_pseudo() -> bool {
    static PSEUDO: OnceLock<bool> = OnceLock::new();
    *PSEUDO.get_or_init(|| wants("pseudo"))
}

pub fn folder() -> Option<Folder> {
    let path = std::env::var_os("SYSTEM_MONITOR_DATA")?;
    Some(Folder::with_fault(path, |step, name| {
        let full = || Error::from_raw_os_error(112);
        match step {
            Step::Read if name == FILE && wants("read-fails") => Some(Error::from_raw_os_error(32)),
            Step::Read if name == crate::frame::FILE && wants("window-fails") => {
                Some(Error::from_raw_os_error(5))
            }
            Step::Read if name == RECORDS && wants("records-busy") => {
                Some(Error::from_raw_os_error(32))
            }
            Step::Write if name == RECORDS && wants("records-full") => Some(full()),
            Step::Write if name == crate::frame::FILE && wants("delete-fails") => {
                Some(Error::from_raw_os_error(5))
            }
            Step::Write if name == FILE && wants("save-fails") => Some(full()),
            Step::Write if name.starts_with("minutes-") && wants("history-fails") => {
                say("history-fails.txt", &format!("{} fails", now()));
                Some(full())
            }
            Step::Write if name.starts_with("settings-") && wants("keep-fails") => Some(full()),
            _ => None,
        }
    }))
}

/// One for each folder of data, beside the person's own.
pub fn instance() -> Option<String> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let path = std::env::var_os("SYSTEM_MONITOR_DATA")?;
    let mut hash = DefaultHasher::new();
    path.hash(&mut hash);
    Some(format!("SystemMonitorTrial-{:016x}", hash.finish()))
}

pub fn look() -> Option<Look> {
    let contrast = Contrast {
        window: 0x202020,
        text: 0xffffff,
        highlight: 0x8ee3f0,
        on_highlight: 0x263b50,
        link: 0x75e9fc,
        gray: 0xa6a6a6,
        button: 0x202020,
        on_button: 0xffffff,
    };
    let look = Look {
        dark: wants("dark"),
        contrast: wants("contrast").then_some(contrast),
        text: if wants("text-200") { 2. } else { 1. },
    };
    ["dark", "contrast", "text-200"]
        .iter()
        .any(|n| wants(n))
        .then_some(look)
}

/// What is in the file, if it is there.
fn text(name: &str) -> Option<String> {
    let text = std::fs::read_to_string(place()?.join(name)).ok()?;
    Some(text.trim().to_owned())
}

/// Whether the file is there and is of the process, or of all.
fn is_of(name: &str, pid: u32) -> bool {
    text(name).is_some_and(|of| of.is_empty() || of.parse() == Ok(pid))
}

/// Before a process is opened.
pub(crate) fn rights(pid: u32, mask: u32) {
    if wants("rights") {
        say("rights.txt", &format!("{} {pid} {mask:x}", now()));
    }
}

/// What is known of whether Windows stops with it, if not what Windows says.
pub(crate) fn critical(pid: u32) -> Option<Result<bool, Lack>> {
    match (is_of("guard-critical", pid), is_of("guard-unknown", pid)) {
        (true, _) => Some(Ok(true)),
        (_, true) => Some(Err(refused())),
        _ => None,
    }
}

/// Before the first of them is ended.
pub(crate) fn before_ending() {
    waits_while("end-waits");
}

/// What comes of ending it, if that is not to be done.
pub(crate) fn ends(pid: u32) -> Option<Asked> {
    if wants("end-slow") {
        std::thread::sleep(Duration::from_millis(100));
    }
    if is_of("last-critical", pid) {
        Some(Asked::Critical)
    } else if is_of("end-fails", pid) {
        Some(Asked::Refused(refused()))
    } else {
        is_of("end-ignored", pid).then_some(Asked::Taken)
    }
}

/// What is said to have come of it.
pub(crate) fn ended(pid: u32, asked: Asked) -> Asked {
    match is_of("end-late", pid) {
        true => Asked::Refused(refused()),
        false => asked,
    }
}

/// It says that it is there, and waits as long as that file is.
fn wait_there(name: &str, to: &str) {
    if wants(name) {
        say(to, name);
        waits_while(name);
    }
}

fn waits_while(name: &str) {
    while wants(name) {
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// One reading of the source `name`, as the test wants it. `of` is which one of several sources of that name it is.
pub(crate) fn meddle<T: Counters>(
    name: &'static str,
    of: &str,
    read: impl FnOnce() -> Result<T, Lack>,
) -> Result<T, Lack> {
    let of = if of.is_empty() { "-" } else { of };
    let is_noted = wants("reads");
    if is_noted {
        say("reads.txt", &format!("{} {name} begins {of}", now()));
    }
    let read = meddled(name, read);
    if is_noted {
        let how = read
            .as_ref()
            .map_or_else(|l| format!("{l:?}"), |_| "read".to_owned());
        say("reads.txt", &format!("{} {name} ends {of} {how}", now()));
    }
    read
}

/// The numbers of a source the last time.
#[derive(Default)]
struct Last {
    was: Vec<u64>,
    /// What each is counted from, once it was to begin again.
    from: Vec<u64>,
    is_zero: bool,
    times: u64,
}

fn meddled<T: Counters>(
    name: &'static str,
    read: impl FnOnce() -> Result<T, Lack>,
) -> Result<T, Lack> {
    // Each source is read by a thread of its own, and what is known of it goes with that.
    thread_local! {
        static LAST: RefCell<HashMap<&'static str, Last>> = RefCell::default();
    }
    let is = |how: &str| wants(&format!("{name}-{how}"));
    waits_while(&format!("{name}-hangs"));
    if is("late") {
        std::thread::sleep(Duration::from_secs(1));
    }
    if is("refused") {
        return Err(refused());
    }
    if is("fails") {
        return Err(Lack::Unknown);
    }
    let mut read = read()?;
    let (is_odd, is_zero, stops) = (is("odd"), is("zero"), is("stops"));
    let mut counters = read.counters();
    if is_odd && counters.is_empty() {
        return Err(Lack::Unreasonable);
    }
    let mut last = LAST.take();
    let of = last.entry(name).or_default();
    if of.was.len() != counters.len() {
        *of = Last {
            times: of.times,
            ..Default::default()
        };
    }
    of.times += 1;
    let was_zero = std::mem::replace(&mut of.is_zero, is_zero);
    if is_zero && !was_zero {
        of.from = counters.iter().map(|c| **c).collect();
    }
    for (n, counter) in counters.iter_mut().enumerate() {
        let old = of.was.get(n).copied();
        **counter = match old {
            Some(old) if stops && !(name == "disks" && n == 2) => old,
            // Never the same twice, and always less than it was.
            _ if is_odd => u64::MAX - of.times,
            // They are of other processes the next time.
            _ if is_zero && name == "processes" => 0,
            _ => counter.saturating_sub(of.from.get(n).copied().unwrap_or(0)),
        };
    }
    of.was = counters.iter().map(|c| **c).collect();
    LAST.set(last);
    drop(counters);
    Ok(read)
}

/// Who asks: each disk and each volume is asked by one thread.
fn thread_id() -> ThreadId {
    std::thread::current().id()
}

/// Before a disk is asked. The free space of a volume has the code 0 here.
pub(crate) fn asks(path: &str, code: u32, property: Option<u32>) -> Result<(), Lack> {
    if wants("reads") {
        let property = property.map_or(String::new(), |p| format!(" {p}"));
        say(
            "asks.txt",
            &format!("{:?} {code:08x}{property} {path}", thread_id()),
        );
    }
    let is_asked_often = matches!(code, 0 | 0x0007_0020);
    match !is_asked_often && wants("asks-fail") {
        true => Err(Lack::Unknown),
        false => Ok(()),
    }
}

pub(crate) fn power(path: &str) -> Option<Power> {
    if wants("reads") {
        say("asks.txt", &format!("{:?} power {path}", thread_id()));
    }
    match (wants("power-asleep"), wants("power-unknown")) {
        (true, _) => Some(Power::Asleep),
        (_, true) => Some(Power::Unknown),
        _ => None,
    }
}

pub(crate) fn card_power(node: &str) -> Option<Power> {
    let is = |name: &str| text(name).is_some_and(|part| node.contains(&part));
    match (is("card-asleep"), is("card-unknown")) {
        (true, _) => Some(Power::Asleep),
        (_, true) => Some(Power::Unknown),
        _ => None,
    }
}

pub fn number<T: std::str::FromStr>(name: &str) -> Option<T> {
    text(name)?.parse().ok()
}

/// Whether it was copied, if that is not to be to where all programs copy to: a line of whether it is to be kept from the
/// history, and the text as numbers.
pub(crate) fn copies(text: &[u16], is_private: bool) -> Option<bool> {
    if !wants("clipboard") {
        return None;
    }
    let is_free = !wants("clipboard-busy");
    if is_free {
        let units: Vec<String> = text.iter().map(|u| format!("{u:x}")).collect();
        say("copied.txt", &format!("{is_private} {}", units.join(" ")));
    }
    Some(is_free)
}

pub(crate) fn names(mut all: Names) -> Names {
    let lines = text("names").unwrap_or_default();
    if lines.lines().any(|line| line == "only") {
        all.computers.clear();
        all.accounts.clear();
    }
    for line in lines.lines() {
        match line.split_once(' ') {
            Some(("computer", name)) => all.computers.push(name.into()),
            Some(("account", name)) => all.accounts.push(name.into()),
            _ => {}
        }
    }
    all
}

/// Who is to have started whom.
pub(crate) fn parents() -> HashMap<u32, u32> {
    let all = text("parents").unwrap_or_default();
    let pair = |line: &str| {
        let (own, parent) = line.split_once(' ')?;
        Some((own.parse().ok()?, parent.parse().ok()?))
    };
    all.lines().filter_map(pair).collect()
}

pub(crate) fn hide_created(all: &mut [Raw]) {
    if let Some(of) = number::<u32>("created-hidden") {
        let of = all.iter_mut().filter(|p| p.pid == of);
        of.for_each(|p| p.created = 0);
    }
}

pub(crate) fn hide_sequence(all: &mut HashMap<u32, u64>) {
    if let Some(of) = number::<u32>("sequence-hidden") {
        all.remove(&of);
    }
}

/// Before it is looked whether it is the same.
pub(crate) fn checks(of: Identity) -> Identity {
    while is_of("checks-hang", of.pid) {
        std::thread::sleep(Duration::from_millis(20));
    }
    match is_of("checks-undated", of.pid) {
        true => Identity {
            created: None,
            ..of
        },
        false => of,
    }
}
