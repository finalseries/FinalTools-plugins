use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use super::*;
use crate::disk::tests::Temp;
use crate::disk::Step;
use crate::stats::code;
use crate::stats::day::News;
use crate::stats::set::tests::{fill, news_of};
use crate::stats::set::{Refused, What};
use crate::stats::sum::Sum;

fn place(temp: &Temp) -> Place {
    Place::new(Folder::new(temp.0.join("data")))
        .unwrap()
        .unwrap()
}

/// With that many days, and a copy of the days before the last.
fn filled(temp: &Temp, days: i32) -> Place {
    let place = place(temp);
    let (mut set, kept) = place.replace(None, |_| {}).unwrap();
    assert_eq!(kept, None);
    fill(&mut set, 0..days - 1);
    place
        .copies()
        .make(set.folder(), Why::Daily, 0, Day(days))
        .unwrap();
    set.save(&news_of(days - 1, 1), true, |_| {}).unwrap();
    place
}

fn files(temp: &Temp, folder: &str) -> BTreeMap<String, Vec<u8>> {
    let folder = temp.0.join("data").join(folder);
    let all = std::fs::read_dir(folder).unwrap().map(|e| e.unwrap());
    all.map(|e| {
        (
            e.file_name().into_string().unwrap(),
            std::fs::read(e.path()).unwrap(),
        )
    })
    .collect()
}

fn sum(temp: &Temp, folder: &str) -> Option<Sum> {
    let folder = Folder::new(temp.0.join("data").join(folder));
    look_in(&folder).ok().flatten().map(|(w, _)| w.sum)
}

fn names(temp: &Temp) -> Vec<String> {
    let all = std::fs::read_dir(temp.0.join("data")).unwrap();
    let mut names: Vec<_> = all
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.retain(|n| n != LOCK);
    names.sort();
    names
}

/// AS-EDGE-205.
#[test]
fn only_one_process_may_write() {
    let temp = Temp::new();
    let folder = Folder::new(temp.0.join("data"));
    let first = place(&temp);
    assert!(Place::new(folder.clone()).unwrap().is_none());
    drop(first);
    assert!(!temp.0.join("data").join(LOCK).exists());
    assert!(Place::new(folder).unwrap().is_some());
}

/// AS-REQ-219, AS-REQ-220.
#[test]
fn what_was_there_is_kept_as_it_was() {
    let temp = Temp::new();
    let place = filled(&temp, 40);
    let damaged = temp.0.join("data").join(STATS).join("x.txt");
    // Also what nobody can read, or is not this program's.
    std::fs::write(&damaged, "mine").unwrap();
    let before = files(&temp, STATS);
    let copy = place.copies().look(1).unwrap().2;
    let (set, kept) = place.replace(Some(1), |m| m.saved = Some(5)).unwrap();
    assert_eq!(
        (kept.as_deref(), set.meta().saved),
        (Some("kept-1"), Some(5))
    );
    assert_eq!(files(&temp, "kept-1"), before);
    assert_eq!(sum(&temp, STATS), Some(copy.clone()));
    assert_eq!((copy.days, sum(&temp, "kept-1").unwrap().days), (39, 40));
    drop(set);
    let (_, kept) = place.replace(None, |_| {}).unwrap();
    assert_eq!(kept.as_deref(), Some("kept-2"));
    assert_eq!(sum(&temp, STATS), Some(Sum::default()));
    assert_eq!(names(&temp), ["copies", "kept-1", "kept-2", "stats"]);
}

/// AS-SAFE-15: a copy that is not whole, or a content that cannot be kept, changes nothing.
#[test]
fn what_cannot_be_done_changes_nothing() {
    let temp = Temp::new();
    let place = filled(&temp, 4);
    let before = files(&temp, STATS);
    let path = temp.0.join("data").join(COPIES).join("copy-1.dat");
    let whole = std::fs::read(&path).unwrap();
    let mut bytes = whole.clone();
    *bytes.last_mut().unwrap() ^= 1;
    std::fs::write(&path, bytes).unwrap();
    assert!(matches!(
        place.replace(Some(1), |_| {}),
        Err(Failed::Bad(Bad::Damaged))
    ));
    assert!(place.replace(Some(7), |_| {}).is_err());
    std::fs::write(&path, whole).unwrap();
    // Another program has a file of it open, and Windows does not move a folder then.
    let open = File::open(temp.0.join("data").join(STATS).join("index.dat")).unwrap();
    assert!(place.replace(Some(1), |_| {}).is_err());
    drop(open);
    assert_eq!(files(&temp, STATS), before);
    assert!(matches!(place.open(), Found::Set(_)));
    assert_eq!(
        names(&temp),
        ["copies", "stats"],
        "what was made for it is gone"
    );
}

