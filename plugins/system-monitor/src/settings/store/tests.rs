use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;
use std::{fs, io};

use super::*;
use crate::disk::tests::{leads, Temp};
use crate::disk::Step;
use crate::settings::{defaults, Choice, APPEARANCE, INTERVAL, ITEMS, READER_ASKED};
use crate::words;

fn open(temp: &Temp) -> Store {
    Store::open(Folder::new(&temp.0), &ITEMS, false)
}

fn change(store: &mut Store, item: usize, choice: usize) {
    store.save(&Changes::from([(item, choice)]), 1000).unwrap();
}

fn ready(store: &Store) -> Ready {
    match store.state() {
        State::Ready(ready) => ready,
        other => panic!("{other:?}"),
    }
}

fn broken(store: &Store) -> Broken {
    match store.state() {
        State::Broken(broken) => broken,
        other => panic!("{other:?}"),
    }
}

fn kept(store: &Store) -> Vec<String> {
    match store.state() {
        State::Ready(ready) => ready.kept.unwrap(),
        State::Broken(broken) => broken.kept.unwrap(),
        State::Busy => panic!(),
    }
}

fn bytes(temp: &Temp, name: &str) -> Vec<u8> {
    fs::read(temp.0.join(name)).unwrap()
}

/// Two settings, saved one after the other: appearance is dark now, and was light before.
fn twice(temp: &Temp) {
    let mut store = open(temp);
    change(&mut store, APPEARANCE, 1);
    change(&mut store, APPEARANCE, 2);
}

fn halve(temp: &Temp) -> Vec<u8> {
    let whole = bytes(temp, FILE);
    let half = whole[..whole.len() / 2].to_vec();
    fs::write(temp.0.join(FILE), &half).unwrap();
    half
}

/// A folder that is full, or cannot be read, for what is not 0.
fn hindered(temp: &Temp, what: &Arc<AtomicU8>, name: &'static str) -> Folder {
    let what = what.clone();
    Folder::with_fault(&temp.0, move |step, n| {
        let code = what.load(Ordering::Relaxed);
        (step == Step::Write && code != 0 && n.starts_with(name))
            .then(|| io::Error::from_raw_os_error(code.into()))
    })
}

#[test]
fn the_first_start_has_defaults_and_writes_nothing() {
    let temp = Temp::new();
    let store = open(&temp);
    let ready = ready(&store);
    assert_eq!(ready.values, defaults(&ITEMS));
    assert!(ready.invalid.is_empty() && !ready.lost);
    assert_eq!(ready.kept, Some(vec![]));
    assert_eq!(fs::read_dir(&temp.0).unwrap().count(), 0);
}

#[test]
fn what_is_saved_is_there_again_and_the_one_before_beside_it() {
    let temp = Temp::new();
    twice(&temp);
    assert_eq!(ready(&open(&temp)).values[..2], [2, 0]);
    let previous = Document::read(&bytes(&temp, PREVIOUS)).unwrap();
    assert_eq!(previous.values(&ITEMS).0[..2], [1, 0]);
}

#[test]
fn nothing_is_written_when_nothing_changes() {
    let temp = Temp::new();
    twice(&temp);
    let (file, previous) = (bytes(&temp, FILE), bytes(&temp, PREVIOUS));
    let mut store = open(&temp);
    change(&mut store, APPEARANCE, 2);
    change(&mut store, INTERVAL, 0);
    assert_eq!(bytes(&temp, FILE), file);
    assert_eq!(bytes(&temp, PREVIOUS), previous);
}

#[test]
fn a_full_disk_changes_nothing() {
    let temp = Temp::new();
    twice(&temp);
    let (file, previous) = (bytes(&temp, FILE), bytes(&temp, PREVIOUS));
    for name in [FILE, PREVIOUS] {
        let full = Arc::new(AtomicU8::new(112));
        let mut store = Store::open(hindered(&temp, &full, name), &ITEMS, false);
        let changes = Changes::from([(APPEARANCE, 0)]);
        assert_eq!(store.save(&changes, 0), Err(Failure::Full));
        assert_eq!(store.reset(0), Err(Failure::Full));
        assert_eq!(bytes(&temp, FILE), file);
        assert_eq!(bytes(&temp, PREVIOUS), previous);
        assert_eq!(
            fs::read_dir(&temp.0).unwrap().count(),
            2,
            "nothing is left over"
        );
        assert_eq!(ready(&store).values[..2], [2, 0]);
    }
}

