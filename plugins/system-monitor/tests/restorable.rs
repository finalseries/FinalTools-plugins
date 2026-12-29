//! The acceptance of 05 that may take the whole computer down, or changes it: processes Windows needs, other accounts, the
//! clock, sleep. Only for a virtual machine that can be set back, and none of it begins anywhere else:
//!
//!   set SM_RESTORABLE=1
//!   restorable.exe --ignored --test-threads=1 --nocapture <test>
//!
//! What is protected is told here by calls of these tests' own, and not by the program's (`theirs`).
#![cfg(windows)]

mod asks;
mod person;
mod sample;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use asks::*;
use person::{pause, until, Person, Place, LONG};
use sample::Made;
use serde_json::{json, Value};
use system_monitor::metrics::identity::{Identity, Sequence};
use system_monitor::stop::guard::{Kept, Ours};
use system_monitor::stop::plan::{plan, Listing, NoPlan, Why};
use system_monitor::stop::Op;
use system_monitor::words::{self, Word};
use windows::core::{w, BOOL, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::*;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Accessibility::UIA_ImageControlTypeId;

const ENTER: u16 = 0x0d;

/// Nothing here runs on a computer somebody works at.
fn only_where_it_can_be_set_back() {
    let mut maker = [0_u16; 64];
    let mut bytes = size_of_val(&maker) as u32;
    // SAFETY: the place is of the length said and outlives the call.
    let read = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!(r"HARDWARE\DESCRIPTION\System\BIOS"),
            w!("SystemManufacturer"),
            RRF_RT_REG_SZ,
            None,
            Some(maker.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    };
    let maker = String::from_utf16_lossy(&maker);
    let is_virtual = read.is_ok() && maker.starts_with("QEMU");
    let is_meant = std::env::var("SM_RESTORABLE").as_deref() == Ok("1");
    assert!(is_virtual && is_meant, "not a computer to be set back");
}

/// What one is, as far as ending it goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Told {
    Free,
    Critical,
    Kernel,
    Session,
    Own,
    Host,
    /// Windows does not say.
    Unsure,
    /// It cannot be told from others, and cannot be selected (SM-REQ-305).
    Unknown,
    Gone,
}

struct Held(HANDLE);

impl Drop for Held {
    fn drop(&mut self) {
        // SAFETY: it is the test's own, and closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Whose it is, as text.
fn account(of: &Held) -> Option<String> {
    let mut token = HANDLE::default();
    // SAFETY: all places outlive the calls; what is read is of the length Windows said it needs, and aligned for it.
    unsafe {
        OpenProcessToken(of.0, TOKEN_QUERY, &mut token).ok()?;
        let token = Held(token);
        let mut long = 0;
        let _ = GetTokenInformation(token.0, TokenUser, None, 0, &mut long);
        let mut place = vec![0_u64; (long as usize).div_ceil(8)];
        let at = place.as_mut_ptr();
        GetTokenInformation(token.0, TokenUser, Some(at.cast()), long, &mut long).ok()?;
        let mut text = PWSTR::null();
        ConvertSidToStringSidW((*at.cast::<TOKEN_USER>()).User.Sid, &mut text).ok()?;
        let said = text.to_string().ok();
        LocalFree(Some(HLOCAL(text.0.cast())));
        said
    }
}

/// The list of what is protected (05), from Windows alone. `host` is the FinalTools of whoever is asked besides.
fn theirs(pid: u32, own: u32, host: u32) -> Told {
    if pid == own {
        return Told::Own;
    }
    if pid == host {
        return Told::Host;
    }
    if pid == 4 {
        return Told::Kernel;
    }
    // SAFETY: calls by value, and all places outlive the calls.
    unsafe {
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return match GetLastError() {
                ERROR_INVALID_PARAMETER => Told::Gone,
                _ => Told::Unsure,
            };
        };
        let process = Held(process);
        let mut path = [0_u16; 1024];
        let mut long = path.len() as u32;
        let to = PWSTR(path.as_mut_ptr());
        let has_program =
            QueryFullProcessImageNameW(process.0, PROCESS_NAME_WIN32, to, &mut long).is_ok();
        if !has_program && GetLastError() == ERROR_GEN_FAILURE {
            return Told::Kernel;
        }
        let mut critical = BOOL(0);
        let is_told = IsProcessCritical(process.0, &mut critical).is_ok();
        if is_told && critical.as_bool() {
            return Told::Critical;
        }
        let mut session = 0;
        let has_session = ProcessIdToSessionId(pid, &mut session).is_ok();
        let account = account(&process);
        let is_person = |a: &String| a.starts_with("S-1-5-21-") || a.starts_with("S-1-12-1-");
        if has_session && session != 0 && account.as_ref().is_some_and(|a| !is_person(a)) {
            return Told::Session;
        }
        match is_told && has_session && has_program && account.is_some() {
            true => Told::Free,
            false => Told::Unsure,
        }
    }
}

/// What the program makes of one. Nothing is held or asked for but to look.
fn ours(id: Identity, by: &Arc<Ours>) -> Told {
    match plan(&Op::One(id), &Default::default(), by) {
        Ok(_) => Told::Free,
        Err(NoPlan::Gone) => Told::Gone,
        Err(NoPlan::Refused(all)) => match all[0].why {
            Why::Kept(Kept::Critical) => Told::Critical,
            Why::Kept(Kept::Kernel) => Told::Kernel,
            Why::Kept(Kept::Session) => Told::Session,
            Why::Kept(Kept::Own) => Told::Own,
            Why::Kept(Kept::Host) => Told::Host,
            Why::Unsure(_) => Told::Unsure,
            Why::Unknown => Told::Unknown,
        },
        Err(other) => panic!("{id:?}: {other:?}"),
    }
}

/// The name of each and the one that started it, by its number.
fn names() -> BTreeMap<u32, (String, u32)> {
    let mut all = BTreeMap::new();
    let mut one = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    // SAFETY: the place has its length in it and outlives the calls.
    unsafe {
        let list = Held(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).unwrap());
        let mut is_one = Process32FirstW(list.0, &mut one).is_ok();
        while is_one {
            let name = one.szExeFile.split(|u| *u == 0).next().unwrap();
            let name = String::from_utf16_lossy(name);
            all.insert(one.th32ProcessID, (name, one.th32ParentProcessID));
            is_one = Process32NextW(list.0, &mut one).is_ok();
        }
    }
    all
}

