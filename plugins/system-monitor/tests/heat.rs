//! The temperature of the processor (SPEC-ADAPTATIONS.md C19), as a person has it put into place and taken away:
//!
//!   cargo test -p system-monitor --features trial --test heat
//!
//! What another program would do to this computer is made up, but for the last, which is only for a virtual machine that can
//! be set back, run as an administrator there:
//!
//!   cargo test -p system-monitor --features trial --test heat -- --ignored
#![cfg(windows)]

mod person;

use std::path::Path;
use std::time::Duration;

use ft_plugin_run::host::Action;
use person::{pause, until, Person, Place, LONG};
use serde_json::Value;
use system_monitor::heat::{ask::Outcome, SERVICE};
use system_monitor::words;

fn exe() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_system-monitor-plugin"))
}

fn t(word: words::Word) -> String {
    word.text().to_string()
}

/// By all of its name: the words beside it have the same in them.
fn has_button(person: &Person, word: words::Word) -> bool {
    person.things().iter().any(|thing| thing.name == t(word))
}

fn was_asked(place: &Place) -> bool {
    let of = || -> Option<bool> {
        let all: Value = serde_json::from_slice(&place.read("settings.json")?).ok()?;
        all["items"]["heat_asked"].as_bool()
    };
    of().unwrap_or(false)
}

/// What the other program was asked for, and how it ended.
fn answers(place: &Place, outcome: Outcome) {
    place.wish_with("heat-answer", &outcome.code().to_string());
}

/// An answer counts only half a second after the question could be seen, which is late where much else begins as well: then it
/// is given again, as a person would.
fn answers_with(person: &Person, word: words::Word) {
    person.waits_for(&t(words::HEAT_ASK), LONG);
    until("the question is gone", LONG, || {
        pause(1000);
        if !person.finds(&t(words::HEAT_ASK)) {
            return Some(());
        }
        person.presses(&t(word));
        None
    });
}

fn to_settings(person: &Person) {
    person.presses(&t(words::SETTINGS));
    person.waits_for(&t(words::HEAT), LONG);
}

#[test]
fn it_is_offered_once_and_no_is_an_answer() {
    let place = Place::new("heat-offer");
    place.wish("heat-offer");
    let person = place.open(exe());
    answers_with(&person, words::HEAT_LATER);
    until("it is kept", LONG, || was_asked(&place).then_some(()));
    person.closes();
    assert!(place.said("heat-asked.txt").is_empty());

    let person = place.open(exe());
    pause(3000);
    assert!(!person.finds(&t(words::HEAT_ASK)));
    person.closes();
}

#[test]
fn it_is_not_offered_where_it_is_or_cannot_be() {
    for (name, wish) in [("there", "heat-tenths"), ("cannot", "heat-impossible")] {
        let place = Place::new(&format!("heat-{name}"));
        place.wish("heat-offer");
        place.wish_with(wish, "515");
        let person = place.open(exe());
        pause(3000);
        assert!(!person.finds(&t(words::HEAT_ASK)), "{name}");
        to_settings(&person);
        let word = match name {
            "there" => words::HEAT_IS.with(&["52 °C"]),
            _ => words::HEAT_IMPOSSIBLE.text(),
        };
        person.waits_for(&word, LONG);
        assert!(!has_button(&person, words::HEAT_INSTALL), "{name}");
        person.closes();
    }
}

/// Whoever agrees here and then not to Windows has lost nothing, and is told what is so.
#[test]
fn what_became_of_it_is_told() {
    let place = Place::new("heat-answers");
    place.wish("heat-offer");
    let person = place.open(exe());
    answers_with(&person, words::HEAT_INSTALL);
    person.waits_for(&t(words::HEAT_REFUSED), LONG);
    until("it is kept", LONG, || was_asked(&place).then_some(()));

    to_settings(&person);
    person.waits_for(&t(words::HEAT_MISSING), LONG);
    answers(&place, Outcome::Driver);
    person.presses(&t(words::HEAT_INSTALL));
    person.waits_for(&t(words::HEAT_DRIVER), LONG);

    answers(&place, Outcome::Done);
    person.presses(&t(words::HEAT_INSTALL));
    person.waits_for(&t(words::HEAT_INSTALLED), LONG);
    place.wish_with("heat-tenths", "634");
    person.presses(&t(words::PERFORMANCE));
    person.waits_for("63 °C", LONG);

    to_settings(&person);
    answers(&place, Outcome::KeptDriver);
    person.presses(&t(words::HEAT_REMOVE));
    person.waits_for(&t(words::HEAT_KEPT_DRIVER), LONG);
    person.closes();
    let asked = place.said("heat-asked.txt");
    assert_eq!(asked, ["install", "install", "install", "remove"]);
}