#[test]
fn a_file_another_program_holds_is_busy_and_then_read() {
    use std::os::windows::fs::OpenOptionsExt;
    let temp = Temp::new();
    twice(&temp);
    let path = temp.0.join(FILE);
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(path)
        .unwrap();
    let mut store = open(&temp);
    assert!(matches!(store.state(), State::Busy));
    assert!(store.is_waiting() && !store.retry());
    assert!(store.save(&Changes::from([(APPEARANCE, 0)]), 0).is_err());
    assert!(store.reset(0).is_err());
    assert!(store.choose(Pick::Defaults, 0).is_err());
    drop(held);
    assert!(store.retry());
    assert_eq!(ready(&store).values[..2], [2, 0]);
}

#[test]
fn broken_settings_are_not_touched_until_there_is_a_choice() {
    let samples: [&[u8]; 5] = [
        b"",
        &[0; 200],
        b"{\"format\":1,",
        b"\xff\x00 anything",
        &[b' '; (1 << 21)],
    ];
    for sample in samples {
        let temp = Temp::new();
        twice(&temp);
        fs::write(temp.0.join(FILE), sample).unwrap();
        for _ in 0..2 {
            let mut store = open(&temp);
            let broken = broken(&store);
            assert_eq!(broken.why, Why::Unreadable);
            assert_eq!(broken.previous, Offer::From(Some(1000)));
            assert!(store.save(&Changes::from([(APPEARANCE, 0)]), 0).is_err());
            assert!(store.reset(0).is_err());
        }
        assert_eq!(bytes(&temp, FILE), sample);
    }
}

#[test]
fn going_back_to_the_one_before_keeps_the_original() {
    let temp = Temp::new();
    twice(&temp);
    let half = halve(&temp);
    let mut store = open(&temp);
    let original = store.choose(Pick::Previous, 5).unwrap().unwrap();
    assert_eq!(original, r"kept\settings-000001.json");
    assert_eq!(bytes(&temp, &original), half);
    assert_eq!(ready(&store).values[..2], [1, 0]);
    let again = open(&temp);
    assert_eq!(
        (&ready(&again).values[..2], kept(&again).len()),
        (&[1, 0][..], 1)
    );
}

#[test]
fn choosing_the_defaults_keeps_the_original_and_the_one_before() {
    let temp = Temp::new();
    twice(&temp);
    let half = halve(&temp);
    let previous = bytes(&temp, PREVIOUS);
    let mut store = open(&temp);
    let kept = store.choose(Pick::Defaults, 5).unwrap().unwrap();
    assert_eq!(bytes(&temp, &kept), half);
    assert_eq!(bytes(&temp, PREVIOUS), previous);
    assert_eq!(ready(&open(&temp)).values[..2], [0, 0]);
}

#[test]
fn a_choice_that_fails_changes_nothing_and_keeps_the_original_once() {
    let temp = Temp::new();
    twice(&temp);
    let half = halve(&temp);
    // No room for the original.
    let full = Arc::new(AtomicU8::new(112));
    let mut store = Store::open(hindered(&temp, &full, "settings-"), &ITEMS, false);
    let failed = store.choose(Pick::Previous, 0);
    assert_eq!(failed, Err(ChoiceFailure::NotKept(Failure::Full)));
    assert!(kept(&store).is_empty());
    // Room for that, and none for the settings.
    let mut store = Store::open(hindered(&temp, &full, FILE), &ITEMS, false);
    for _ in 0..2 {
        let failed = store.choose(Pick::Previous, 0);
        assert_eq!(failed, Err(ChoiceFailure::NotSaved(Failure::Full)));
        assert_eq!(kept(&store).len(), 1);
        assert_eq!(bytes(&temp, FILE), half);
    }
    // The program starts again, and there is room.
    let mut store = open(&temp);
    store.choose(Pick::Previous, 0).unwrap();
    let kept = kept(&store);
    assert_eq!((&ready(&store).values[..2], kept.len()), (&[1, 0][..], 1));
    assert_eq!(bytes(&temp, &format!(r"{KEPT}\{}", kept[0])), half);
}