fn listed() -> Vec<Identity> {
    let list = Listing::read().unwrap();
    list.all.iter().map(|p| p.id).collect()
}

/// Whether it is still there.
fn is_there(id: &Identity) -> bool {
    listed().iter().any(|i| i == id)
}

fn parent() -> u32 {
    names()[&std::process::id()].1
}

/// Automatic check 3: two lists of what is protected, neither of which knows of the other.
#[test]
#[ignore = "only in a virtual machine"]
fn both_lists_of_the_protected_are_the_same() {
    only_where_it_can_be_set_back();
    let host = parent();
    let by = Arc::new(Ours::new(Some(host)));
    let named = names();
    let (mut count, mut left_out) = (BTreeMap::<Told, u32>::new(), Vec::new());
    let (mut wrong, mut unsure) = (Vec::new(), Vec::new());
    for id in listed().into_iter().filter(|id| id.pid != 0) {
        let name = named.get(&id.pid).map_or("?", |n| &n.0);
        let before = theirs(id.pid, std::process::id(), host);
        let told = ours(id, &by);
        let after = theirs(id.pid, std::process::id(), host);
        if told == Told::Unknown || told == Told::Gone || before != after || !is_there(&id) {
            left_out.push(format!(
                "{name} {}: {told:?}, {before:?}, {after:?}",
                id.pid
            ));
            continue;
        }
        *count.entry(told).or_default() += 1;
        if told == Told::Unsure {
            unsure.push(name);
        }
        if told != before {
            wrong.push(format!("{name} {}: {told:?} and not {before:?}", id.pid));
        }
    }
    println!("{count:?}\nleft out: {left_out:?}\nunsure: {unsure:?}");
    assert!(wrong.is_empty(), "{wrong:#?}");
    let of = |told| count.get(&told).copied().unwrap_or(0);
    assert!(of(Told::Critical) + of(Told::Unsure) > 5);
}

/// Those that the right to end was asked for so far.
fn asked_for(place: &Place) -> Vec<u32> {
    let all = place.said("rights.txt");
    assert!(!all.is_empty());
    to_end(all)
}

/// Automatic check 3: a person tries it with each that is protected and can be chosen.
#[test]
#[ignore = "only in a virtual machine"]
fn a_person_ends_none_of_the_protected() {
    only_where_it_can_be_set_back();
    let place = Place::new("protected");
    // The oldest first: with "4" in their number there are more than can be drawn, and System is the oldest.
    let person = open_by(&place, "list", "rising");
    let (own, host) = (person.pid, std::process::id());
    let named = names();
    let mut said = BTreeMap::<Told, u32>::new();
    let (mut not_chosen, mut left_out) = (Vec::new(), Vec::new());
    for id in listed().into_iter().filter(|id| id.pid != 0) {
        let told = theirs(id.pid, own, host);
        if matches!(told, Told::Free | Told::Gone) {
            continue;
        }
        let name = named.get(&id.pid).map_or("?", |n| &n.0).to_owned();
        let row = number(id.pid);
        person.goes_to(&t(words::SEARCH));
        person.key(ESCAPE);
        person.types(&id.pid.to_string());
        let mut has_row = false;
        let end = Instant::now() + LONG;
        while !has_row && Instant::now() < end && is_there(&id) {
            has_row = person.row(&row).is_some();
        }
        if !has_row {
            assert!(!is_there(&id), "{name} {} is not shown", id.pid);
            left_out.push(format!("{name} {}", id.pid));
            continue;
        }
        person.presses_row(&row);
        if !id.is_known() {
            person.waits_for(&words::NOT_CHOSEN_UNSURE.text(), LONG);
            person.tries_to_press(&t(words::END_PROCESS));
            pause(300);
            assert!(!is_asked(&person), "{name}");
            not_chosen.push(format!("{name} {}", id.pid));
            continue;
        }
        until("it is chosen", LONG, || {
            (person.row(&row)?.chosen == Some(true)).then_some(())
        });
        person.presses(&t(words::END_PROCESS));
        // Without rights less can be told of it, and then that is what is said.
        let unsure = words::KEPT_UNSURE
            .text()
            .split('（')
            .next()
            .unwrap()
            .to_owned();
        let why = match told {
            Told::Critical => t(words::KEPT_CRITICAL),
            Told::Kernel => t(words::KEPT_KERNEL),
            Told::Session => t(words::KEPT_SESSION),
            Told::Own => t(words::KEPT_OWN),
            Told::Host => t(words::KEPT_HOST),
            _ => unsure,
        };
        person.waits_for(&why, LONG);
        assert!(!is_asked(&person), "{name}");
        *said.entry(told).or_default() += 1;
        person.presses(&t(words::DISMISS));
        person.waits_without(&t(words::DISMISS), LONG);
    }
    println!("{said:?}\ncannot be chosen: {not_chosen:?}\nended meanwhile: {left_out:?}");
    assert!(said.values().sum::<u32>() > 5);
    assert!(asked_for(&place).is_empty());
    assert!(person.is_there());
    person.quits();
}

