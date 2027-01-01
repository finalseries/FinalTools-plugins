//! The acceptance of 08 that needs the real window, real processes and real connections, with services and connections that
//! are made up where Windows has none of the kind (`src/trial/services.rs`, `src/trial/links.rs`):
//!
//!   cargo test -p system-monitor --features trial --test services
//!   cargo test -p system-monitor --features trial --test services -- --ignored    what takes ten minutes
//!
//! No service is installed, started, stopped or changed here. What needs one is in tests/hosted.rs, for a virtual machine.
#![cfg(windows)]

mod person;
mod sample;

use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, SocketAddr, SocketAddrV6, TcpListener, TcpStream, UdpSocket};
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use person::{has_word, pause, until, Person, Place, Thing, LONG};
use sample::{again, Sample};
use serde_json::{json, Value};
use system_monitor::links;
use system_monitor::services;
use system_monitor::source::Shown;
use system_monitor::words::{self, Word};
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Globalization::{MultiByteToWideChar, CP_OEMCP};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::WindowsAndMessaging::*;

const ENTER: u16 = 0x0d;
const ESCAPE: u16 = 0x1b;
const END: u16 = 0x23;
const HOME: u16 = 0x24;
const LEFT: u16 = 0x25;
const DOWN: u16 = 0x28;
const MENU: u16 = 0x5d;

fn exe() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_system-monitor-plugin"))
}

/// What the sample processes are called.
fn own_name() -> String {
    let own = std::env::current_exe().unwrap();
    own.file_name().unwrap().to_str().unwrap().to_owned()
}

fn seconds(n: u64) -> Duration {
    Duration::from_secs(n)
}

fn t(word: Word) -> String {
    word.text().to_string()
}

/// The sample processes, which are this program too.
#[test]
#[ignore = "only for the tests to start"]
fn sample() {
    sample::does();
}

fn open(place: &Place) -> Person {
    place.wish("clipboard");
    let person = place.open(exe());
    person.is_the_active_one();
    person.stays_back();
    person
}

fn now() -> i64 {
    let since = std::time::SystemTime::UNIX_EPOCH.elapsed().unwrap();
    (since.as_nanos() / 100) as i64 + 116_444_736_000_000_000
}

fn service(name: &str, state: u32, pid: u32) -> Value {
    json!({"name": name, "display": format!("Shown {name}"), "state": state, "pid": pid})
}

/// With it, those of this computer are not among them, of whatever kind.
fn only(mut first: Value) -> Value {
    first["only"] = json!(true);
    first
}

fn with_services(place: &Place, all: &[Value]) {
    place.wish_with("services.json", &Value::from(all.to_vec()).to_string());
}

fn with_links(place: &Place, all: &[Value]) {
    let mut all = all.to_vec();
    if all.iter().any(|of| of["only"] == true) {
        for (address, udp) in [
            ("::", false),
            ("::", true),
            ("0.0.0.0", false),
            ("0.0.0.0", true),
        ] {
            all.push(only(
                json!({"count": 0, "udp": udp, "local": [address, 0, 0]}),
            ));
        }
    }
    place.wish_with("links.json", &Value::from(all).to_string());
}

/// The whole row that has this in it, as it is read out.
fn row(person: &Person, words: &str) -> Option<String> {
    Some(person.row(words)?.name)
}

fn waits_for_row(person: &Person, words: &str, also: &str) -> String {
    let end = Instant::now() + LONG;
    loop {
        let is = row(person, words);
        if let Some(is) = is.as_ref().filter(|row| row.contains(also)) {
            return is.clone();
        }
        assert!(Instant::now() < end, "“{words}” with “{also}”: {is:?}");
        pause(20);
    }
}

fn is_chosen(person: &Person, words: &str) -> bool {
    person
        .row(words)
        .is_some_and(|row| row.chosen == Some(true))
}

/// One field of what is looked at closer.
fn field(person: &Person, name: Word) -> Option<String> {
    let start = words::IS.with(&[&name.text(), ""]);
    let all = person.things().into_iter();
    let mut all = all.filter_map(|thing| Some(thing.name.strip_prefix(&*start)?.to_owned()));
    all.next()
}

fn copied(place: &Place) -> Vec<(bool, String)> {
    let line = |line: String| {
        let (is_private, units) = line.split_once(' ').unwrap();
        let units = units.split(' ').filter(|u| !u.is_empty());
        let units: Vec<u16> = units.map(|u| u16::from_str_radix(u, 16).unwrap()).collect();
        (is_private == "true", String::from_utf16(&units).unwrap())
    };
    place.said("copied.txt").into_iter().map(line).collect()
}

/// What `act` has copied.
fn copies(place: &Place, act: impl FnOnce()) -> (bool, String) {
    let before = copied(place).len();
    act();
    until("copy", LONG, || {
        let mut all = copied(place);
        (all.len() == before + 1).then(|| all.pop().unwrap())
    })
}

// --- 1. what Windows' own tools say ---

type Told = BTreeMap<String, (u32, u32)>;

/// Text of older programs, which is in the letters of the console of this computer.
fn letters(bytes: &[u8]) -> String {
    let mut out = vec![0; bytes.len()];
    // SAFETY: both outlive the call. There are never more units than bytes.
    let long = unsafe { MultiByteToWideChar(CP_OEMCP, Default::default(), bytes, Some(&mut out)) };
    String::from_utf16(&out[..long as usize]).unwrap()
}

/// Each by its name: its state, and the number of its process. When it does not tell of all, it says so, and where the rest
/// begins; then it is asked again with more room.
fn told_by_sc() -> Told {
    // Windows gives no more than 256 KB at a time.
    let told = (14..=18).find_map(|n| told_by_sc_in(1 << n));
    told.expect("all of them")
}

fn told_by_sc_in(room: u32) -> Option<Told> {
    let done = Command::new("sc.exe")
        .args(["queryex", "type=", "service", "state=", "all"])
        .args(["bufsize=", &room.to_string()])
        .output()
        .unwrap();
    assert!(done.status.success(), "{}", done.status);
    let all = letters(&done.stdout);
    // What it says itself begins like this in every language, and nothing of a service does.
    if all.lines().any(|line| line.starts_with("[SC]")) {
        return None;
    }
    let told: Told = all.split("\r\n\r\n").filter_map(told_of_one).collect();
    assert!(told.len() > 50, "only {} were understood", told.len());
    Some(told)
}

/// What is said of one. The words before the colons are in the language of Windows, and their order is not: its name, how it
/// is shown, its kind, its state, two results, two of how far it is, the number of its process, and what else is of it.
fn told_of_one(text: &str) -> Option<(String, (u32, u32))> {
    let lines = text.trim().lines();
    let all: Vec<&str> = lines.filter_map(|l| Some(l.split_once(':')?.1)).collect();
    if all.is_empty() {
        return None;
    }
    assert_eq!(all.len(), 10, "{text}");
    let number = |n: usize| all[n].split_whitespace().next()?.parse().ok();
    let state = number(3).unwrap_or_else(|| panic!("no state: {text}"));
    let process = number(8).unwrap_or_else(|| panic!("no process: {text}"));
    Some((all[0].trim().to_owned(), (state, process)))
}

#[test]
fn what_that_tool_says_is_understood_in_other_languages() {
    let text = "\r\nSERVICE_NAME: Eins\r\nANZEIGENAME: Der: erste\r\n        TYP                : 10  WIN32_OWN_PROCESS  \r\n        \
        STATUS             : 4  RUNNING \r\n                                (STOPPABLE, ACCEPTS_SHUTDOWN)\r\n        \
        WIN32_BEENDIGUNGSCODE    : 0  (0x0)\r\n        DIENST_BEENDIGUNGSCODE : 0  (0x0)\r\n        PRUEFPUNKT : 0x0\r\n        \
        WARTEHINWEIS : 0x0\r\n        PROZESS-ID : 1234\r\n        KENNZEICHNUNGEN :";
    assert_eq!(told_of_one(text), Some(("Eins".to_owned(), (4, 1234))));
    assert_eq!(told_of_one("\r\n"), None);
}