#[test]
fn the_oldest_of_four_goes_when_the_choice_is_saved() {
    let temp = Temp::new();
    twice(&temp);
    // The clock of each is older than that of the one before it.
    for n in 1..=3u8 {
        fs::write(temp.0.join(FILE), [n]).unwrap();
        let mut store = open(&temp);
        assert_eq!(broken(&store).will_drop, None);
        store.choose(Pick::Defaults, -i64::from(n)).unwrap();
    }
    fs::write(temp.0.join(FILE), [4]).unwrap();
    let full = Arc::new(AtomicU8::new(112));
    let mut store = Store::open(hindered(&temp, &full, FILE), &ITEMS, false);
    let oldest = Some("settings-000001.json".to_owned());
    assert_eq!(broken(&store).will_drop, oldest);
    store.choose(Pick::Defaults, 0).unwrap_err();
    assert_eq!(kept(&store).len(), 4, "one more for the time being");
    assert_eq!(broken(&store).will_drop, oldest);
    full.store(0, Ordering::Relaxed);
    store.choose(Pick::Defaults, 0).unwrap();
    let names = kept(&store);
    assert_eq!(
        names,
        [
            "settings-000002.json",
            "settings-000003.json",
            "settings-000004.json"
        ]
    );
    let content = names.iter().map(|n| bytes(&temp, &format!(r"{KEPT}\{n}")));
    assert_eq!(content.collect::<Vec<_>>(), [[2], [3], [4]]);
    // And cleared, with nothing else.
    fs::write(temp.0.join(KEPT).join("note.txt"), "a person's").unwrap();
    // What a process that was ended while it copied leaves behind goes too.
    let half_kept = temp.0.join(KEPT).join("settings-000005.json.77.tmp");
    fs::write(&half_kept, "ha").unwrap();
    store.clear_kept().unwrap();
    assert!(kept(&store).is_empty() && !half_kept.exists());
    assert!(temp.0.join(KEPT).join("note.txt").exists());
    assert_eq!(ready(&open(&temp)).values[..2], [0, 0]);
}

#[test]
fn what_is_left_of_a_copy_goes_at_the_next_start() {
    let temp = Temp::new();
    fs::create_dir(temp.0.join(KEPT)).unwrap();
    for name in [
        "settings-000001.json",
        "settings-000002.json.77.tmp",
        "a.77.tmp",
    ] {
        fs::write(temp.0.join(KEPT).join(name), "x").unwrap();
    }
    fs::write(temp.0.join("settings.json.77.tmp"), "x").unwrap();
    sweep(&Folder::new(&temp.0));
    let left = |folder: std::path::PathBuf| fs::read_dir(folder).unwrap().count();
    assert_eq!(left(temp.0.join(KEPT)), 2, "that and what is another's");
    assert_eq!(left(temp.0.clone()), 1);
}

/// Neither by the folder of the originals nor by the one it is in, where another's file may have the very same name.
#[test]
fn at_the_start_nothing_goes_by_a_way_that_leads_elsewhere() {
    let temp = Temp::new();
    let (own, other) = (temp.0.join("own"), temp.0.join("other"));
    fs::create_dir_all(other.join(KEPT)).unwrap();
    let left = [
        "startup.json.77.tmp",
        r"kept\settings-000002.json.77.tmp",
        r"kept\startup-000002.json.77.tmp",
    ]
    .map(|name| other.join(name));
    for file in &left {
        fs::write(file, "x").unwrap();
    }
    let sweeps = || {
        sweep(&Folder::new(&own));
        crate::startup::records::originals(&Folder::new(&own)).sweep();
        assert!(left.iter().all(|file| file.exists()));
    };
    leads(&own, &other);
    sweeps();
    fs::remove_dir(&own).unwrap();
    fs::create_dir(&own).unwrap();
    leads(&own.join(KEPT), &other.join(KEPT));
    sweeps();
    fs::remove_dir(own.join(KEPT)).unwrap();
}