/// SM-REQ-507: a name and a description that are Windows' own protect nobody.
#[test]
#[ignore = "only in a virtual machine"]
fn those_that_only_look_like_windows_own_are_ended() {
    only_where_it_can_be_set_back();
    let folder = std::env::temp_dir().join(format!("sm-looks-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let place = Place::new("looks");
    let person = open(&place, "list");
    for name in ["svchost.exe", "winlogon.exe", "lsass.exe"] {
        let real: BTreeSet<u32> = of_name(name);
        assert!(!real.is_empty());
        let file = folder.join(name);
        std::fs::copy(sample::of_windows(name), &file).unwrap();
        let line = file.to_str().unwrap();
        let (made, other) = (Made::of(line), Made::of(line));
        asks(&person, made.id(), words::END_PROCESS);
        says_yes(&person, 1);
        person.waits_for(&ended(name, made.id()), LONG);
        assert!(!made.runs() && other.runs());
        assert!(real.is_subset(&of_name(name)));
        assert_eq!(asked_for(&place).last(), Some(&made.id()));
    }
    assert_eq!(asked_for(&place).len(), 3);
    person.quits();
}

fn of_name(name: &str) -> BTreeSet<u32> {
    let all = names().into_iter();
    let of = all.filter(|(_, (n, _))| n.eq_ignore_ascii_case(name));
    of.map(|(pid, _)| pid).collect()
}

/// SM-EDGE-504: Explorer started this, and the window by this.
#[test]
#[ignore = "only in a virtual machine"]
fn explorer_is_not_ended_with_this_below_it() {
    only_where_it_can_be_set_back();
    let named = names();
    // What it was started with may be between them.
    let above = std::iter::successors(Some(std::process::id()), |pid| Some(named.get(pid)?.1));
    let mut above = above.take(8).filter(|pid| {
        let is_it = |n: &(String, u32)| n.0.eq_ignore_ascii_case("explorer.exe");
        named.get(pid).is_some_and(is_it)
    });
    let explorer = above.next().expect("not started by Explorer");
    let below = |all: &BTreeMap<u32, (String, u32)>| {
        let of = all.iter().filter(|(_, (_, parent))| *parent == explorer);
        of.map(|(pid, _)| *pid).collect::<BTreeSet<_>>()
    };
    let before = below(&named);
    let place = Place::new("explorer");
    let person = open(&place, "list");
    chooses(&person, explorer);
    person.presses(&t(words::END_TREE));
    person.waits_for(&t(words::END_EACH), LONG);
    person.presses(&t(words::END_EACH));
    person.waits_for(&t(words::KEPT_OWN), LONG);
    person.waits_for(&t(words::KEPT_HOST), LONG);
    assert!(!is_asked(&person));
    assert!(asked_for(&place).is_empty());
    let after = names();
    assert!(after.contains_key(&explorer) && before.is_subset(&below(&after)));
    person.quits();
}

/// The processes of `SM_OTHERS`, and whose each is: a file with a line of its number and its account for each. Windows
/// does not tell everybody.
fn others() -> BTreeMap<u32, String> {
    let all = std::fs::read_to_string(std::env::var_os("SM_OTHERS").unwrap()).unwrap();
    let line = |l: &str| {
        let (pid, account) = l.trim_start_matches('\u{feff}').split_once(' ')?;
        Some((pid.parse().ok()?, account.trim().to_owned()))
    };
    let all: BTreeMap<_, _> = all.lines().filter_map(line).collect();
    assert_eq!(all.len(), 3);
    all
}

const OTHERS: &str = "smwaits.exe";

/// SM-REQ-518, SM-EDGE-511: of three accounts, this one, another person's and one of Windows' own. Those that Windows does
/// not let this one look at are refused; with `SM_OPEN` none may be.
#[test]
#[ignore = "only in a virtual machine"]
fn those_of_others_are_told_apart() {
    only_where_it_can_be_set_back();
    let is_open = std::env::var_os("SM_OPEN").is_some();
    let all = others();
    let own = account_of(std::process::id());
    let place = Place::new("others");
    let person = open(&place, "list");
    let other_one = words::END_OTHER.with(&["1"]).to_string();
    let system_one = words::END_SYSTEM.with(&["1"]).to_string();
    let unsure = words::KEPT_UNSURE.text();
    let unsure = unsure.split('（').next().unwrap();
    let mut kinds = BTreeSet::new();
    let mut refused = 0;
    for (pid, of) in &all {
        let (is_other, is_system) = (*of != own, !of.starts_with("S-1-5-21-"));
        kinds.insert((is_other, is_system));
        chooses(&person, *pid);
        person.presses(&t(words::END_PROCESS));
        let asked = until("an answer", LONG, || {
            let asked = is_asked(&person);
            (asked || person.finds(unsure)).then_some(asked)
        });
        println!("{of}: asked {asked}");
        if !asked {
            assert!(is_other && !is_open);
            refused += 1;
            person.presses(&t(words::DISMISS));
            person.waits_without(&t(words::DISMISS), LONG);
            continue;
        }
        assert_eq!(person.finds(&other_one), is_other && !is_system, "{of}");
        assert_eq!(person.finds(&system_one), is_system, "{of}");
        person.key(ESCAPE);
        person.waits_without(&t(words::END_WHAT), LONG);
    }
    assert_eq!(kinds.len(), 3);
    assert!(asked_for(&place).is_empty());
    person.quits();

    let place = Place::new("others-group");
    let person = open(&place, "groups");
    person.goes_to(&t(words::SEARCH));
    person.types("smwaits");
    if refused > 0 {
        // Where their program is cannot be read either, so that they are not of the group.
        pause(3000);
        let rows = person.rows().into_iter();
        let rows: Vec<_> = rows.map(|r| r.name).collect();
        println!("{rows:#?}");
        let group = words::MEMBERS.with(&["3"]).to_string();
        assert!(!rows.iter().any(|r| r.contains(&group)));
        assert!(asked_for(&place).is_empty() && of_name(OTHERS).len() == 3);
        return person.quits();
    }
    let members = words::BESIDE.with(&[&words::MEMBERS.with(&["3"])]);
    chooses_row(&person, &members);
    person.presses(&t(words::END_GROUP));
    person.waits_for(&t(words::END_WHAT), LONG);
    for said in [
        other_one,
        system_one,
        t(words::END_TAG_OTHER),
        t(words::END_TAG_SYSTEM),
    ] {
        assert!(person.finds(&said), "{said}");
    }
    assert!(of_name(OTHERS).iter().eq(all.keys()));
    says_yes(&person, 3);
    let is_done = || of_name(OTHERS).is_empty().then_some(());
    until("all of them ended", LONG, is_done);
    let asked: BTreeSet<_> = asked_for(&place).into_iter().collect();
    assert_eq!(asked, all.into_keys().collect());
    person.quits();
}

fn account_of(pid: u32) -> String {
    // SAFETY: a call by value.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) };
    account(&Held(process.unwrap())).unwrap()
}

/// The one that `SM_TARGET` says, as whoever started it knows it: its number, its time in 100 ns since 1601, and its
/// program. While it is held its number is no other's.
fn target() -> (u32, Held) {
    let said = std::env::var("SM_TARGET").unwrap();
    let said: Vec<_> = said.splitn(3, ' ').collect();
    let pid: u32 = said[0].parse().unwrap();
    // SAFETY: calls by value, and places that outlive the calls and are as long as said.
    unsafe {
        let held = Held(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).unwrap());
        let mut times = [FILETIME::default(); 4];
        let [created, exited, kernel, user] = &mut times;
        GetProcessTimes(held.0, created, exited, kernel, user).unwrap();
        let created = u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime);
        let (mut path, mut length) = ([0; 1024], 1024);
        let to = PWSTR(path.as_mut_ptr());
        QueryFullProcessImageNameW(held.0, PROCESS_NAME_WIN32, to, &mut length).unwrap();
        let path = String::from_utf16_lossy(&path[..length as usize]);
        assert_eq!(created.to_string(), said[1]);
        assert!(path.eq_ignore_ascii_case(said[2]), "{path}");
        (pid, held)
    }
}