fn told_by_us() -> Told {
    let mut hub = services::hub::Hub::new(std::sync::Arc::new(|_| unreachable!()), || ());
    let pace = services::hub::Pace {
        interval: seconds(1),
        with_configs: false,
    };
    let rows = until("the services", LONG, || {
        hub.tick(pace, Instant::now());
        let snapshot = hub.snapshot(Instant::now());
        matches!(snapshot.states, Shown::Value(())).then_some(snapshot.rows)
    });
    let told: Told = rows
        .iter()
        .map(|row| {
            use services::Is;
            let state = match row.of.is {
                Is::Stopped => 1,
                Is::Starting => 2,
                Is::Stopping => 3,
                Is::Running => 4,
                Is::Resuming => 5,
                Is::Pausing => 6,
                Is::Paused => 7,
                Is::Odd(number) => number,
            };
            let name = row.of.name.shown();
            (name, (state, row.of.host.pid().unwrap_or(0)))
        })
        .collect();
    assert_eq!(told.len(), rows.len());
    told
}

/// SM-REQ-801 to 803: the same names, states and numbers, with no driver among them.
#[test]
fn the_services_are_those_of_windows_own_tool() {
    let before = told_by_sc();
    let own = told_by_us();
    let after = told_by_sc();
    let later = told_by_us();
    let steady: Told = before
        .iter()
        .filter(|(name, is)| after.get(*name) == Some(is))
        .map(|(name, is)| (name.clone(), *is))
        .collect();
    for (name, is) in &steady {
        assert_eq!(own.get(name), Some(is), "{name}");
    }
    // One may have come and gone between: what is there before and after the other was asked is there.
    let is_more = |name: &&String| later.contains_key(*name) && !after.contains_key(*name);
    let more: Vec<_> = own.keys().filter(is_more).collect();
    println!(
        "{} are the same, and {more:?} are not told of",
        steady.len()
    );
    assert!(more.is_empty());
}

type Row = (bool, (IpAddr, u32, u16), Option<(IpAddr, u32, u16)>, u32);

fn told_by_netstat() -> BTreeSet<Row> {
    let end = |text: &str| {
        let (address, port) = text.rsplit_once(':')?;
        let address = address.trim_matches(['[', ']']);
        let (address, zone) = address.split_once('%').unwrap_or((address, "0"));
        Some((
            address.parse().ok()?,
            zone.parse().ok()?,
            port.parse().ok()?,
        ))
    };
    let done = Command::new("netstat.exe").arg("-ano").output().unwrap();
    assert!(done.status.success(), "{}", done.status);
    let all = String::from_utf8_lossy(&done.stdout);
    all.lines()
        .filter_map(|line| {
            let parts: Vec<_> = line.split_whitespace().collect();
            let owner = parts.last()?.parse().ok()?;
            match parts[0] {
                // What waits for others has no other end, and there it is written as zeros.
                "TCP" => {
                    let other = end(parts[2]).filter(|of| (of.1, of.2) != (0, 0));
                    Some((false, end(parts[1])?, other, owner))
                }
                "UDP" => Some((true, end(parts[1])?, None, owner)),
                _ => None,
            }
        })
        .collect()
}

/// SM-REQ-816, 817.
#[test]
fn the_connections_are_those_of_windows_own_tool() {
    // Those of one network alone are written with its number (SM-REQ-822).
    let near = told_by_netstat().into_iter().find_map(|of| match of.1 {
        (IpAddr::V6(address), zone, _) if zone != 0 => Some((address, zone)),
        _ => None,
    });
    println!("in a network of its own: {}", near.is_some());
    let near = near.map(|(address, zone)| SocketAddr::V6(SocketAddrV6::new(address, 0, 0, zone)));
    let mut at: Vec<SocketAddr> = vec!["127.0.0.1:0".parse().unwrap(), "[::1]:0".parse().unwrap()];
    at.extend(near);
    let mut doors: Vec<_> = at.iter().map(|at| TcpListener::bind(at).unwrap()).collect();
    let udp: Vec<_> = at.iter().map(|at| UdpSocket::bind(at).unwrap()).collect();
    let both: Vec<_> = doors
        .iter()
        .map(|door| {
            let to = TcpStream::connect(door.local_addr().unwrap()).unwrap();
            (to, door.accept().unwrap())
        })
        .collect();
    doors.push(TcpListener::bind("[::]:0").unwrap());
    let own = || {
        // What was read before is not taken for what is there now.
        let mut hub = links::hub::Hub::new(|| ());
        until("the connections", LONG, || {
            hub.tick(seconds(1), Instant::now());
            let snapshot = hub.snapshot(Instant::now());
            let is_read = |(_, of): &(_, Shown<()>)| matches!(of, Shown::Value(()));
            (snapshot.kinds.len() == 4 && snapshot.kinds.iter().all(is_read)).then(|| {
                let end = |of: &links::End| (of.address, of.zone, of.port);
                let rows = snapshot.rows.iter();
                rows.map(|of| {
                    let key = &of.key;
                    let remote = match of.key.is_udp {
                        true => None,
                        false => key.remote.as_ref().map(end),
                    };
                    (key.is_udp, end(&key.local), remote, key.owner)
                })
                .collect::<BTreeSet<Row>>()
            })
        })
    };
    let first = told_by_netstat();
    let me = std::process::id();
    let end = |of: SocketAddr| {
        let zone = match of {
            SocketAddr::V6(of) => of.scope_id(),
            SocketAddr::V4(_) => 0,
        };
        (of.ip(), zone, of.port())
    };
    // What it says is understood: all that this test has opened is in it.
    let listens = doors.iter().map(|x| (false, x.local_addr().unwrap(), None));
    let waits = udp.iter().map(|x| (true, x.local_addr().unwrap(), None));
    let ends = both.iter().flat_map(|(one, (other, _))| [one, other]);
    let ends = ends.map(|x| (false, x.local_addr().unwrap(), Some(x.peer_addr().unwrap())));
    for (is_udp, local, remote) in listens.chain(waits).chain(ends) {
        let row = (is_udp, end(local), remote.map(end), me);
        assert!(first.contains(&row), "one of the test's own is not told of");
    }
    let one = own();
    let second = told_by_netstat();
    let two = own();
    let missing: Vec<_> = first
        .intersection(&second)
        .filter(|of| !one.contains(of))
        .collect();
    let more: Vec<_> = one
        .intersection(&two)
        .filter(|of| !second.contains(of))
        .collect();
    // Where this computer is connected to is not told.
    let count = |all: &[&Row]| {
        let udp = all.iter().filter(|of| of.0).count();
        format!("{} of TCP and {udp} of UDP", all.len() - udp)
    };
    println!("{} and {}", one.len(), second.len());
    assert!(missing.is_empty(), "missing: {}", count(&missing));
    assert!(more.is_empty(), "more: {}", count(&more));
    assert!(one.iter().filter(|of| of.3 == me).count() > at.len() * 4);
}

// --- 2. in which process a service is ---

/// SM-REQ-803, 808, 809: with no number, and with that of a process that has nothing to do with it.
#[test]
fn a_service_is_said_to_be_in_a_process_only_when_it_is() {
    let place = Place::new("numbers");
    let other = Sample::new("waits");
    let states = [1, 2, 3, 4, 5, 6, 7, 42];
    let mut all = Vec::new();
    for state in states {
        all.push(service(&format!("SmNone{state}"), state, 0));
        all.push(service(&format!("SmOther{state}"), state, other.id()));
    }
    with_services(&place, &all);
    let person = open(&place);
    person.presses(&t(words::SERVICES));
    person.searches(&t(words::SERVICES_SEARCH), "SmNone");
    let said = |state: u32| match state {
        1 => words::SERVICE_STOPPED.text(),
        2 => words::SERVICE_STARTING.text(),
        3 => words::SERVICE_STOPPING.text(),
        4 => words::SERVICE_RUNNING.text(),
        5 => words::SERVICE_RESUMING.text(),
        6 => words::SERVICE_PAUSING.text(),
        7 => words::SERVICE_PAUSED.text(),
        _ => "（原始数值 42）".into(),
    };
    for state in states {
        let name = format!("Shown SmNone{state}");
        let row = waits_for_row(&person, &name, &said(state));
        let why = match state {
            1 => words::NOT_RUNNING,
            _ => words::NO_PROCESS,
        };
        let end = format!("进程编号 {0}，进程名称 {0}", why.text());
        assert!(row.ends_with(&end), "{row}");
    }
    person.searches(&t(words::SERVICES_SEARCH), "SmOther");
    for state in states {
        let name = format!("Shown SmOther{state}");
        let row = waits_for_row(&person, &name, &said(state));
        let is = |word: Word| row.ends_with(&format!("进程名称 {}", word.text()));
        match state {
            1 => assert!(is(words::NOT_RUNNING), "{row}"),
            // Only of these four does Windows say that the number is good.
            4..=7 => assert!(row.contains(&other.id().to_string()), "{row}"),
            _ => {
                assert!(is(words::UNSURE_PROCESS), "{row}");
                person.presses_row(&name);
                let why = words::GO_TO_PROCESS_NOT.text().replace("{}", "");
                person.waits_for(&why, LONG);
            }
        }
    }
    person.quits();
}

