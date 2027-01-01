//! The service and the acts of an administrator as they really are, through the window of somebody who is none: only in a
//! virtual machine that is set back or thrown away. What needs an administrator beforehand, and Windows agreeing without a
//! question, is for the script that starts this:
//!
//!   set SM_RESTORABLE=1
//!   acts.exe --ignored --exact --test-threads=1 --nocapture <one of them>
//!
//! SM_PROCESS is a process of Windows' own account that the script has started.
#![cfg(windows)]

mod asks;
mod person;

use std::process::Command;
use std::time::Duration;

use asks::{asks, chooses, confirm, ended, exe, number, open, t};
use person::{only_where_it_can_be_set_back, pause, until, Person, Place, LONG};
use system_monitor::heat::SERVICE;
use system_monitor::startup::switch::Saved;
use system_monitor::startup::sys::Roots;
use system_monitor::startup::{Key, Origin};
use system_monitor::{system, words};

/// Windows may take its time to put the driver into place.
const LONGEST: Duration = Duration::from_secs(240);
const SPOOLER: &str = "Print Spooler";
const OF_ALL: &str = "SmComputer";

fn real(name: &str) -> Place {
    only_where_it_can_be_set_back();
    println!("an administrator already: {}", system::is_elevated());
    let place = Place::new(name);
    place.wish("heat-real");
    place.wish("acts-real");
    place
}

fn service(name: &str) -> String {
    let said = Command::new("sc.exe").args(["query", name]).output();
    String::from_utf8_lossy(&said.expect("sc.exe").stdout).into_owned()
}

fn is(name: &str, state: &str) {
    until(state, LONG, || service(name).contains(state).then_some(()));
}

/// All the words in the window, for whoever reads what came of it.
fn shows(person: &Person, what: &str) {
    let all: Vec<_> = person.things().into_iter().map(|t| t.name).collect();
    println!("--- {what}\n{all:#?}");
}

/// The first time, or with one of the version before in its place.
#[test]
#[ignore = "only in a virtual machine"]
fn whoever_agrees_has_an_administrator_read() {
    let place = real("acts-offer");
    place.wish("heat-offer");
    let person = place.open(exe());
    person.waits_for(&t(words::READER_ASK), LONG);
    shows(&person, "the question");
    person.answers(words::READER_ASK, words::READER_GO);
    until("an end", LONGEST, || {
        [
            words::READER_INSTALLED,
            words::HEAT_INSTALLED,
            words::HEAT_RESTART,
        ]
        .into_iter()
        .any(|word| person.finds(&t(word)))
        .then_some(())
    });
    is(SERVICE, "RUNNING");
    person.waits_for(&t(words::READER_BADGE), LONG);
    person.closes();
    is(SERVICE, "STOPPED");

    // The next time nobody asks.
    let person = place.open(exe());
    is(SERVICE, "RUNNING");
    pause(4000);
    assert!(!person.finds(&t(words::READER_ASK)));
    person.presses(&t(words::LINKS));
    pause(6000);
    shows(&person, "the connections");
    person.closes();
}

/// What this test sends to itself is measured by the service and comes to its row.
#[test]
#[ignore = "only in a virtual machine"]
fn a_connection_has_the_speed_it_has() {
    use std::io::{Read, Write};
    let place = real("acts-speed");
    let here = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = here.local_addr().unwrap().port();
    let mut to = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    let mut from = here.accept().unwrap().0;
    let of_sender = to.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let mut some = vec![0; 1 << 16];
        while from.read(&mut some).is_ok_and(|n| n > 0) {}
    });
    std::thread::spawn(move || {
        // Some megabytes each second.
        while to.write_all(&[7; 50_000]).is_ok() {
            pause(10);
        }
    });
    let person = place.open(exe());
    person.is_the_active_one();
    person.presses(&t(words::LINKS));
    person.searches(&t(words::LINKS_SEARCH), &port.to_string());
    // Both as they are drawn at one time: what the one sends the other receives, and nothing goes the other way.
    let way = |rows: &[String], to: u16, of: words::Word| {
        let far = format!("{} 127.0.0.1:{to}，", t(words::LINK_REMOTE));
        let row = rows.iter().find(|row| row.contains(&far))?;
        let of = format!("，{} ", t(of));
        let (number, unit) = row
            .split_once(&of)?
            .1
            .split_once("B/s")?
            .0
            .split_once(' ')?;
        let times = match unit {
            "" => 1.,
            "K" => 1024.,
            "M" => 1024. * 1024.,
            _ => return None,
        };
        Some(number.parse::<f64>().ok()? * times)
    };
    let (sent, received) = until("both speeds", LONG, || {
        let rows: Vec<_> = person.rows().into_iter().map(|row| row.name).collect();
        let sent = way(&rows, port, words::LINK_SENT)?;
        let received = way(&rows, of_sender, words::LINK_RECEIVED)?;
        let back =
            way(&rows, port, words::LINK_RECEIVED)? + way(&rows, of_sender, words::LINK_SENT)?;
        (sent.min(received) > 500_000.).then(|| assert!(back < 1024., "{rows:#?}"))?;
        Some((sent, received))
    });
    println!("sent {sent}, received {received}");
    assert!((sent / received - 1.).abs() < 0.2);
    shows(&person, "the connections");
    person.closes();
}