/// It goes with the plug-in, before the data does.
#[test]
fn it_goes_with_the_plug_in() {
    let place = Place::new("heat-removal");
    place.wish_with("heat-tenths", "400");
    let mut run = place.launch(exe());
    run.tell(|h| h.removing());
    let mut person = Person::at(run);
    person.stays_back();
    person.waits_for(&t(words::REMOVE_HEAT), LONG);
    pause(1000);
    person.presses(&t(words::REMOVE));
    person.waits_for(&t(words::HEAT_REFUSED), LONG);
    answers(&place, Outcome::Done);
    pause(1000);
    person.presses(&t(words::REMOVE_HEAT_AGAIN));
    let is_it = |a: &Action| matches!(a, Action::Removal { .. });
    let answer = person.run().wait(Duration::from_secs(10), is_it);
    assert!(matches!(answer, Action::Removal { go: true }));
    assert_eq!(place.said("heat-asked.txt"), ["remove", "remove"]);
}

fn service() -> String {
    let said = std::process::Command::new("sc.exe")
        .args(["query", SERVICE])
        .output();
    String::from_utf8_lossy(&said.expect("sc.exe").stdout).into_owned()
}

/// It was done, as `word` says, or it is once Windows has been started anew. Whether it is the second.
fn is_done(person: &Person, word: words::Word) -> bool {
    until("an end", Duration::from_secs(240), || {
        let restarts = person.finds(&t(words::HEAT_RESTART));
        (restarts || person.finds(&t(word))).then_some(restarts)
    })
}

/// All of it, and really. What a virtual machine's processor says of its temperature makes no sense or is not there at all:
/// that is told, and is no failure of this.
#[test]
#[ignore = "only in a virtual machine"]
fn it_is_put_into_place_and_taken_away() {
    person::only_where_it_can_be_set_back();
    let program = std::env::var_os("ProgramFiles").expect("a folder of programs");
    let folder = Path::new(&program).join("FinalTools").join("SystemMonitor");
    let place = Place::new("heat-real");
    place.wish("heat-real");
    assert!(
        !service().contains(SERVICE) && !folder.exists(),
        "it is there already"
    );
    let person = place.open(exe());
    to_settings(&person);
    person.waits_for(&t(words::HEAT_MISSING), LONG);
    person.presses(&t(words::HEAT_INSTALL));
    if is_done(&person, words::HEAT_INSTALLED) {
        println!("the driver asks for a restart: what it says now is not what it will say");
    }
    assert!(folder.join("system-monitor-reader.exe").exists());
    // It runs as long as somebody listens, and no longer.
    until("it runs", LONG, || {
        service().contains("RUNNING").then_some(())
    });
    pause(3000);
    let now: Vec<_> = person.things().into_iter().map(|t| t.name).collect();
    println!("{now:#?}");
    person.closes();
    until("it ends", Duration::from_secs(30), || {
        service().contains("STOPPED").then_some(())
    });
    let person = place.open(exe());
    to_settings(&person);
    until("it runs again", LONG, || {
        service().contains("RUNNING").then_some(())
    });
    person.presses(&t(words::HEAT_REMOVE));
    // Neither the service nor its files wait for a restart, only the driver does.
    if is_done(&person, words::HEAT_REMOVED) {
        println!("the driver is gone after a restart");
    }
    person.closes();
    assert!(!service().contains(SERVICE), "{}", service());
    assert!(!folder.exists());
}