/// So many samples are made, that Windows gives the numbers of ten of them to others soon.
const MANY: usize = 60;
const TIMES: usize = 10;

/// SM-REQ-808: their numbers were read, and by the time the processes are looked at others have them.
#[test]
fn whoever_gets_the_number_of_a_service_next_is_not_its_process_ten_times() {
    let place = Place::new("services-again");
    // By the process, the last first: any that is said to run in `where.exe` comes before those of this program, and those
    // that run in none come last. So it is seen without going through all of them.
    let items = json!({"services_sort": "process", "services_order": "falling"});
    let all = json!({"format": 1, "saved": 1, "items": items});
    place.put("settings.json", all.to_string().as_bytes());
    let person = open(&place);
    let first: Vec<_> = (0..MANY).map(|_| Sample::new("waits")).collect();
    let numbers: Vec<_> = first.iter().map(Sample::id).collect();
    let name = |n: usize| format!("SmGone{n:02}");
    let all = |state: u32| {
        let all = numbers.iter().enumerate();
        all.map(|(n, pid)| service(&name(n), state, *pid))
            .collect::<Vec<_>>()
    };
    with_services(&place, &all(4));
    person.presses(&t(words::SERVICES));
    for (n, pid) in numbers.iter().enumerate() {
        person.searches(&t(words::SERVICES_SEARCH), &name(n));
        let of = format!("进程编号 {pid}，进程名称 {}", own_name());
        waits_for_row(&person, &format!("Shown {}", name(n)), &of);
    }
    // All of them are looked for now, and not only the last.
    person.searches(&t(words::SERVICES_SEARCH), "SmGone");
    let found = words::SERVICES_FOUND.text();
    let found = found.split("，").next().unwrap();
    person.waits_for(&found.replace("{}", &MANY.to_string()), LONG);
    until("the first of them", LONG, || {
        let rows = person.rows();
        let row = rows.iter().find(|row| row.name.contains("SmGone"));
        row.filter(|row| row.name.contains(&own_name())).map(drop)
    });
    let before = place.said("services.txt").len();
    place.wish("service-waits");
    until("the numbers were read", LONG, || {
        (place.said("services.txt").len() > before).then_some(())
    });
    drop(first);
    let second = again(&numbers, TIMES, seconds(90));
    assert!(second.len() >= TIMES);
    // As Windows has it then: they have stopped. The number may still be there.
    let after = numbers.iter().enumerate();
    let after = after.map(|(n, pid)| format!("{} 1 {}\n", name(n), pid * (n as u32 % 2)));
    place.wish_with("service-states", &after.collect::<String>());
    place.unwish("service-waits");
    person.sees_all_the_while("SmGone", "where.exe", seconds(5));
    let of = |pid: u32| numbers.iter().position(|n| *n == pid).unwrap();
    for made in &second {
        let name = name(of(made.id()));
        person.searches(&t(words::SERVICES_SEARCH), &name);
        let row = waits_for_row(
            &person,
            &format!("Shown {name}"),
            &t(words::SERVICE_STOPPED),
        );
        assert!(row.ends_with(&format!("进程名称 {}", words::NOT_RUNNING.text())));
    }
    // Nor is one of them beside another in the page of processes.
    person.presses(&t(words::PROCESSES));
    for made in &second {
        person.searches(&t(words::SEARCH), &made.id().to_string());
        let row = waits_for_row(&person, &format!("进程编号 {}", made.id()), "where.exe");
        assert!(!row.contains("服务"), "{row}");
    }
    println!("{} numbers were given again", second.len());
    person.quits();
}

// --- 3. in which process a connection is ---

/// Looked for by its port, it is of nobody who is known, stays so, and leads to no process.
/// C20: only with what does it, each time by that and nothing else, and what became of it is told. What is asked for here is
/// written down and done by nobody.
#[test]
fn an_administrator_has_one_started_or_stopped() {
    let place = Place::new("service-acts");
    let mut runs = service("FtMadeRuns", 4, 0);
    runs["stops"] = json!(true);
    with_services(&place, &[runs, service("FtMadeRests", 1, 0)]);
    let person = open(&place);
    person.presses(&t(words::SERVICES));
    person.waits_for(&t(words::SERVICES_REMARK), LONG);
    person.searches(&t(words::SERVICES_SEARCH), "FtMade");
    waits_for_row(&person, "FtMadeRuns", "");
    person.presses_row("FtMadeRuns");
    person.tries_to_press(&t(words::SERVICE_STOP));
    pause(500);
    assert!(place.said("acts-asked.txt").is_empty());

    place.wish("reader");
    person.waits_for(&t(words::SERVICES_ASKS), LONG);
    let hex = |name: &str| -> String { name.encode_utf16().map(|u| format!("{u:04x}")).collect() };
    let mut asked = Vec::new();
    for (name, button, verb, done, not) in [
        (
            "FtMadeRuns",
            words::SERVICE_STOP,
            "stop-service",
            words::SERVICE_IS_STOPPED,
            words::SERVICE_NOT_STOPPED,
        ),
        (
            "FtMadeRests",
            words::SERVICE_START_IT,
            "start-service",
            words::SERVICE_IS_STARTED,
            words::SERVICE_NOT_STARTED,
        ),
    ] {
        person.presses_row(name);
        let shown = format!("\u{2068}Shown {name}\u{2069}");
        // Whoever says no to Windows is told that it is as it was.
        person.presses_last(&t(button));
        let refused = not.with(&[&shown, &words::HEAT_REFUSED.text()]);
        person.waits_to_hear(&refused, LONG);
        place.wish_with("acts-answer", "0");
        person.presses_last(&t(button));
        person.waits_to_hear(&done.with(&[&shown]), LONG);
        place.unwish("acts-answer");
        asked.extend([(); 2].map(|()| format!("{verb} {}", hex(name))));
    }
    person.closes();
    assert_eq!(place.said("acts-asked.txt"), asked);
}

fn is_unsure(person: &Person, port: u16) {
    let own = format!("127.0.0.1:{port}");
    person.searches(&t(words::LINKS_SEARCH), &port.to_string());
    let unsure = t(words::UNSURE_PROCESS);
    waits_for_row(person, &own, &unsure);
    let end = Instant::now() + seconds(1);
    while Instant::now() < end {
        let row = row(person, &own).unwrap();
        assert!(row.contains(&unsure) && !row.contains(".exe"), "{row}");
    }
    person.presses_row(&own);
    let not = words::GO_TO_PROCESS_NOT.text().replace("{}", "");
    person.waits_for(&not, LONG);
}

fn is_still_there(pid: u32) -> bool {
    // SAFETY: a call by value; the handle is closed once.
    unsafe {
        let of = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid);
        of.is_ok_and(|of| CloseHandle(of).is_ok())
    }
}