#[test]
#[ignore = "only in a virtual machine"]
fn a_service_is_stopped_and_started() {
    let place = real("acts-service");
    is("Spooler", "RUNNING");
    let person = place.open(exe());
    person.is_the_active_one();
    person.presses(&t(words::SERVICES));
    person.waits_for(&t(words::SERVICES_ASKS), LONG);
    person.searches(&t(words::SERVICES_SEARCH), "Spooler");
    until("its row", LONG, || person.row(SPOOLER));
    let shown = format!("\u{2068}{SPOOLER}\u{2069}");
    for (button, done, state) in [
        (words::SERVICE_STOP, words::SERVICE_IS_STOPPED, "STOPPED"),
        (
            words::SERVICE_START_IT,
            words::SERVICE_IS_STARTED,
            "RUNNING",
        ),
    ] {
        person.presses_row(SPOOLER);
        person.presses_last(&t(button));
        person.waits_to_hear(&done.with(&[&shown]), LONG);
        assert!(service("Spooler").contains(state), "{}", service("Spooler"));
    }
    person.closes();
}

#[test]
#[ignore = "only in a virtual machine"]
fn one_of_all_accounts_is_switched_off_and_on() {
    let place = real("acts-startup");
    place.takes_windows_own();
    let key = Key::new(
        Origin::MachineRun,
        &OF_ALL.encode_utf16().collect::<Vec<_>>(),
    );
    let roots = Roots::of_windows();
    let is_off = || match roots.saved(&key).unwrap() {
        Saved::None => false,
        Saved::Value(_, bytes) => bytes[0] & 1 == 1,
    };
    let runs = roots.value(&key).unwrap();
    assert!(runs.is_some() && !is_off());
    let person = place.open(exe());
    person.is_the_active_one();
    person.presses(&t(words::STARTUP));
    person.waits_for(&t(words::STARTUP_REMARK_ALL), LONG);
    person.searches(&t(words::STARTUP_SEARCH), OF_ALL);
    until("its row", LONG, || person.row(OF_ALL));
    person.presses_row(OF_ALL);
    for (button, done, off) in [
        (words::SWITCH_OFF, "已停用", true),
        (words::SWITCH_ON, "已启用", false),
    ] {
        person.waits_for(&t(button), LONG);
        pause(1000);
        person.presses(&t(button));
        person.waits_to_hear(done, LONG);
        assert_eq!(is_off(), off, "{:?}", roots.saved(&key));
        assert!(roots.value(&key).unwrap() == runs, "what it runs stays");
    }
    person.closes();
}

#[test]
#[ignore = "only in a virtual machine"]
fn a_process_of_windows_own_account_is_ended() {
    let place = real("acts-process");
    let pid: u32 = std::env::var("SM_PROCESS").unwrap().parse().unwrap();
    let person = open(&place, "list");
    chooses(&person, pid);
    println!(
        "its row: {:?}",
        person.row(&number(pid)).map(|row| row.name)
    );
    asks(&person, pid, words::END_PROCESS);
    shows(&person, "the question");
    person.waits_for(&t(words::END_TAG_BEYOND), LONG);
    pause(1000);
    person.presses(&confirm(1));
    person.waits_to_hear(&ended("PING.EXE", pid), LONG);
    person.closes();
}

#[test]
#[ignore = "only in a virtual machine"]
fn it_is_taken_away_again() {
    let place = real("acts-remove");
    let person = place.open(exe());
    person.presses(&t(words::SETTINGS));
    is(SERVICE, "RUNNING");
    person.waits_for(&t(words::READER_REMOVE), LONG);
    person.presses(&t(words::READER_REMOVE));
    until("an end", LONGEST, || {
        [words::READER_REMOVED, words::HEAT_RESTART]
            .into_iter()
            .any(|word| person.finds(&t(word)))
            .then_some(())
    });
    // ERROR_SERVICE_DOES_NOT_EXIST, and not that it could not be asked.
    let asked = Command::new("sc.exe").args(["query", SERVICE]).status();
    assert_eq!(asked.expect("sc.exe").code(), Some(1060));
    person.closes();
}