/// SM-REQ-526, 527: `SM_TARGET` is a `stays_closed` that an administrator started, and this one here is none. It is
/// refused, and that is all: no second time, no other program, and no question of Windows whether to allow it.
#[test]
#[ignore = "only in a virtual machine"]
fn one_of_an_administrator_is_refused_once() {
    only_where_it_can_be_set_back();
    let (pid, _held) = target();
    let place = Place::new("administrators");
    let person = open(&place, "list");
    asks(&person, pid, words::END_PROCESS);
    assert!(asked_for(&place).is_empty());
    let before = names();
    says_yes(&person, 1);
    person.waits_for(&words::END_REFUSED.text(), LONG);
    person.waits_for(&words::MAY_BE_REFUSED.text(), LONG);
    pause(3000);
    assert_eq!(asked_for(&place), [pid]);
    let after = names();
    assert!(after.contains_key(&pid));
    let new = after.iter().filter(|(pid, _)| !before.contains_key(pid));
    let new: Vec<_> = new.map(|(_, of)| of).collect();
    println!("new meanwhile: {new:?}");
    assert!(!new
        .iter()
        .any(|of| of.1 == person.pid || of.0 == "consent.exe"));
    person.quits();
}

/// What the test above needs of itself in the other accounts.
#[test]
#[ignore = "only for the tests to start"]
fn stays() {
    only_where_it_can_be_set_back();
    std::thread::sleep(Duration::from_secs(3600));
}

/// The same of one that everybody may look at and end.
#[test]
#[ignore = "only for the tests to start"]
fn stays_open() {
    lets(w!("D:(A;;GA;;;WD)"));
}

/// The same of one that everybody may look at, and only administrators may end. By itself Windows lets whoever signed in
/// end what they started as an administrator.
#[test]
#[ignore = "only for the tests to start"]
fn stays_closed() {
    lets(w!("D:(A;;GA;;;BA)(A;;0x101000;;;WD)"));
}

/// This process may be used so from now on, and everybody may tell whose it is.
fn lets(text: PCWSTR) {
    only_where_it_can_be_set_back();
    let mut token = HANDLE::default();
    // SAFETY: the process and its token are this one's own, and what Windows made of a text is there until it ends.
    unsafe {
        let made = |text| {
            let mut of = PSECURITY_DESCRIPTOR::default();
            let how = SDDL_REVISION_1;
            ConvertStringSecurityDescriptorToSecurityDescriptorW(text, how, &mut of, None).unwrap();
            of
        };
        let of = made(text);
        SetKernelObjectSecurity(GetCurrentProcess(), DACL_SECURITY_INFORMATION, of).unwrap();
        OpenProcessToken(GetCurrentProcess(), TOKEN_ALL_ACCESS, &mut token).unwrap();
        let of = made(w!("D:(A;;GA;;;WD)"));
        SetKernelObjectSecurity(token, DACL_SECURITY_INFORMATION, of).unwrap();
    }
    std::thread::sleep(Duration::from_secs(3600));
}

fn powershell(what: &str) {
    let done = Command::new("powershell")
        .args(["-NoProfile", "-Command", what])
        .output()
        .unwrap();
    assert!(done.status.success(), "{what}: {done:?}");
}

/// Two that look the same: one is asked about, and is alone in what follows.
fn asked_about(place: &Place) -> (Person, Made, Made) {
    let line = sample::of_windows("where.exe");
    let (made, other) = (Made::of(&line), Made::of(&line));
    let person = open(place, "list");
    asks(&person, made.id(), words::END_PROCESS);
    (person, made, other)
}

fn only_that_one_ends(place: &Place, (person, made, other): (Person, Made, Made)) {
    assert!(is_asked(&person) && made.runs());
    assert!(asked_for(place).is_empty());
    says_yes(&person, 1);
    person.waits_for(&ended("where.exe", made.id()), LONG);
    assert!(!made.runs() && other.runs());
    assert_eq!(asked_for(place), [made.id()]);
    person.quits();
}

/// The clock is another by that much, until this goes.
struct Clock {
    was: SystemTime,
    began: Instant,
}

impl Clock {
    fn by(more: i32, what: &str) -> Clock {
        // First, so that it is right again even if it is not known whether it changed.
        let clock = Clock {
            was: SystemTime::now(),
            began: Instant::now(),
        };
        powershell(&format!("Set-Date (Get-Date).Add{what}({more})"));
        let now = SystemTime::now();
        let gone = now
            .duration_since(clock.was)
            .unwrap_or_else(|e| e.duration());
        assert!(gone > Duration::from_secs(3000), "it still says the same");
        clock
    }
}

impl Drop for Clock {
    fn drop(&mut self) {
        // What it would say by now had nobody changed it.
        let now = self.was + self.began.elapsed();
        let now = now
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default();
        let what = format!(
            "$ErrorActionPreference = 'Stop'; Set-Date ([DateTimeOffset]::FromUnixTimeMilliseconds({}).LocalDateTime)",
            now.as_millis()
        );
        let done = Command::new("powershell")
            .args(["-NoProfile", "-Command", &what])
            .status();
        let is_back = matches!(&done, Ok(done) if done.success());
        // A panic within another one would end all of it, and hide the first.
        if !is_back && std::thread::panicking() {
            eprintln!("THE CLOCK IS NOT SET BACK: {done:?}");
        } else {
            assert!(is_back, "the clock is not set back: {done:?}");
        }
    }
}

/// SM-EDGE-507, SM-REQ-306: needs an administrator. The clock is set back at the end.
#[test]
#[ignore = "only in a virtual machine"]
fn ten_years_more_or_less_change_nothing() {
    only_where_it_can_be_set_back();
    for years in [10, -10] {
        let place = Place::new(&format!("years{years}"));
        let of = asked_about(&place);
        let _clock = Clock::by(years, "Years");
        pause(3000);
        only_that_one_ends(&place, of);
    }
}