/// SM-REQ-824, SM-EDGE-804: the doors are given to another, and whoever opened them ends.
#[test]
fn a_connection_is_not_of_whoever_has_it_from_another_ten_times() {
    let place = Place::new("links-given");
    let person = open(&place);
    let holder = Sample::new("waits");
    // At first the window has seen whose they were, and then it has not.
    for has_seen in [true, false] {
        person.presses(&t(if has_seen { words::LINKS } else { words::ABOUT }));
        let first: Vec<_> = (0..TIMES)
            .map(|_| Sample::new("listens=127.0.0.1:0"))
            .collect();
        let doors: Vec<(u32, u16)> = first.iter().map(|of| (of.id(), of.port())).collect();
        if has_seen {
            for (pid, port) in &doors {
                person.searches(&t(words::LINKS_SEARCH), &port.to_string());
                let of = format!("{}，进程编号 {pid}", own_name());
                waits_for_row(&person, &of, &format!("127.0.0.1:{port}，"));
            }
        }
        for mut one in first {
            one.tell(&holder.id().to_string());
            one.hears("ready");
        }
        let are_still_theirs = || {
            let told = told_by_netstat();
            let told: BTreeSet<_> = told.iter().map(|of| (of.3, of.1 .2)).collect();
            doors.iter().all(|of| told.contains(of))
        };
        assert!(are_still_theirs(), "Windows says something else by now");
        person.presses(&t(words::LINKS));
        for (_, port) in &doors {
            is_unsure(&person, *port);
        }
        assert!(are_still_theirs(), "Windows says something else by now");
        // Windows does not let go of whoever opened it, and so nobody gets the number. That is in the next test.
        let kept = doors.iter().filter(|(pid, _)| is_still_there(*pid));
        println!("Windows keeps the numbers of {}", kept.count());
    }
    person.quits();
}

/// SM-REQ-824: others get their numbers. The connections are made up, and the processes are real.
#[test]
fn whoever_gets_the_number_of_a_connection_next_is_not_its_process_ten_times() {
    let place = Place::new("links-again");
    let first: Vec<_> = (0..MANY).map(|_| Sample::new("waits")).collect();
    let numbers: Vec<_> = first.iter().map(Sample::id).collect();
    let created = now();
    let port = |n: usize| 61000 + n as u16;
    let link = |(n, pid): (usize, &u32)| {
        json!({"only": true, "local": ["127.0.0.1", 0, port(n)], "remote": ["192.0.2.1", 0, 443],
            "state": 5, "owner": pid, "created": created})
    };
    let all: Vec<_> = numbers.iter().enumerate().map(link).collect();
    // The window sees whose one half is, and of the other half it hears when it is too late.
    let half = MANY / 2;
    with_links(&place, &all[..half]);
    let person = open(&place);
    person.presses(&t(words::LINKS));
    for (n, pid) in numbers[..half].iter().enumerate() {
        person.searches(&t(words::LINKS_SEARCH), &port(n).to_string());
        let of = format!("{}，进程编号 {pid}", own_name());
        waits_for_row(&person, &of, &format!("127.0.0.1:{}，", port(n)));
    }
    person.presses(&t(words::ABOUT));
    with_links(&place, &all);
    drop(first);
    // Of each half for itself: which numbers Windows gives again is chance, and it may be twenty of one and none of the other.
    let mut second = again(&numbers[..half], TIMES / 2, seconds(150));
    second.extend(again(&numbers[half..], TIMES / 2, seconds(150)));
    let at = |pid: u32| numbers.iter().position(|n| *n == pid).unwrap();
    let (seen, unseen): (Vec<_>, Vec<_>) =
        second.iter().map(|of| at(of.id())).partition(|n| *n < half);
    println!(
        "{} and {} numbers were given again",
        seen.len(),
        unseen.len()
    );
    assert!(second.len() >= TIMES && !seen.is_empty() && !unseen.is_empty());
    person.presses(&t(words::LINKS));
    for n in seen.into_iter().chain(unseen) {
        is_unsure(&person, port(n));
    }
    person.quits();
}

/// SM-REQ-825, 826: whoever has no number is of nobody, and of two services it is not known which.
#[test]
fn what_is_of_nobody_or_of_several_is_said_so() {
    let place = Place::new("nobody");
    let two = Sample::new("waits");
    let created = now();
    let link = |port: u16, state: u32, owner: u32| {
        json!({"local": ["127.0.0.1", 0, port], "remote": ["192.0.2.1", 0, 443],
            "state": state, "owner": owner, "created": created})
    };
    with_links(
        &place,
        &[
            only(link(61001, 11, 0)),
            link(61002, 5, 0),
            link(61003, 5, two.id()),
        ],
    );
    let host = [("SmA", 4, two.id()), ("SmB", 4, two.id())];
    with_services(
        &place,
        &host.map(|(name, state, pid)| service(name, state, pid)),
    );
    let person = open(&place);
    person.presses(&t(words::LINKS));
    person.searches(&t(words::LINKS_SEARCH), "443");
    for port in [61001, 61002] {
        let row = waits_for_row(&person, &format!("127.0.0.1:{port}"), "状态");
        assert!(row.contains(&t(words::NO_PROCESS)), "{row}");
        assert!(!row.contains(&t(words::UNSURE_PROCESS)), "{row}");
    }
    let row = waits_for_row(&person, "127.0.0.1:61003", "2 个服务");
    assert!(row.contains("Shown SmA"), "{row}");
    person.presses_row("127.0.0.1:61003");
    person.key(ENTER);
    person.waits_for(&t(words::LINK_OF_SEVERAL), LONG);
    let all = until("its services", LONG, || {
        field(&person, words::LINK_SERVICES)
    });
    assert!(
        all.contains("Shown SmA") && all.contains("Shown SmB"),
        "{all}"
    );
    // What it goes by, and that this is no proof.
    assert!(person.finds(&t(words::OWNER_WHAT)));
    person.quits();
}

/// SM-REQ-820 to 822, SM-EDGE-803, 809.
#[test]
fn every_state_and_every_end_is_said_as_it_is() {
    let place = Place::new("states");
    let me = std::process::id();
    let link = |port: u16, state: u32| {
        json!({"local": ["10.1.2.3", 0, port], "remote": ["192.0.2.1", 0, 443],
            "state": state, "owner": me, "created": now()})
    };
    let mut all: Vec<Value> = (1..=12).map(|n| link(61000 + n as u16, n)).collect();
    all.push(link(61042, 42));
    // The same in everything, twice.
    all.push(link(61050, 5));
    all.push(all.last().unwrap().clone());
    for (local, port) in [
        ("2001:db8:0:0:0:0:0:1", 1),
        ("fe80::1", 443),
        ("::ffff:192.0.2.9", 65535),
    ] {
        let zone = if local.starts_with("fe80") { 7 } else { 0 };
        all.push(
            json!({"local": [local, zone, port], "remote": ["::", 0, 0], "state": 2,
            "owner": me, "created": now()}),
        );
        all.push(json!({"local": [local, zone, port], "udp": true, "owner": me}));
    }
    all[0] = only(all[0].take());
    with_links(&place, &all);
    let person = open(&place);
    person.presses(&t(words::LINKS));
    person.searches(&t(words::LINKS_SEARCH), "6");
    person.key(ESCAPE);
    person.waits_for(&words::LINKS_COUNT.with(&["21"]), LONG);
    for n in 1..=12 {
        let port = 61000 + n;
        person.searches(&t(words::LINKS_SEARCH), &port.to_string());
        let (word, english) = links::table::state(n).unwrap();
        let said = format!("状态 {}", word.text());
        let row = waits_for_row(&person, &format!("10.1.2.3:{port}"), &said);
        assert!(row.contains(english), "{row}");
    }
    person.searches(&t(words::LINKS_SEARCH), "61042");
    waits_for_row(&person, "10.1.2.3:61042", "（原始数值 42）");
    person.searches(&t(words::LINKS_SEARCH), "61050");
    waits_for_row(&person, "10.1.2.3:61050", "2 笔相同");
    for (of, shown) in [
        ("2001", "[2001:db8::1]:1"),
        ("fe80", "[fe80::1%7]:443"),
        ("ffff", "[::ffff:192.0.2.9]:65535"),
    ] {
        person.searches(&t(words::LINKS_SEARCH), of);
        person.waits_for(shown, LONG);
        let rows: Vec<Thing> = person.rows();
        let of: Vec<_> = rows.iter().filter(|row| row.name.contains(shown)).collect();
        assert_eq!(of.len(), 2, "{rows:?}");
        assert!(of
            .iter()
            .all(|row| row.name.contains(&t(words::NOT_OF_GROUPS))));
    }
    person.quits();
}

