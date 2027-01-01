//! The history as the person sees it, for every test that looks at it.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use ft_plugin_run::Run;
use serde_json::json;
use system_monitor::words::{self, Word};

use super::{told, Told};
use crate::person::{self, pause, until, Person, Place, LONG};

pub type All = BTreeMap<u64, Told>;

/// Where these tests are taken to another computer, `SM_PLUGIN` is where the program is there.
pub fn exe() -> PathBuf {
    let here = env!("CARGO_BIN_EXE_system-monitor-plugin");
    std::env::var_os("SM_PLUGIN").map_or_else(|| here.into(), PathBuf::from)
}

pub fn t(word: Word) -> String {
    word.text().to_string()
}

pub fn seconds(n: u64) -> Duration {
    Duration::from_secs(n)
}

/// `hours` is None when the settings say nothing of the range.
pub fn settings(place: &Place, is_on: bool, hours: Option<u32>) {
    let mut items = json!({ "history": is_on });
    if let Some(hours) = hours {
        items["history_hours"] = json!(hours);
    }
    let all = json!({ "format": 1, "saved": 1, "items": items });
    place.put("settings.json", all.to_string().as_bytes());
}

pub fn data(place: &Place) -> PathBuf {
    place.data("")
}

/// What the curves are called: all that is said of them.
pub fn curves(person: &Person) -> String {
    let past = t(words::HISTORY_PAST);
    let is = |x: &person::Thing| x.name.starts_with(&past);
    let all = person.things();
    all.into_iter().find(is).map(|x| x.name).unwrap_or_default()
}

pub fn opened(place: &Place) -> Person {
    let mut run = place.launch_with(&exe(), Some(false));
    run.tell(|h| h.open(None));
    let person = Person::at(run);
    person.stays_back();
    person
}

pub fn history(place: &Place) -> PathBuf {
    place.data("history")
}

/// In the background from the start, as when FinalTools begins, unless `stays` is not so: then it would end at once.
pub fn hidden(place: &Place) -> Run {
    place.launch_with(&exe(), Some(true))
}

/// Whatever is in both is the same, only the oldest are no more there, and none is there twice or left out. How many went.
pub fn gone(before: &All, after: &All) -> usize {
    let count = before.keys().filter(|p| !after.contains_key(p)).count();
    let oldest = before.keys().take_while(|p| !after.contains_key(p));
    assert_eq!(count, oldest.count(), "one that is not the oldest is gone");
    for (place, told) in after {
        if let Some(own) = before.get(place) {
            assert_eq!(own, told, "the one at {place} is another");
        }
    }
    if let (Some((first, _)), Some((last, _))) = (after.first_key_value(), after.last_key_value()) {
        assert_eq!(after.len() as u64, last - first + 1);
    }
    count
}

/// Nothing at all is gone or another.
pub fn is_all_there(before: &All, place: &Place) {
    assert_eq!(gone(before, &told(&history(place))), 0);
}

/// The last of these names on the page of settings: the title bar has a button to close the window, called the same.
pub fn switches(person: &Person, to: Word) {
    person.waits_for(&t(words::KEEP_7), LONG);
    person.presses_last(&t(to));
}

pub fn page(person: &Person) {
    person.presses(&t(words::HISTORY_PAGE));
    until("the history", LONG, || {
        (!curves(person).is_empty()).then_some(())
    });
}

/// Presses it once its question could be read.
pub fn agrees(person: &Person, with: &str) {
    until("the question", LONG, || {
        person
            .things()
            .iter()
            .any(|x| x.name.starts_with(with))
            .then_some(())
    });
    pause(800);
    let all = person.things();
    let name = all.iter().rev().find(|x| x.name.starts_with(with)).unwrap();
    person.presses_last(&name.name);
}

/// Until the first place where something is put in.
pub fn before_first(word: Word) -> String {
    let all = word.with(&["|"]).to_string();
    all.split('|').next().unwrap().to_owned()
}