/// A start that cannot move the new one to its place, or meets one it cannot read, leaves it where it is.
#[test]
fn what_waits_for_its_place_is_not_lost() {
    let temp = Temp::new();
    let place = filled(&temp, 4);
    let of = |name: &str| temp.0.join("data").join(name);
    let before = files(&temp, STATS);
    let wait = || std::fs::rename(of(STATS), of(NEXT)).unwrap();
    wait();
    let open = File::open(of(NEXT).join("index.dat")).unwrap();
    assert!(matches!(place.open(), Found::Failed(_)));
    assert!(matches!(place.replace(None, |_| {}), Err(Failed::Io(_))));
    assert_eq!(files(&temp, NEXT), before);
    drop(open);
    assert!(matches!(place.open(), Found::Set(_)));
    assert_eq!(files(&temp, STATS), before);

    // One of a later version, and one that is not whole.
    let (path, index) = (of(STATS).join("index.dat"), before["index.dat"].clone());
    let mut later = set::Index::read(&index).unwrap();
    later.version = VERSION + 1;
    for (bytes, bad) in [
        (later.bytes(), Bad::Later),
        (index[1..].to_vec(), Bad::Damaged),
    ] {
        std::fs::write(&path, bytes).unwrap();
        let before = files(&temp, STATS);
        wait();
        assert!(matches!(place.open(), Found::Bad(of) if of == bad));
        assert_eq!(files(&temp, STATS), before);
    }
    // And when the person has another put in its place it is kept.
    wait();
    let before = files(&temp, NEXT);
    let (_, kept) = place.replace(Some(1), |_| {}).unwrap();
    assert_eq!(files(&temp, &kept.unwrap()), before);
}

/// Whichever file it is that cannot be read: it fails and all is as it was, or it is done and says so.
#[test]
fn a_replacement_that_fails_has_replaced_nothing() {
    for reads in 0.. {
        let temp = Temp::new();
        drop(filled(&temp, 2));
        let old = files(&temp, STATS);
        let left = AtomicUsize::new(reads);
        let folder = Folder::with_fault(temp.0.join("data"), move |what, _| {
            let is_over = what == Step::Read
                && left
                    .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
                    .is_err();
            is_over.then(|| io::Error::from_raw_os_error(5))
        });
        let place = Place::new(folder).unwrap().unwrap();
        let done = place.replace(Some(1), |_| {});
        if let Ok((set, kept)) = done {
            assert_eq!(
                (set.folder().path(), kept.as_deref()),
                (&*temp.0.join("data").join(STATS), Some("kept-1"))
            );
            assert_eq!(files(&temp, "kept-1"), old);
            assert!(reads > 5, "{reads}");
            break;
        }
        assert_eq!(files(&temp, STATS), old, "{reads}");
        assert_eq!(names(&temp), ["copies", "stats"], "{reads}");
    }
}

/// AS-EDGE-213: whatever step it ends at, what was there is whole somewhere, or the new one is.
#[test]
fn wherever_a_replacement_ends_one_of_the_two_is_there() {
    let mut ends = [0; 3];
    for steps in 0.. {
        let temp = Temp::new();
        drop(filled(&temp, 35));
        let (old, new) = (files(&temp, STATS), sum(&temp, STATS).unwrap());
        let left = Arc::new(AtomicUsize::new(steps));
        let count = left.clone();
        let folder = Folder::with_fault(temp.0.join("data"), move |what, _| {
            let does = matches!(what, Step::Write | Step::Remove);
            let is_over = does
                && count
                    .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
                    .is_err();
            is_over.then(|| io::Error::from_raw_os_error(112))
        });
        let broken = Place::new(folder).unwrap().unwrap();
        let done = broken.replace(Some(1), |_| {}).is_ok();
        drop(broken);
        let place = place(&temp);
        let found = place.open();
        let is_old = names(&temp).contains(&"kept-1".into());
        assert_eq!(
            files(&temp, if is_old { "kept-1" } else { STATS }),
            old,
            "{steps}"
        );
        match found {
            Found::Set(_) if is_old => {
                assert_eq!(sum(&temp, STATS).unwrap().days, new.days - 1);
                ends[1] += 1;
            }
            Found::Set(_) => {
                assert_eq!(sum(&temp, STATS).unwrap(), new);
                ends[0] += 1;
            }
            _ => ends[2] += 1,
        }
        if done {
            break;
        }
    }
    assert!(ends[0] > 3 && ends[1] > 0 && ends[2] == 0, "{ends:?}");
}