/// SM-REQ-823, 828: only its state is another, then it is gone, and then there is one with the same addresses and ports.
#[test]
fn a_connection_ends_and_another_is_not_taken_for_it() {
    let place = Place::new("link-ends");
    let me = std::process::id();
    let link = |state: u32, owner: u32, created: i64| {
        only(
            json!({"local": ["10.1.2.3", 0, 61001], "remote": ["192.0.2.1", 0, 443],
            "state": state, "owner": owner, "created": created}),
        )
    };
    let created = now();
    with_links(&place, &[link(5, me, created)]);
    let person = open(&place);
    person.presses(&t(words::LINKS));
    let own = "10.1.2.3:61001";
    let is = |state: u32| {
        let (word, _) = links::table::state(state).unwrap();
        waits_for_row(&person, own, &format!("状态 {}", word.text()))
    };
    is(5);
    person.presses_row(own);
    person.key(ENTER);
    person.waits_for(&t(words::COPY_REMOTE), LONG);
    with_links(&place, &[link(8, me, created)]);
    is(8);
    assert!(is_chosen(&person, own));
    // As it waits for its end, Windows says that it is of nobody.
    with_links(&place, &[link(11, 0, created)]);
    is(11);
    until("not chosen", LONG, || {
        (!is_chosen(&person, own)).then_some(())
    });
    person.waits_for(&t(words::LINK_GONE), LONG);
    with_links(&place, &[link(5, me, now())]);
    is(5);
    pause(3000);
    assert!(!is_chosen(&person, own));
    assert!(person.finds(&t(words::LINK_GONE)));
    person.quits();
}

// --- 4. from one page to another ---

/// SM-REQ-815: in each way to show the processes, whatever is closed up, and with something looked for there.
#[test]
fn one_goes_to_the_process_wherever_it_is() {
    let place = Place::new("goes");
    // Two of one program, so that there is a group.
    let samples = [(); 2].map(|()| Sample::new("listens=127.0.0.1:0"));
    let (pid, port) = (samples[1].id(), samples[1].port());
    with_services(&place, &[service("SmHere", 4, pid)]);
    let person = open(&place);
    let own = format!("进程编号 {pid}");
    let me = format!("进程编号 {}", std::process::id());
    for view in [words::VIEW_GROUPS, words::VIEW_LIST, words::VIEW_TREE] {
        for page in [words::LINKS, words::SERVICES] {
            person.presses(&t(words::PROCESSES));
            person.presses(&t(view));
            if view == words::VIEW_TREE {
                // Once it is chosen it stays in sight, however many others there are.
                person.searches(&t(words::SEARCH), &std::process::id().to_string());
                person.presses_row(&me);
                person.searches(&t(words::SEARCH), "");
                person.presses_row(&me);
                person.key(LEFT);
                until("closed up", LONG, || {
                    (person.row(&me)?.open == Some(false)).then_some(())
                });
            }
            person.searches(&t(words::SEARCH), "zzz");
            person.presses(&t(page));
            let row = match page == words::LINKS {
                true => {
                    person.searches(&t(words::LINKS_SEARCH), &port.to_string());
                    format!("127.0.0.1:{port}")
                }
                false => {
                    person.searches(&t(words::SERVICES_SEARCH), "SmHere");
                    "Shown SmHere".to_owned()
                }
            };
            waits_for_row(&person, &row, &pid.to_string());
            person.presses_row(&row);
            person.presses(&t(words::GO_TO_PROCESS));
            // The row before it has that number too.
            let search = until("the page", LONG, || {
                let mut all = person.things().into_iter();
                all.find(|x| x.name == words::SEARCH.text())
            });
            assert_eq!(search.value, "");
            until("the process", LONG, || {
                is_chosen(&person, &own).then_some(())
            });
        }
    }
    person.quits();
}

/// SM-REQ-815: what is chosen is looked at again first, and nothing is chosen in the place of what is gone.
#[test]
fn nobody_is_taken_to_another_process() {
    let place = Place::new("goes-not");
    let person = open(&place);
    let not = [
        words::PROCESS_NOT_ITS,
        words::PROCESS_NOT_SAME,
        words::PROCESS_NOT_SURE,
    ];
    let mut done = 0;
    // Whether Windows gives the number again in time is its own affair: each time it is not gone to, given or not.
    for _ in 0..12 {
        let first = Sample::new("listens=127.0.0.1:0");
        let (pid, port) = (first.id(), first.port());
        person.presses(&t(words::LINKS));
        person.searches(&t(words::LINKS_SEARCH), &port.to_string());
        let own = format!("127.0.0.1:{port}");
        waits_for_row(&person, &own, &own_name());
        person.presses_row(&own);
        let before = place.said("links.txt").len();
        place.wish("go-waits");
        person.presses(&t(words::GO_TO_PROCESS));
        until("it is on its way", LONG, || {
            (place.said("links.txt").len() > before).then_some(())
        });
        drop(first);
        let second = again(&[pid], 1, seconds(90)).pop();
        place.unwish("go-waits");
        until("why not", LONG, || {
            let things = person.things();
            let is = |word: &Word| things.iter().any(|x| x.name.contains(&*word.text()));
            not.iter().any(is).then_some(())
        });
        assert!(person.finds(&t(words::LINKS_WHAT)), "it is still that page");
        if let Some(second) = second {
            second.end();
            done += 1;
        }
        if done == 3 {
            break;
        }
    }
    assert_eq!(done, 3);

    // The page of processes rests, and its list is older than this process.
    person.presses(&t(words::PROCESSES));
    // There is one to press on each of these pages.
    person.waits_for(&t(words::SEARCH), LONG);
    person.presses(&t(words::PAUSE));
    let late = Sample::new("listens=127.0.0.1:0");
    person.presses(&t(words::LINKS));
    person.searches(&t(words::LINKS_SEARCH), &late.port().to_string());
    let own = format!("127.0.0.1:{}", late.port());
    waits_for_row(&person, &own, &own_name());
    person.presses_row(&own);
    person.presses(&t(words::GO_TO_PROCESS));
    person.waits_for(&t(words::PROCESS_NOT_LISTED), LONG);
    assert!(person.rows().iter().all(|row| row.chosen != Some(true)));
    assert!(person.finds(&t(words::GO_ON)), "it rests still");
    person.quits();
}