/// SM-REQ-306, 503, SM-EDGE-510: needs an administrator. The clock is set back by an hour, and forward again at the end.
#[test]
#[ignore = "only in a virtual machine"]
fn a_clock_set_back_makes_nobody_a_parent() {
    only_where_it_can_be_set_back();
    let line = sample::of_windows("where.exe");
    let of = |made: &Made| {
        let mut all = listed().into_iter();
        all.find(|id| id.pid == made.id()).unwrap()
    };

    // The later one is always the higher one, whatever the clock says.
    let mut all: Vec<_> = (0..500).map(|_| Made::of(&line)).collect();
    let ids: BTreeMap<_, _> = {
        let _clock = Clock::by(-1, "Hours");
        all.extend((0..500).map(|_| Made::of(&line)));
        listed().into_iter().map(|id| (id.pid, id)).collect()
    };
    let ids: Vec<_> = all.iter().map(|made| ids[&made.id()]).collect();
    let rises = ids
        .windows(2)
        .all(|two| match [two[0].sequence, two[1].sequence] {
            [Sequence::Known(a), Sequence::Known(b)] => a < b,
            _ => false,
        });
    assert!(rises && ids[499].created > ids[500].created);
    drop(all);

    // One that has the number of the parent and, by the clock, was there before the child.
    let parent = Made::of(&line);
    let pid = parent.id();
    let child = Made::below(&line, Some(&parent)).unwrap();
    parent.end();
    let _clock = Clock::by(-1, "Hours");
    let again = sample::again_of(&line, &[pid], 1, Duration::from_secs(60));
    let other = again.first().expect("the number is not given again");
    let id = of(other);
    assert!(id.created < of(&child).created);
    let place = Place::new("set-back");
    let by = Arc::new(Ours::new(
        system_monitor::system::host_process().map(|p| p.id),
    ));
    let tree = plan(&Op::Tree(id), &Default::default(), &by);
    assert!(matches!(tree, Err(NoPlan::Alone)), "{:?}", tree.err());
    let person = open(&place, "list");
    looks_closer(&person, child.id());
    person.waits_for(&t(words::NO_PARENT), LONG);
    person.quits();
}

/// SM-EDGE-507: `SM_SLEEP` is what has the computer sleep. Somebody wakes it.
#[test]
#[ignore = "only in a virtual machine"]
fn a_question_outlasts_the_sleep() {
    only_where_it_can_be_set_back();
    let place = Place::new("sleep");
    let of = asked_about(&place);
    // It may be back only after the sleep.
    let mut last = SystemTime::now();
    powershell(&std::env::var("SM_SLEEP").unwrap());
    let slept = until("the sleep", Duration::from_secs(3000), || {
        pause(200);
        let gone = last.elapsed().unwrap_or_default();
        last = SystemTime::now();
        (gone > Duration::from_secs(60)).then_some(gone)
    });
    println!("slept {slept:?}");
    pause(3000);
    only_that_one_ends(&place, of);
}

/// SM-EDGE-506: the question is there when the person signs out. That ends all of this; what was asked for is in the file
/// whose name is said.
#[test]
#[ignore = "only in a virtual machine"]
fn a_question_is_no_yes_when_the_person_signs_out() {
    only_where_it_can_be_set_back();
    let place = Place::new("signs-out");
    let _of = asked_about(&place);
    assert!(asked_for(&place).is_empty());
    let folder = place.data("..").join("..").join("wishes");
    let note = Path::new(&std::env::var_os("SM_NOTE").unwrap()).to_owned();
    std::fs::write(note, folder.to_str().unwrap()).unwrap();
    powershell("logoff");
    pause(60_000);
    panic!("nobody signed out");
}

// --- the whole of it, with the clock, the sleep, the power and the person who signs out ---

/// The page of performance over ten minutes, of the computer as it is.
fn performance(place: &Place) -> Person {
    let items = json!({"performance_range": 10, "interval": 2, "appearance": "dark"});
    let all = json!({"format": 1, "saved": 1, "items": items});
    place.put("settings.json", all.to_string().as_bytes());
    let person = place.open(exe());
    person.stays_back();
    person.presses(&t(words::PERFORMANCE));
    person.waits_for(&words::RANGE_IS.with(&["10 分钟"]), LONG);
    person
}

/// What is told of the first curve.
fn curve(person: &Person) -> String {
    let all = person.things().into_iter();
    let mut all = all.filter(|t| t.kind == UIA_ImageControlTypeId);
    all.next().expect("a curve").name
}

/// How much is missing of it, as it is told. Before its first value there may already be less than a second.
fn gaps(curve: &str) -> &str {
    let mut all = curve.split('，');
    all.find(|part| part.contains("缺口"))
        .expect("what is missing")
}

/// The settings are read as they are: nothing is told of them, and nothing is locked.
fn has_its_settings(person: &Person, appearance: Word) {
    person.presses(&t(words::SETTINGS));
    until("the settings", LONG, || {
        let mut all = person.things().into_iter();
        all.find(|x| x.name == t(appearance) && x.chosen == Some(true))
    });
    for never in [words::LOCKED, words::USE_DEFAULTS] {
        assert!(!person.finds(&never.text()), "{:#?}", person.things());
    }
}