/// AS-REQ-221: an earlier version is made one of this, or stays as it is.
#[test]
fn an_earlier_version_is_converted_whole_or_not_at_all() {
    let old = |temp: &Temp| {
        let place = filled(temp, 40);
        let Found::Set(set) = place.open() else {
            panic!()
        };
        let folder = set.folder().clone();
        let mut index = set.index().0.clone();
        let mut files = Vec::new();
        for part in &index.parts {
            if let What::Recent | What::Days(_) = part.what {
                let bytes = std::fs::read(folder.path().join(part.name())).unwrap();
                let bytes = code::days(&code::read_days(&bytes).unwrap(), 0);
                std::fs::write(folder.path().join(part.name()), &bytes).unwrap();
                files.push((part.name(), bytes));
            }
        }
        for part in &mut index.parts {
            if let Some((_, bytes)) = files.iter().find(|(n, _)| *n == part.name()) {
                (part.long, part.check) = (bytes.len() as u64, code::check_of(bytes).unwrap());
            }
        }
        index.version = 0;
        std::fs::write(folder.path().join(set::INDEX), index.bytes()).unwrap();
    };
    let temp = Temp::new();
    old(&temp);
    let (was, before) = (files(&temp, STATS), sum(&temp, STATS).unwrap());
    let place = place(&temp);
    let Found::Set(mut set) = place.open() else {
        panic!()
    };
    assert_eq!(set.version(), 0);
    place.convert(&mut set, 5, Day(40)).unwrap();
    assert_eq!(set.version(), VERSION);
    assert_eq!(set.meta().converted.as_ref().unwrap().copy, 2);
    assert_eq!(sum(&temp, STATS).unwrap(), before);
    let (head, index, sum_of) = place.copies().look(2).unwrap();
    assert_eq!(
        (head.why, index.version, sum_of),
        (Why::Converts, 0, before.clone())
    );
    let to = Folder::new(temp.0.join("to")).made().unwrap();
    place.copies().unpack(2, &to).unwrap();
    let unpacked = to.names().unwrap();
    assert!(unpacked
        .iter()
        .all(|n| std::fs::read(to.path().join(n)).unwrap() == was[n]));
    assert_eq!(unpacked.len(), was.len());
    drop(place);

    for steps in 0.. {
        let temp = Temp::new();
        old(&temp);
        let was = files(&temp, STATS);
        let left = Arc::new(AtomicUsize::new(steps));
        let count = left.clone();
        let folder = Folder::with_fault(temp.0.join("data"), move |what, _| {
            let is_over = what == Step::Write
                && count
                    .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
                    .is_err();
            is_over.then(|| io::Error::from_raw_os_error(112))
        });
        let broken = Place::new(folder).unwrap().unwrap();
        let Found::Set(mut set) = broken.open() else {
            panic!()
        };
        let done = broken.convert(&mut set, 5, Day(40)).is_ok();
        assert_eq!(files(&temp, STATS) == was, !done, "{steps}");
        assert_eq!(sum(&temp, STATS).unwrap(), before);
        if done {
            break;
        }
        // And the next time it is, with one copy.
        left.store(usize::MAX, Ordering::Relaxed);
        broken.convert(&mut set, 5, Day(40)).unwrap();
        assert_eq!(broken.copies().all().unwrap().len(), 2, "{steps}");
    }
}

#[test]
fn every_folder_has_its_own_files() {
    let of = |folder: &str, file: &str| files_of(folder).map(|is| is(file));
    assert_eq!(of("stats", "index.dat"), Some(true));
    assert_eq!(of("kept-12", "names.3.dat"), Some(true));
    assert_eq!(of("copies", "copy-3.dat"), Some(true));
    assert_eq!(of("copies", "index.dat"), Some(false));
    for folder in ["kept-0", "kept-01", "kept-", "kept-1000", "stats2", "log"] {
        assert_eq!(of(folder, "index.dat"), None, "{folder}");
    }
}

#[test]
fn what_is_refused_says_so() {
    let temp = Temp::new();
    let place = filled(&temp, 2);
    let Found::Set(mut set) = place.open() else {
        panic!()
    };
    std::fs::remove_dir_all(temp.0.join("data").join(STATS)).unwrap();
    assert!(matches!(
        set.save(&News::default(), false, |_| {}),
        Err(Refused::Changed)
    ));
    assert!(matches!(place.open(), Found::Nothing));
    // What was counted meanwhile goes on in what the person chose.
    let (mut set, _) = place.replace(Some(1), |_| {}).unwrap();
    set.save(&news_of(1, 1), true, |_| {}).unwrap();
    assert_eq!(sum(&temp, STATS).unwrap().days, 2);
}