/// SM-REQ-810 to 814, SM-EDGE-811.
#[test]
fn the_services_of_a_process_are_all_there_and_lead_to_themselves() {
    let place = Place::new("hundred");
    let (many, one) = (Sample::new("waits"), Sample::new("waits"));
    // Nothing is of a service only because of how it is called.
    let named = (0..100)
        .map(|n| std::env::temp_dir().join(format!("sm-svchost-{}-{n}", std::process::id())))
        .find(|named| match std::fs::create_dir(named) {
            Ok(()) => true,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => false,
            Err(e) => panic!("{e}"),
        })
        .expect("a folder of the test's own");
    let program = named.join("svchost.exe");
    std::fs::copy(std::env::current_exe().unwrap(), &program).unwrap();
    let none = Sample::of(&program, "waits");
    let mut all: Vec<Value> = (0..100)
        .map(|n| service(&format!("SmMany{n:02}"), 4, many.id()))
        .collect();
    all.push(service("SmAlone", 4, one.id()));
    with_services(&place, &all);
    let person = open(&place);
    let number = |of: &Sample| format!("进程编号 {}", of.id());
    for view in [words::VIEW_GROUPS, words::VIEW_LIST, words::VIEW_TREE] {
        person.presses(&t(words::PROCESSES));
        person.presses(&t(view));
        for (of, said) in [(&many, "100 个服务"), (&one, "Shown SmAlone"), (&none, "")] {
            person.searches(&t(words::SEARCH), &of.id().to_string());
            let row = waits_for_row(&person, &number(of), said);
            assert_eq!(row.contains("服务"), !said.is_empty(), "{row}");
        }
    }
    // They are no part of what is looked for or copied (SM-REQ-814).
    person.searches(&t(words::SEARCH), "SmMany");
    person.waits_for(&t(words::NONE_FOUND), LONG);
    person.searches(&t(words::SEARCH), &many.id().to_string());
    person.presses_row(&number(&many));
    let (_, text) = copies(&place, || {
        person.key(MENU);
        person.presses(&t(words::COPY_ROW));
    });
    assert!(
        text.contains(&many.id().to_string()) && !text.contains("SmMany"),
        "{text}"
    );

    // Something is looked for and left out in the other page.
    person.presses(&t(words::SERVICES));
    person.searches(&t(words::SERVICES_SEARCH), "zzz");
    person.presses(&t(words::SERVICES_ONLY_STOPPED));
    let to_the_last = |of: &str| {
        person.presses(&t(words::PROCESSES));
        person.presses_row(&number(&many));
        person.key(ENTER);
        person.waits_for(&t(words::GO_TO_SERVICE), LONG);
        first_of(&person);
        person.goes_to(&t(words::SERVICES_OF_PROCESS));
        person.key(END);
        until(of, LONG, || {
            let all = person.rows().into_iter();
            let mut at = all.filter(|row| row.chosen == Some(true));
            at.any(|row| row.name.contains(of)).then_some(())
        });
    };
    to_the_last("服务名称 SmMany99，执行中");
    person.key(ENTER);
    until("the service", LONG, || {
        is_chosen(&person, "Shown SmMany99").then_some(())
    });
    assert!(!person.finds(&t(words::SERVICES_NONE_FOUND)));

    // It goes in the very moment, and is not there.
    to_the_last("SmMany99");
    with_services(&place, &all[..99]);
    person.key(ENTER);
    // By then the list has it no more, or it goes from there the next moment.
    until("why not", LONG, || {
        let gone = words::SERVICE_LOST.text().replace("{}", "");
        [t(words::SERVICE_NOT_THERE), gone]
            .iter()
            .any(|why| person.finds(why))
            .then_some(())
    });
    assert!(person.rows().iter().all(|row| row.chosen != Some(true)));
    assert!(!person.finds(&t(words::GO_ON)), "it goes on");

    // The page rests, and does not know of it yet.
    person.presses(&t(words::PAUSE));
    all.push(service("SmManyZ", 4, many.id()));
    with_services(&place, &all);
    person.presses(&t(words::PROCESSES));
    waits_for_row(&person, &number(&many), "101 个服务");
    to_the_last("SmManyZ");
    person.key(ENTER);
    person.waits_for(&t(words::SERVICE_NOT_LISTED), LONG);
    assert!(person.rows().iter().all(|row| row.chosen != Some(true)));
    assert!(person.finds(&t(words::GO_ON)), "it rests still");

    // Not known is not none (SM-REQ-812).
    person.presses(&t(words::PROCESSES));
    place.wish("services-fails");
    person.waits_for(&words::SERVICES_OF_LACK.text().replace("{}", ""), LONG);
    person.quits();
    drop(none);
    until("end of the folder", LONG, || {
        std::fs::remove_dir_all(&named).ok()
    });
}

/// The first of the services of a process that is looked at closer.
fn first_of(person: &Person) -> String {
    let start = words::IS.with(&[&words::SERVICE_NTH.with(&["1"]), ""]);
    until("the services", LONG, || {
        let all = person.things().into_iter();
        let mut all = all.filter_map(|x| Some(x.name.strip_prefix(&*start)?.to_owned()));
        all.next()
    })
}

// --- 5. what cannot be read ---

/// SM-EDGE-801 to 803: within five seconds it is said of which, and the others go on.
#[test]
fn what_does_not_answer_is_told_of_and_the_others_go_on() {
    let place = Place::new("lacks");
    let me = std::process::id();
    let mut all = Vec::new();
    for (local, udp) in [
        ("127.0.0.1", false),
        ("::1", false),
        ("127.0.0.2", true),
        ("::1", true),
    ] {
        let mut of = json!({"local": [local, 0, 61000], "udp": udp, "owner": me, "created": now()});
        if !udp {
            of["remote"] = json!([local, 0, 443]);
            of["state"] = json!(5);
        }
        all.push(of);
    }
    all[0] = only(all[0].take());
    with_links(&place, &all);
    with_services(&place, &[service("SmStill", 4, me)]);
    let person = open(&place);
    let kinds = [
        ("links-tcp4", "TCP IPv4"),
        ("links-tcp6", "TCP IPv6"),
        ("links-udp4", "UDP IPv4"),
        ("links-udp6", "UDP IPv6"),
    ];
    person.presses(&t(words::LINKS));
    person.waits_for(&words::LINKS_COUNT.with(&["4"]), LONG);
    for how in ["fails", "hangs"] {
        for (source, name) in kinds {
            let wish = format!("{source}-{how}");
            place.wish(&wish);
            // The last reading of it is good for a while, and then it is waited for five seconds.
            person.waits_for(&words::IS.with(&[name, "无法取得"]), seconds(12));
            person.waits_for(&words::LINKS_COUNT.with(&["3"]), seconds(3));
            place.unwish(&wish);
            person.waits_for(&words::LINKS_COUNT.with(&["4"]), LONG);
            assert!(!person.finds(&words::IS.with(&[name, "无法取得"])));
        }
    }
    person.presses(&t(words::SERVICES));
    person.searches(&t(words::SERVICES_SEARCH), "SmStill");
    for how in ["fails", "hangs"] {
        person.waits_for("Shown SmStill", LONG);
        let wish = format!("services-{how}");
        place.wish(&wish);
        person.waits_for(
            &words::SERVICES_LACK.text().replace("{}", "无法取得"),
            seconds(12),
        );
        person.waits_for(&t(words::SERVICES_NONE_READ), seconds(3));
        assert!(!person.finds(&t(words::SERVICES_NONE)));
        place.unwish(&wish);
        let wish = format!("service-configs-{how}");
        place.wish(&wish);
        person.waits_for("Shown SmStill", LONG);
        place.unwish(&wish);
    }
    person.quits();
}

// --- 6. texts of others, and what is copied ---

const SECRET: &str = "7f3a9c52inthecommand";
const ACCOUNT: &str = "7f3a9c52account";