/// SM-EDGE-207, 302, 605: needs an administrator. The curve has no gap and goes on, the process is the same, and the settings
/// are, also for one that starts then.
#[test]
#[ignore = "only in a virtual machine"]
fn ten_years_leave_the_curves_and_the_settings() {
    only_where_it_can_be_set_back();
    let place = Place::new("years");
    let line = sample::of_windows("where.exe");
    let made = Made::of(&line);
    let person = performance(&place);
    let settings = place.read("settings.json");
    person.presses(&t(words::PROCESSES));
    chooses(&person, made.id());
    person.presses(&t(words::PERFORMANCE));
    pause(20_000);
    let first = curve(&person);
    for years in [10, -10] {
        let before = curve(&person);
        let _clock = Clock::by(years, "Years");
        let end = Instant::now() + Duration::from_secs(60);
        while Instant::now() < end {
            let now = curve(&person);
            assert_eq!(gaps(&now), gaps(&before), "{now}");
            assert!(!now.contains(&*words::UNAVAILABLE.text()), "{now}");
            pause(500);
        }
        println!("{years} years: {before} -> {}", curve(&person));
        person.presses(&t(words::PROCESSES));
        let row = until("its row", LONG, || person.row(&number(made.id())));
        assert_eq!(row.chosen, Some(true));
        person.key(ENTER);
        pause(3000);
        let said = person.things();
        for never in ["已结束（", &t(words::IS_UNSURE)[..15]] {
            assert!(!said.iter().any(|x| x.name.contains(never)), "{said:#?}");
        }
        person.key(ESCAPE);
        person.presses(&t(words::PERFORMANCE));
        // Another one, that knows of no other time.
        let other = Place::new(&format!("years{years}"));
        other.put("settings.json", settings.as_ref().unwrap());
        let second = other.open(exe());
        second.stays_back();
        has_its_settings(&second, words::APPEARANCE_DARK);
        second.quits();
    }
    pause(3000);
    let last = curve(&person);
    assert_eq!(gaps(&last), gaps(&first), "{last}");
    has_its_settings(&person, words::APPEARANCE_DARK);
    assert_eq!(place.read("settings.json"), settings);
    person.quits();
}

/// SM-EDGE-110, 303, 604: `SM_SLEEP` is what has the computer sleep. Somebody wakes it.
#[test]
#[ignore = "only in a virtual machine"]
fn a_sleep_is_a_gap_and_no_peak() {
    only_where_it_can_be_set_back();
    let place = Place::new("slept");
    let person = performance(&place);
    person.presses_row(&t(words::NETWORK_TOTAL));
    pause(60_000);
    let before = curve(&person);
    let mut last = SystemTime::now();
    powershell(&std::env::var("SM_SLEEP").unwrap());
    let slept = until("the sleep", Duration::from_secs(3000), || {
        pause(100);
        let gone = last.elapsed().unwrap_or_default();
        last = SystemTime::now();
        (gone > Duration::from_secs(60)).then_some(gone)
    });
    let woke = Instant::now();
    person.presses(&t(words::PROCESSES));
    until("rows", LONG, || (!person.rows().is_empty()).then_some(()));
    println!("slept {slept:?}, at work after {:?}", woke.elapsed());
    assert!(woke.elapsed() < Duration::from_secs(5));
    person.presses(&t(words::PERFORMANCE));
    pause(20_000);
    let after = curve(&person);
    println!("before: {before}");
    println!("after: {after}");
    let gap = after.split("缺口共 ").nth(1).expect("a gap");
    let gap = gap.split('，').next().unwrap();
    let number = |of: &str, unit: &str| -> f64 {
        let before = of.split(unit).next().unwrap();
        let number = before.rsplit(|c: char| c != ' ' && !c.is_ascii_digit());
        number
            .into_iter()
            .next()
            .unwrap()
            .trim()
            .parse()
            .unwrap_or(0.)
    };
    let minutes = if gap.contains('分') {
        number(gap, "分")
    } else {
        0.
    };
    let gap = minutes * 60. + number(gap, "秒");
    assert!((gap - slept.as_secs_f64()).abs() < 15., "{gap} {slept:?}");
    for name in [words::PROCESSOR, words::NETWORK_TOTAL] {
        person.presses_row(&t(name));
        pause(500);
        println!("{}: {}", name.text(), curve(&person));
    }
    person.quits();
}

/// Where the test after the next start finds what this one left: `SM_NOTE` has the folder.
fn left(place: &Place) {
    let note = PathBuf::from(std::env::var_os("SM_NOTE").unwrap());
    let mut file = std::fs::File::create(note).unwrap();
    let folder = place.data("");
    std::io::Write::write_all(&mut file, folder.to_str().unwrap().as_bytes()).unwrap();
    file.sync_all().unwrap();
}

/// That, as the data of a new place.
fn found(name: &str) -> Place {
    let note = PathBuf::from(std::env::var_os("SM_NOTE").unwrap());
    let folder = std::fs::read_to_string(note).unwrap();
    let place = Place::new(name);
    for file in std::fs::read_dir(folder).unwrap() {
        let file = file.unwrap();
        if file.file_type().unwrap().is_file() {
            let name = file.file_name().into_string().unwrap();
            let bytes = std::fs::read(file.path()).unwrap();
            println!("{name}: {} bytes", bytes.len());
            place.put(&name, &bytes);
        }
    }
    place
}

/// SM-REQ-207 where it is the power that goes: it is cut from outside while this changes one setting after the other.
#[test]
#[ignore = "only in a virtual machine"]
fn settings_are_changed_until_the_power_goes() {
    only_where_it_can_be_set_back();
    let place = Place::new(&format!("cut{}", std::process::id()));
    let all = json!({"format": 1, "saved": 1, "items": {"appearance": "dark", "interval": 2}});
    place.put("settings.json", all.to_string().as_bytes());
    let person = place.open(exe());
    person.stays_back();
    person.presses(&t(words::SETTINGS));
    left(&place);
    let end = Instant::now() + Duration::from_secs(300);
    while Instant::now() < end {
        for choice in [words::APPEARANCE_LIGHT, words::APPEARANCE_DARK] {
            person.presses(&t(choice));
        }
    }
    panic!("the power is still there");
}

#[test]
#[ignore = "only in a virtual machine"]
fn settings_are_whole_after_the_power_went() {
    only_where_it_can_be_set_back();
    let place = found("after-cut");
    let bytes = place.read("settings.json").expect("settings");
    let all: Value = serde_json::from_slice(&bytes).expect("JSON");
    println!("{}", all["items"]);
    let appearance = match all["items"]["appearance"].as_str().unwrap() {
        "light" => words::APPEARANCE_LIGHT,
        "dark" => words::APPEARANCE_DARK,
        other => panic!("{other}"),
    };
    assert_eq!(all["items"]["interval"], 2);
    let person = place.open(exe());
    person.stays_back();
    has_its_settings(&person, appearance);
    // It is said that it ended so, and nothing has to be answered.
    assert!(person.finds(&words::ENDED_BADLY_HOST.text()));
    person.quits();
}