/// More than are kept would go.
#[test]
fn too_many_are_nobodys_where_the_folder_leads_elsewhere() {
    let temp = Temp::new();
    let (own, other) = (temp.0.join("own"), temp.0.join("other"));
    fs::create_dir_all(&own).unwrap();
    fs::create_dir_all(&other).unwrap();
    for n in 1..=5 {
        fs::write(other.join(format!("startup-{n:06}.json")), "x").unwrap();
    }
    let folder = Folder::new(&own);
    let originals = crate::startup::records::originals(&folder);
    leads(&own.join(KEPT), &other);
    originals.drop_oldest();
    assert_eq!(fs::read_dir(&other).unwrap().count(), 5);
    fs::remove_dir(own.join(KEPT)).unwrap();
    fs::rename(&other, own.join(KEPT)).unwrap();
    originals.drop_oldest();
    assert_eq!(originals.all().unwrap().len(), 3);
}

/// Windows takes both names for the same.
#[test]
fn a_copy_takes_no_place_of_one_that_is_called_almost_so() {
    let temp = Temp::new();
    let kept = temp.0.join(KEPT);
    fs::create_dir(&kept).unwrap();
    fs::write(kept.join("STARTUP-000001.json"), "theirs").unwrap();
    fs::write(temp.0.join(crate::startup::records::FILE), "own").unwrap();
    let folder = Folder::new(&temp.0);
    let name = crate::startup::records::originals(&folder).keep().unwrap();
    assert_eq!(name, "startup-000002.json");
    let theirs = fs::read(kept.join("STARTUP-000001.json")).unwrap();
    assert_eq!(theirs, b"theirs");
}

/// One of the same number would be lost, and nothing is said to be cleared.
#[test]
fn nothing_is_kept_or_cleared_while_it_is_not_known_what_is_there() {
    let temp = Temp::new();
    fs::write(temp.0.join(FILE), "first").unwrap();
    open(&temp).choose(Pick::Defaults, 0).unwrap();
    fs::write(temp.0.join(FILE), "second").unwrap();
    let folder = Folder::with_fault(&temp.0, |step, _| {
        (step == Step::List).then(|| io::Error::from_raw_os_error(5))
    });
    let mut store = Store::open(folder, &ITEMS, false);
    assert_eq!(broken(&store).kept, None);
    let failed = store.choose(Pick::Defaults, 0);
    assert_eq!(failed, Err(ChoiceFailure::NotKept(Failure::Denied)));
    assert_eq!(store.clear_kept(), Err((None, Failure::Denied)));
    assert_eq!(bytes(&temp, r"kept\settings-000001.json"), b"first");
    assert_eq!(bytes(&temp, FILE), b"second");
}