/// SM-REQ-820, 836 to 839, SM-SAFE-02, 11, 12.
#[test]
fn texts_of_others_are_that_and_nothing_of_the_person_is_copied() {
    let place = Place::new("service-texts");
    let host = Sample::new("waits");
    let computer = std::env::var("COMPUTERNAME").unwrap();
    let account = std::env::var("USERNAME").unwrap();
    let long = |n: usize| "长".repeat(n);
    let own = format!("{computer} {account} 192.0.2.7 x");
    let names: Vec<(String, String)> = [
        ("a\u{202e}gpj", "含 1 个记号：a[U+202E]gpj"),
        ("שלום", "שלום"),
        ("one  two", "含 2 个记号：one[U+0020][U+0020]two"),
        ("in\u{200b}side", "含 1 个记号：in[U+200B]side"),
        ("无法取得", "原文：无法取得"),
        ("没有执行", "原文：没有执行"),
        ("[U+202E]", "原文：[U+202E]"),
        (
            "%s {0} &amp; [a](b) <b>c</b>",
            "%s {0} &amp; [a](b) <b>c</b>",
        ),
        (
            "tab\tand\r\n&& calc",
            "含 3 个记号：tab[U+0009]and[U+000D][U+000A]&& calc",
        ),
    ]
    .into_iter()
    .map(|(is, said)| (is.to_owned(), said.to_owned()))
    .chain([(own.clone(), own.clone())])
    .collect();
    let all: Vec<Value> = names
        .iter()
        .enumerate()
        .map(|(n, (name, _))| {
            json!({"name": format!("SmText{n}"), "display": name, "state": 4, "pid": host.id(),
                "description": name, "account": format!(r".\{ACCOUNT}"),
                "command": format!("C:\\{computer}\\{account}\\192.0.2.7\\b.exe {SECRET}")})
        })
        .chain([1024, 1025].map(|n| {
            json!({"name": format!("SmLong{n}"), "display": format!("Long{n}"), "state": 1,
                "description": long(n)})
        }))
        .collect();
    with_services(&place, &all);
    let link = json!({"local": ["10.1.2.3", 0, 61001], "remote": ["192.0.2.7", 0, 443],
        "state": 5, "owner": host.id(), "created": now()});
    with_links(&place, &[link]);
    let person = open(&place);
    let is_clean = |text: &str| {
        let low = text.to_lowercase();
        for never in [SECRET, ACCOUNT, "192.0.2.7", "10.1.2.3", "\u{202e}"] {
            assert!(!low.contains(&never.to_lowercase()), "{never} in {text}");
        }
        for name in [&computer, &account] {
            assert!(!has_word(text, name), "{name} in {text}");
        }
    };
    person.presses(&t(words::SERVICES));
    for (n, (_, said)) in names.iter().enumerate() {
        person.searches(&t(words::SERVICES_SEARCH), &format!("SmText{n}"));
        let name = format!("服务名称 SmText{n}");
        let row = waits_for_row(&person, &name, "手动");
        let start = format!(
            "{said}，{name}，状态 执行中，启动类型 手动，进程编号 {}，",
            host.id()
        );
        assert!(row.starts_with(&start), "{start}: {row}");
        person.presses_row(&name);
        let menu = |word: &str| {
            person.key(MENU);
            person.presses(word);
        };
        let (is_private, text) = copies(&place, || menu(&t(words::COPY_ROW)));
        assert!(!is_private);
        is_clean(&text);
        let lines: Vec<Vec<&str>> = text
            .split("\r\n")
            .map(|l| l.split('\t').collect())
            .collect();
        assert_eq!(
            (lines.len(), lines[0].len(), lines[1].len()),
            (2, 6, 6),
            "{text}"
        );
        if n > 0 && n + 1 < names.len() {
            continue;
        }
        // One field at a time, with the keyboard alone.
        person.key(ENTER);
        person.waits_for(
            &words::IS.with(&[&words::SERVICE_DISPLAY.text(), said]),
            LONG,
        );
        let count = services::table::ALL.len();
        for (at, field) in services::table::ALL.into_iter().enumerate() {
            let start = words::IS.with(&[&field.name().text(), ""]);
            until("the field", LONG, || {
                let mut all = person.rows().into_iter();
                all.find(|x| x.chosen == Some(true) && x.name.starts_with(&*start))
            });
            let press = || person.presses(&t(words::COPY_FIELD));
            if field.is_private() {
                let before = copied(&place).len();
                press();
                let word = words::NOT_COPIED_SERVICE.with(&[&field.name().text()]);
                person.waits_for(&word, LONG);
                assert_eq!(copied(&place).len(), before);
            } else {
                is_clean(&copies(&place, press).1);
            }
            if at + 1 < count {
                person.goes_to(&t(words::DETAILS));
                person.key(DOWN);
            }
        }
        person.presses_last(&t(words::CLOSE));
    }
    for (n, cut) in [(1024, false), (1025, true)] {
        person.searches(&t(words::SERVICES_SEARCH), &format!("SmLong{n}"));
        person.presses_row(&format!("服务名称 SmLong{n}"));
        person.key(ENTER);
        let about = until("the description", LONG, || {
            field(&person, words::SERVICE_ABOUT).filter(|about| about.contains('长'))
        });
        assert_eq!(about.matches('长').count(), 1024);
        assert_eq!(about.contains(&t(words::CUT)), cut, "{n}");
        person.presses_last(&t(words::CLOSE));
    }

    // Beside the process, and where that is looked at closer.
    person.presses(&t(words::PROCESSES));
    person.searches(&t(words::SEARCH), &host.id().to_string());
    let number = format!("进程编号 {}", host.id());
    waits_for_row(&person, &number, "10 个服务");
    person.presses_row(&number);
    person.key(ENTER);
    first_of(&person);
    person.goes_to(&t(words::SERVICES_OF_PROCESS));
    person.key(HOME);
    let mut seen = BTreeSet::new();
    for _ in 0..10 {
        let at = until("one of them", LONG, || {
            let all = person.rows().into_iter();
            let mut at = all.filter(|x| x.chosen == Some(true) && x.name.starts_with("服务 "));
            at.next().map(|at| at.name)
        });
        seen.insert(at.split('：').skip(1).collect::<Vec<_>>().join("："));
        person.key(DOWN);
    }
    for (n, (_, said)) in names.iter().enumerate() {
        let whole = format!("{said}，服务名称 SmText{n}，执行中");
        assert!(seen.contains(&whole), "{whole}: {seen:#?}");
    }

    // An address leaves only by what is for that alone.
    person.presses(&t(words::LINKS));
    person.searches(&t(words::LINKS_SEARCH), "61001");
    waits_for_row(&person, "10.1.2.3:61001", "10 个服务");
    person.presses_row("10.1.2.3:61001");
    let menu = |word: &str| {
        person.key(MENU);
        person.presses(word);
    };
    let (_, text) = copies(&place, || menu(&t(words::COPY_ROW)));
    is_clean(&text);
    assert!(
        text.contains("<IP 地址>:61001") && text.contains("<IP 地址>:443"),
        "{text}"
    );
    let before = copied(&place).len();
    menu(&words::COPY_CELL.with(&[&words::LINK_LOCAL.text()]));
    person.waits_for(&t(words::NOT_COPIED_LOCAL), LONG);
    menu(&words::COPY_CELL.with(&[&words::LINK_REMOTE.text()]));
    person.waits_for(&t(words::NOT_COPIED_REMOTE), LONG);
    assert_eq!(copied(&place).len(), before);
    person.key(ENTER);
    let remote = copies(&place, || person.presses(&t(words::COPY_REMOTE)));
    assert_eq!(remote, (true, "192.0.2.7".to_owned()));

    // Nor is any of it written down.
    person.presses(&t(words::ABOUT));
    person.presses(&t(words::PRIVACY));
    for name in place.names() {
        let Some(bytes) = place.read(&name) else {
            continue;
        };
        let text = String::from_utf8_lossy(&bytes);
        for never in [SECRET, ACCOUNT, "192.0.2.7", "10.1.2.3", "SmText", "61001"] {
            assert!(!text.contains(never), "{never} in {name}");
        }
    }
    person.quits();
}

// --- 7. many of them ---