/// SM-REQ-208, SM-EDGE-112: a change, and at once the person signs out. That ends all of this.
#[test]
#[ignore = "only in a virtual machine"]
fn a_change_is_made_and_the_person_signs_out() {
    only_where_it_can_be_set_back();
    let place = Place::new("signed-out");
    let all = json!({"format": 1, "saved": 1, "items": {"appearance": "dark", "interval": 2}});
    place.put("settings.json", all.to_string().as_bytes());
    let person = place.open(exe());
    person.stays_back();
    person.presses(&t(words::SETTINGS));
    left(&place);
    person.presses(&t(words::APPEARANCE_LIGHT));
    powershell("logoff");
    pause(60_000);
    panic!("nobody signed out");
}

#[test]
#[ignore = "only in a virtual machine"]
fn the_change_is_there_and_the_end_was_a_good_one() {
    only_where_it_can_be_set_back();
    let place = found("signed-in");
    let person = place.open(exe());
    person.stays_back();
    has_its_settings(&person, words::APPEARANCE_LIGHT);
    let all = person.things();
    for never in [words::ENDED_BADLY, words::ENDED_BADLY_HOST] {
        assert!(
            !all.iter().any(|x| x.name.contains(&*never.text())),
            "{all:#?}"
        );
    }
    person.quits();
}

/// `SM_EXE` is the program as it is shipped, which has its data where the person's are.
fn shipped() -> Person {
    let mut run =
        ft_plugin_run::Run::start(&PathBuf::from(std::env::var_os("SM_EXE").unwrap()), |_| ());
    run.tell(|h| h.open(Some(ft_plugin_run::host::Record::Empty)));
    let person = Person::at(run);
    person.stays_back();
    person
}

/// SM-REQ-212, SM-EDGE-107: whoever this is started as sees `SM_BEFORE`, if it is set, and chooses `SM_CHOOSES`.
#[test]
#[ignore = "only in a virtual machine"]
fn the_shipped_one_has_the_settings_of_the_account() {
    only_where_it_can_be_set_back();
    let choice = |name: &str| match std::env::var(name).as_deref() {
        Ok("light") => Some(words::APPEARANCE_LIGHT),
        Ok("dark") => Some(words::APPEARANCE_DARK),
        Ok("system") => Some(words::APPEARANCE_SYSTEM),
        _ => None,
    };
    let person = shipped();
    println!("{:?}", std::env::var("USERNAME"));
    if let Some(before) = choice("SM_BEFORE") {
        has_its_settings(&person, before);
    }
    if let Some(next) = choice("SM_CHOOSES") {
        person.presses(&t(words::SETTINGS));
        person.presses(&t(next));
        has_its_settings(&person, next);
        pause(2500);
        assert!(!person.finds(&words::UNSAVED.text()));
    }
    // How long it stays, for another beside it.
    let stays = std::env::var("SM_STAYS").ok().and_then(|s| s.parse().ok());
    pause(stays.unwrap_or(0));
    assert_eq!(person::windows(person.pid).len(), 1);
    person.quits();
}

/// SM-EDGE-104: one of the same account runs, as an administrator's or not. A second start opens no other window.
#[test]
#[ignore = "only in a virtual machine"]
fn a_second_start_has_no_window_of_its_own() {
    only_where_it_can_be_set_back();
    let exe = PathBuf::from(std::env::var_os("SM_EXE").unwrap());
    let mut run = ft_plugin_run::Run::start(&exe, |_| ());
    run.tell(|h| h.open(Some(ft_plugin_run::host::Record::Empty)));
    let end = Instant::now() + Duration::from_secs(8);
    while Instant::now() < end {
        assert!(person::windows(run.pid()).is_empty());
        pause(50);
    }
}

// --- what 04 left ---

fn looks_closer(person: &Person, pid: u32) {
    chooses(person, pid);
    person.key(ENTER);
    person.waits_for(&format!("（{pid}）"), LONG);
}

/// What the person sees on Windows key + V, as Windows has it.
fn history() -> Vec<String> {
    let ask = "[Console]::OutputEncoding = [Text.Encoding]::UTF8
        Add-Type -AssemblyName System.Runtime.WindowsRuntime
        $board = [Windows.ApplicationModel.DataTransfer.Clipboard,Windows.ApplicationModel.DataTransfer,ContentType=WindowsRuntime]
        $all = [System.WindowsRuntimeSystemExtensions].GetMethods()
        $wait = @($all | ? { $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and
            $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1' })[0]
        function Wait-For($of, $what) {
            $task = $wait.MakeGenericMethod($what).Invoke($null, @($of)); $task.Wait(); $task.Result }
        if (-not $board::IsHistoryEnabled()) { throw 'there is no history' }
        $said = Wait-For ($board::GetHistoryItemsAsync()) ([Windows.ApplicationModel.DataTransfer.ClipboardHistoryItemsResult,Windows.ApplicationModel.DataTransfer,ContentType=WindowsRuntime])
        if ($said.Status -ne 'Success') { throw $said.Status }
        foreach ($item in $said.Items) { Wait-For ($item.Content.GetTextAsync()) ([string]) }";
    let done = Command::new("powershell")
        .args(["-NoProfile", "-STA", "-Command", ask])
        .output()
        .unwrap();
    assert!(done.status.success() && done.stderr.is_empty(), "{done:?}");
    let said = String::from_utf8_lossy(&done.stdout).into_owned();
    said.lines().map(str::to_owned).collect()
}

/// SM-REQ-433: with the history on, and the clipboard of the person signed in.
#[test]
#[ignore = "only in a virtual machine"]
fn a_command_line_is_not_in_the_history() {
    only_where_it_can_be_set_back();
    let own = std::process::id();
    let (known, secret) = (format!("known-{own}"), format!("secret-{own}"));
    let copy = |text: &str| {
        let units: Vec<u16> = text.encode_utf16().collect();
        system_monitor::clipboard::copy(&units).unwrap();
        pause(1500);
    };
    let line = format!("{} --pass={secret}", sample::of_windows("where.exe"));
    let made = Made::of(&line);
    let place = Place::new("history");
    let person = open(&place, "list");
    copy(&known);
    assert!(history().contains(&known), "{:?}", history());

    looks_closer(&person, made.id());
    person.waits_for(&t(words::COPY_COMMAND), LONG);
    person.presses(&t(words::COPY_COMMAND));
    person.waits_for(&t(words::COMMAND_COPIED), LONG);
    pause(1500);
    let now = Command::new("powershell")
        .args(["-NoProfile", "-Command", "Get-Clipboard -Raw"])
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&now.stdout).trim_end(), line);
    // What comes after it is there again.
    copy(&format!("{known}-later"));
    let all = history();
    println!("{all:?}");
    assert!(all.iter().any(|l| *l == format!("{known}-later")));
    assert!(all.contains(&known));
    assert!(!all.iter().any(|l| l.contains(&secret)));
    person.quits();
}