#[test]
fn what_is_taken_back_is_as_it_was() {
    let temp = Temp::new();
    let odd = r#"{"format":1,"items":{"appearance":"dark","interval":"often"}}"#;
    fs::write(temp.0.join(FILE), odd).unwrap();
    let mut store = open(&temp);
    change(&mut store, INTERVAL, 2);
    change(&mut store, INTERVAL, 1);
    change(&mut store, APPEARANCE, 1);
    store.take_back(0).unwrap();
    assert_eq!(ready(&store).invalid, [INTERVAL], "all three");
    assert!(String::from_utf8(bytes(&temp, FILE))
        .unwrap()
        .contains(r#""often""#));
    store.take_back(0).unwrap();
    assert_eq!(ready(&open(&temp)).values[..2], [2, 0], "once");

    let known = ready(&store).writes;
    change(&mut store, INTERVAL, 2);
    store.heard(known + 1);
    change(&mut store, APPEARANCE, 1);
    store.take_back(known + 1).unwrap();
    assert_eq!(
        ready(&open(&temp)).values[..2],
        [2, 2],
        "only what is not known"
    );
}

#[test]
fn settings_from_a_later_version_are_named_as_such() {
    let temp = Temp::new();
    fs::write(temp.0.join(FILE), r#"{"format":7,"all":"new"}"#).unwrap();
    let store = open(&temp);
    assert_eq!(broken(&store).why, Why::Newer);
    assert_eq!(broken(&store).previous, Offer::None);
}

#[test]
fn an_unusable_value_is_told_and_stays_until_it_is_changed() {
    let temp = Temp::new();
    let odd = r#"{"format":1,"items":{"appearance":"dark","interval":3,"later":{"x":1}}}"#;
    fs::write(temp.0.join(FILE), odd).unwrap();
    let mut store = open(&temp);
    assert_eq!(ready(&store).invalid, [INTERVAL]);
    change(&mut store, APPEARANCE, 1);
    let text = String::from_utf8(bytes(&temp, FILE)).unwrap();
    assert!(
        text.contains(r#""interval":3"#) && text.contains(r#""later":{"x":1}"#),
        "{text}"
    );
    // To the default it stands for, which is a choice too.
    change(&mut store, INTERVAL, 0);
    assert!(ready(&store).invalid.is_empty());
    let text = String::from_utf8(bytes(&temp, FILE)).unwrap();
    assert!(text.contains(r#""interval":1"#), "{text}");
}

#[test]
fn a_megabyte_is_read_and_more_is_not_written() {
    let temp = Temp::new();
    let around = r#"{"format":1,"items":{"appearance":"dark","later":""}}"#.len();
    let text = format!(
        r#"{{"format":1,"items":{{"appearance":"dark","later":"{}"}}}}"#,
        "x".repeat(MOST as usize - around)
    );
    assert_eq!(text.len() as u64, MOST);
    fs::write(temp.0.join(FILE), &text).unwrap();
    let mut store = open(&temp);
    assert_eq!(ready(&store).values[..2], [2, 0]);
    let failed = store.save(&Changes::from([(INTERVAL, 2)]), 0);
    assert_eq!(failed, Err(Failure::TooBig));
    assert_eq!(bytes(&temp, FILE), text.as_bytes());
    assert_eq!(ready(&store).values[..2], [2, 0]);
}

/// It would be longer than what can be read again.
#[test]
fn the_one_before_is_not_restored_when_it_gets_too_long() {
    let temp = Temp::new();
    let around = r#"{"format":1,"items":{"later":""}}"#.len();
    let text = format!(
        r#"{{"format":1,"items":{{"later":"{}"}}}}"#,
        "x".repeat(MOST as usize - around)
    );
    fs::write(temp.0.join(PREVIOUS), &text).unwrap();
    fs::write(temp.0.join(FILE), "?").unwrap();
    let mut store = open(&temp);
    let failed = store.choose(Pick::Previous, 1000);
    assert_eq!(failed, Err(ChoiceFailure::NotSaved(Failure::TooBig)));
    assert_eq!(bytes(&temp, FILE), b"?");
    assert!(kept(&store).is_empty());
    store.choose(Pick::Defaults, 1000).unwrap();
}

#[test]
fn when_both_are_broken_there_are_only_the_defaults() {
    let temp = Temp::new();
    twice(&temp);
    halve(&temp);
    fs::write(temp.0.join(PREVIOUS), "?").unwrap();
    let mut store = open(&temp);
    assert_eq!(broken(&store).previous, Offer::None);
    store.choose(Pick::Previous, 0).unwrap_err();
    store.choose(Pick::Defaults, 0).unwrap();
    // Nobody chose anything about the one before: it stays as it is.
    change(&mut store, APPEARANCE, 1);
    assert_eq!(bytes(&temp, PREVIOUS), b"?");
    assert!(ready(&store).previous_broken);
}

#[test]
fn missing_settings_are_the_first_start_only_without_the_rest() {
    let temp = Temp::new();
    twice(&temp);
    fs::remove_file(temp.0.join(FILE)).unwrap();
    let mut store = open(&temp);
    assert_eq!(broken(&store).why, Why::Gone);
    assert_eq!(
        store.choose(Pick::Previous, 0),
        Ok(None),
        "there is nothing to keep"
    );
    assert_eq!(ready(&store).values[..2], [1, 0]);

    fs::remove_file(temp.0.join(FILE)).unwrap();
    fs::remove_file(temp.0.join(PREVIOUS)).unwrap();
    let mut store = Store::open(Folder::new(&temp.0), &ITEMS, true);
    assert!(ready(&store).lost);
    change(&mut store, APPEARANCE, 1);
    assert!(!ready(&store).lost);
}

#[test]
fn a_reset_leaves_what_is_not_known_and_can_be_read_again() {
    let temp = Temp::new();
    fs::write(
        temp.0.join(FILE),
        r#"{"format":1,"items":{"appearance":"dark","interval":"?","later":2}}"#,
    )
    .unwrap();
    let mut store = open(&temp);
    store.reset(3).unwrap();
    let ready = ready(&open(&temp));
    assert_eq!((ready.values, ready.invalid), (defaults(&ITEMS), vec![]));
    assert!(String::from_utf8(bytes(&temp, FILE))
        .unwrap()
        .contains(r#""later":2"#));
}

/// It is an answer and no setting (SPEC-ADAPTATIONS.md C19).
#[test]
fn whoever_did_not_want_the_driver_is_not_asked_again_after_a_reset() {
    let temp = Temp::new();
    let mut store = open(&temp);
    change(&mut store, APPEARANCE, 1);
    change(&mut store, READER_ASKED, 1);
    store.reset(3).unwrap();
    let values = ready(&open(&temp)).values;
    assert_eq!((values[APPEARANCE], values[READER_ASKED]), (0, 1));
}

#[test]
fn a_clock_ten_years_off_changes_nothing() {
    let temp = Temp::new();
    const TEN: i64 = 10 * 366 * 24 * 3600 * 1000;
    let mut store = open(&temp);
    store
        .save(&Changes::from([(APPEARANCE, 1)]), TEN * 6)
        .unwrap();
    store.save(&Changes::from([(APPEARANCE, 2)]), -TEN).unwrap();
    let file = bytes(&temp, FILE);
    assert_eq!(ready(&open(&temp)).values[..2], [2, 0]);
    assert_eq!(bytes(&temp, FILE), file);
    halve(&temp);
    let mut store = open(&temp);
    assert_eq!(broken(&store).previous, Offer::From(Some(TEN * 6)));
    store.choose(Pick::Previous, 0).unwrap();
    assert_eq!(ready(&store).values[..2], [1, 0]);
}

/// A version with one setting more reads the file of the one before it (SM-EDGE-201).
#[test]
fn a_new_setting_has_its_default() {
    static MORE: [Item; 2] = [
        Item {
            key: "appearance",
            name: words::APPEARANCE,
            what: words::APPEARANCE,
            choices: &[
                Choice {
                    raw: "\"system\"",
                    name: words::APPEARANCE,
                },
                Choice {
                    raw: "\"dark\"",
                    name: words::APPEARANCE,
                },
            ],
            default: 0,
        },
        Item {
            key: "added",
            name: words::APPEARANCE,
            what: words::APPEARANCE,
            choices: &[
                Choice {
                    raw: "false",
                    name: words::APPEARANCE,
                },
                Choice {
                    raw: "true",
                    name: words::APPEARANCE,
                },
            ],
            default: 1,
        },
    ];
    let temp = Temp::new();
    twice(&temp);
    let ready = ready(&Store::open(Folder::new(&temp.0), &MORE, false));
    assert_eq!((&ready.values[..2], ready.invalid), (&[1, 1][..], vec![]));
}