/// SM-EDGE-810: 10,000 connections and 1,000 services.
#[test]
fn ten_thousand_do_not_hold_the_person_up() {
    let place = Place::new("ten-thousand");
    let host = Sample::new("waits");
    let mut link = json!({"count": 9999, "local": ["10.1.2.3", 0, 20000], "remote": ["192.0.2.1", 0, 443],
        "state": 5, "owner": host.id(), "created": now()});
    link = only(link);
    let last = json!({"local": ["10.1.2.3", 0, 443], "remote": ["::", 0, 0], "state": 2, "owner": host.id(),
        "created": now()});
    let many_links = [link, last];
    with_links(&place, &many_links);
    let mut many = service("SmLots", 4, host.id());
    many["count"] = json!(1000);
    with_services(&place, &[many]);
    let person = open(&place);
    let mut worst = Duration::ZERO;
    let mut does = |what: &str, act: &dyn Fn(), is_seen: &dyn Fn() -> bool| {
        println!("{what}");
        let began = Instant::now();
        // From before it is asked for until it is seen, also while a word is typed.
        person.reacts_during(500, || {
            act();
            until(what, LONG, || is_seen().then_some(()));
        });
        let done = began.elapsed();
        println!("{what}: done and read back in {done:?}");
        worst = worst.max(done);
        pause(100);
    };
    let chosen = |person: &Person| {
        let all = person.rows().into_iter();
        let mut all = all.filter(|row| row.chosen == Some(true));
        // Its place, and of how many.
        all.next().map(|row| row.place)
    };
    for (page, count, search, first) in [
        (
            words::LINKS,
            words::LINKS_COUNT.with(&["10000"]),
            words::LINKS_SEARCH,
            "20005",
        ),
        (
            words::SERVICES,
            "共 ".into(),
            words::SERVICES_SEARCH,
            "SmLots777",
        ),
    ] {
        person.presses(&t(page));
        person.waits_for(&count, LONG);
        for round in 0..2 {
            println!("{} {round}", t(page));
            let all = person.rows();
            let one = all.iter().find(|row| row.chosen == Some(false)).unwrap();
            let (one, _) = one.name.rsplit_once('，').unwrap();
            person.presses_row(one);
            does(
                "to the last",
                &|| person.post(WM_KEYDOWN, END.into(), 1),
                &|| chosen(&person).is_some_and(|(at, all)| at == all),
            );
            does(
                "to the first",
                &|| person.post(WM_KEYDOWN, HOME.into(), 1),
                &|| chosen(&person).is_some_and(|(at, _)| at == 1),
            );
            let title = match page == words::LINKS {
                true => words::LINK_REMOTE,
                false => words::SERVICE_NAME,
            };
            let name = t(title);
            let title = || {
                let is = |x: &Thing| x.name == name || x.name.starts_with(&format!("{name}，目前"));
                let all = person.things().into_iter().map(|x| (is(&x), x.name));
                all.into_iter().find_map(|(is, name)| is.then_some(name))
            };
            // It is sorted by it already the second time: then it goes the other way.
            let was = title().unwrap();
            does("sorted", &|| person.presses(&was), &|| {
                title().is_some_and(|now| now != was && now != name)
            });
        }
        does("found", &|| person.searches(&t(search), first), &|| {
            person.rows().iter().any(|row| row.name.contains(first))
        });
        person.goes_to(&t(search));
        person.key(ESCAPE);
        // It stays chosen, and where it is, through twenty updates.
        until("a row", LONG, || (!person.rows().is_empty()).then_some(()));
        pause(200);
        let row = person
            .rows()
            .into_iter()
            .find(|row| row.chosen == Some(false))
            .unwrap();
        let own = match page == words::LINKS {
            true => {
                let own = row.name.split("本机地址和端口 ").nth(1).unwrap();
                own.split('，').next().unwrap().to_owned()
            }
            false => {
                let own = row.name.split("服务名称 ").nth(1).unwrap();
                format!("服务名称 {}", own.split('，').next().unwrap())
            }
        };
        person.presses_row(&own);
        let place_of = |person: &Person| person.row(&own).unwrap().place;
        let was = place_of(&person);
        for _ in 0..20 {
            pause(1000);
            assert!(is_chosen(&person, &own));
            assert_eq!(place_of(&person), was);
        }
    }
    // What is new is there after the time between two readings, and at most a second.
    person.presses(&t(words::LINKS));
    person.searches(&t(words::LINKS_SEARCH), "7");
    person.key(ESCAPE);
    let mut longest = Duration::ZERO;
    for n in 0..10 {
        let count = 10_000 + n % 2;
        let mut more = many_links.clone();
        more[0]["count"] = json!(9_999 + n % 2);
        let began = Instant::now();
        with_links(&place, &more);
        person.waits_for(&words::LINKS_COUNT.with(&[&count.to_string()]), LONG);
        longest = longest.max(began.elapsed());
    }
    println!("what is new is there and read back after {longest:?}");
    assert!(longest < seconds(2) + Duration::from_millis(500));
    println!("the longest until it was done and read back: {worst:?}");
    person.quits();
}

// --- 8. nobody looks ---

/// SM-REQ-831, 832: nothing is read elsewhere, nothing of before comes back, and only the order is kept.
#[test]
fn nothing_is_read_elsewhere_and_only_the_order_is_kept() {
    // Longer than anything read before may be shown (SM-REQ-325).
    unseen(seconds(12));
}

#[test]
#[ignore = "takes ten minutes"]
fn nothing_is_read_in_ten_minutes_elsewhere() {
    // There are four times of rest.
    unseen(seconds(150));
}

fn unseen(long: Duration) {
    let place = Place::new("links-unseen");
    place.wish("reads");
    let me = std::process::id();
    let link = json!({"local": ["10.99.98.97", 0, 61001], "remote": ["192.0.2.77", 0, 443], "state": 5,
        "owner": me, "created": now()});
    with_links(&place, &[only(link)]);
    let person = open(&place);
    let read = |names: &[&str]| {
        let all = place.said("reads.txt").into_iter();
        let is = |line: &String| {
            let mut words = line.split(' ').skip(1);
            words
                .next()
                .is_some_and(|w| names.iter().any(|n| w.starts_with(n)))
                && words.next() == Some("begins")
        };
        all.filter(is).count()
    };
    const OF_LINKS: &[&str] = &["links"];
    const ALL: &[&str] = &["links", "services", "service-configs"];
    // SAFETY: calls by value.
    let show = |how| unsafe { ShowWindow(person.window, how).ok().unwrap_or(()) };
    person.presses(&t(words::LINKS));
    person.presses(&t(words::LINK_REMOTE));
    person.presses(&t(words::LINKS_ONLY_TCP));
    person.searches(&t(words::LINKS_SEARCH), "61001");
    person.waits_for("10.99.98.97", LONG);
    let rests = |of: &[&str], what: &str| {
        until("the end of what was asked", LONG, || {
            let before = read(of);
            pause(1500);
            (read(of) == before).then_some(())
        });
        let before = read(of);
        pause(long.as_millis() as u64);
        assert_eq!(read(of), before, "{what}");
    };
    person.presses(&t(words::PROCESSES));
    // The names of the services are beside the processes there.
    rests(OF_LINKS, "at the processes");
    person.presses(&t(words::ABOUT));
    rests(ALL, "at another page");
    person.presses(&t(words::LINKS));
    person.waits_for("10.99.98.97", LONG);
    person.presses(&t(words::PAUSE));
    rests(ALL, "paused");
    person.presses(&t(words::GO_ON));
    // Until then it is said of what is shown that it is of the past.
    // It was also read out, and what was read out last stays among all there is.
    until("the end of the rest", LONG, || {
        let paused = words::PAUSED.text().replace("{}", "");
        let all = person.things().into_iter();
        (all.filter(|x| x.name.contains(&paused)).count() < 2).then_some(())
    });
    show(SW_MINIMIZE);
    rests(ALL, "minimized");
    // What was there is old by now, and is not shown again.
    for kind in ["tcp4", "tcp6", "udp4", "udp6"] {
        place.wish(&format!("links-{kind}-hangs"));
    }
    show(SW_SHOWNOACTIVATE);
    until("the rows are gone", seconds(1), || {
        (!person.finds("10.99.98.97")).then_some(())
    });
    for kind in ["tcp4", "tcp6", "udp4", "udp6"] {
        place.unwish(&format!("links-{kind}-hangs"));
    }
    person.waits_for("10.99.98.97", LONG);
    person.quits();

    let person = open(&place);
    person.presses(&t(words::LINKS));
    person.waits_for("10.99.98.97", LONG);
    let things = person.things();
    let search = things.iter().find(|x| x.name == words::LINKS_SEARCH.text());
    assert_eq!(search.unwrap().value, "");
    let is_sorted = |x: &Thing| {
        x.name
            .starts_with(&format!("{}，目前", words::LINK_REMOTE.text()))
    };
    assert!(things.iter().any(is_sorted));
    assert!(!person.finds("符合"), "nothing is left out");
    person.quits();
    for name in place.names() {
        let Some(bytes) = place.read(&name) else {
            continue;
        };
        let text = String::from_utf8_lossy(&bytes);
        for never in ["10.99.98.97", "192.0.2.77", "61001"] {
            assert!(!text.contains(never), "{never} in {name}");
        }
    }
}

/// SM-REQ-841: values change, and nobody is told of that who did not ask.
#[test]
fn nothing_is_read_out_while_the_person_does_nothing() {
    let place = Place::new("services-quiet");
    let person = open(&place);
    for page in [words::SERVICES, words::LINKS] {
        person.presses(&t(page));
        until("the list", LONG, || (person.rows().len() > 3).then_some(()));
        pause(1500);
        person.hears();
        pause(15_000);
        assert_eq!(person.hears(), "", "{}", t(page));
    }
    person.quits();
}