/// SM-REQ-425 to 427: to be run in two regions. `SM_NOTE` is where the answers of the first are.
#[test]
#[ignore = "only in a virtual machine"]
fn a_search_is_the_same_in_every_region() {
    only_where_it_can_be_set_back();
    let folder = std::env::temp_dir().join("sm-region");
    std::fs::create_dir_all(&folder).unwrap();
    let mut region = [0_u16; 85];
    // SAFETY: the place outlives the call.
    let long = unsafe { windows::Win32::Globalization::GetUserDefaultLocaleName(&mut region) };
    println!("{}", String::from_utf16_lossy(&region[..long as usize]));
    let place = Place::new("region");
    let made: Vec<_> = ["TITLE-info.exe", "tıtle-İNFO.exe"]
        .into_iter()
        .map(|name| {
            let file = folder.join(name);
            std::fs::copy(sample::of_windows("where.exe"), &file).unwrap();
            Made::of(file.to_str().unwrap())
        })
        .collect();
    let person = open(&place, "list");
    let mut found = String::new();
    for text in [
        "title-info",
        "TITLE-INFO",
        "TITLE-info.exe",
        "tıtle",
        "TıTLE",
        "İnfo",
        "iNFO",
        "sm-REGION",
        "SM-regıon",
    ] {
        person.goes_to(&t(words::SEARCH));
        person.key(ESCAPE);
        person.writes(text);
        pause(1000);
        println!("{text}: {} rows", person.rows().len());
        let is_there = |made: &Made| person.row(&number(made.id())).is_some();
        let both: Vec<_> = made.iter().map(is_there).collect();
        found += &format!("{text}: {both:?}\n");
    }
    println!("{found}");
    assert!(found.starts_with("title-info: [true, false]\nTITLE-INFO: [true, false]\n"));
    let note = PathBuf::from(std::env::var_os("SM_NOTE").unwrap());
    match std::fs::read_to_string(&note) {
        Ok(first) => assert_eq!(found, first),
        Err(_) => std::fs::write(&note, found).unwrap(),
    }
    person.quits();
}

/// A folder that was not there before, and goes with all there is in it.
struct Own(PathBuf);

impl Own {
    fn new(within: &Path) -> Own {
        let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
        let name = format!("sm-{}-{}", std::process::id(), since.unwrap().as_nanos());
        let path = within.join(name);
        std::fs::create_dir(&path).unwrap();
        Own(path)
    }
}

impl Drop for Own {
    fn drop(&mut self) {
        // The program that ran from there may take a moment to go.
        let end = Instant::now() + LONG;
        while let Err(e) = std::fs::remove_dir_all(&self.0) {
            if Instant::now() > end {
                println!("{} is left: {e}", self.0.display());
                break;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }
}

/// SM-REQ-123, 334, 424: `SM_SHARE` is a folder that is reached through the network.
#[test]
#[ignore = "only in a virtual machine"]
fn a_program_on_the_network_is_shown_and_not_read() {
    only_where_it_can_be_set_back();
    let share = PathBuf::from(std::env::var_os("SM_SHARE").unwrap());
    let own = Own::new(&share);
    let file = own.0.join("far away.exe");
    std::fs::copy(sample::of_windows("where.exe"), &file).unwrap();
    let made = Made::of(&format!("\"{}\"", file.display()));
    let place = Place::new("network");
    place.wish("reads");
    let person = open(&place, "list");
    looks_closer(&person, made.id());
    person.waits_for(&t(words::LEFT_NETWORK), LONG);
    person.waits_for(file.to_str().unwrap(), LONG);
    let read = place.said("reads.txt");
    assert!(!read.iter().any(|l| l.contains("far away")), "{read:?}");
    person.presses(&t(words::OPEN_PLACE));
    let ask = "[Console]::OutputEncoding = [Text.Encoding]::UTF8
        foreach ($w in (New-Object -ComObject Shell.Application).Windows()) {
            foreach ($i in $w.Document.SelectedItems()) { $i.Path } }";
    let marked = until("the marked file", LONG, || {
        let done = Command::new("powershell")
            .args(["-NoProfile", "-Command", ask])
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&done.stdout).trim().to_owned();
        (!said.is_empty()).then_some(said)
    });
    assert_eq!(marked, file.display().to_string());
    person.quits();
}

/// SM-REQ-404, 418: the processes of three accounts. What is shown of them is printed.
#[test]
#[ignore = "only in a virtual machine"]
fn those_of_others_are_shown() {
    only_where_it_can_be_set_back();
    let place = Place::new("others-shown");
    let person = open(&place, "list");
    for (pid, of) in others() {
        looks_closer(&person, pid);
        // What takes a moment to be read.
        pause(2500);
        let said = person.things().into_iter().map(|t| t.name);
        let said: Vec<_> = said.skip_while(|n| *n != words::DETAILS.text()).collect();
        println!("{of} {pid}: {said:#?}");
        assert!(said.iter().any(|n| n.contains(&t(words::OF_ACCOUNT))));
    }
    person.quits();
}

/// Automatic check 5, before anything else: what records the rights that are asked for has to record this, given and
/// refused. It says of which processes.
#[test]
#[ignore = "only in a virtual machine"]
fn the_right_to_end_is_given_once_and_refused_once() {
    only_where_it_can_be_set_back();
    let line = sample::of_windows("where.exe");
    let (free, locked) = (Made::of(&line), Made::of(&line));
    locked.may_only_be_seen();
    for (made, is_given) in [(&free, true), (&locked, false)] {
        // SAFETY: calls by value; the handle is closed by `Held`.
        let asked = unsafe { OpenProcess(PROCESS_TERMINATE, false, made.id()) }.map(Held);
        assert_eq!(asked.is_ok(), is_given);
        println!("{} given: {is_given}", made.id());
    }
}
