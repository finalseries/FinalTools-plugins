use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use super::*;
use crate::disk::tests::Temp;
use crate::disk::Step;
use crate::stats::day::{Count, Counts, Interface, Of, Program};

/// Something of everything on that day.
pub fn news_of(day: i32, many: u64) -> News {
    let mut news = News::default();
    let mut totals = code::tests::a_day(many);
    totals.hours.entry(9).or_default().more(Count::Left, many);
    news.days.insert(Day(day), totals);
    news.keys
        .insert(Day(day), Keys::from([(30, many), (48, 2 * many)]));
    news.names.programs.insert(3, Program::default());
    news.names.nets.insert(1, Interface::default());
    news
}

/// With that many days, one after the other. All but the last are in their months.
pub fn a_set(temp: &Temp, days: i32) -> Set {
    let folder = Folder::new(temp.0.join("stats"));
    Set::make(&folder, Meta::default()).unwrap();
    let mut set = opened(&folder);
    fill(&mut set, 0..days);
    set
}

pub fn fill(set: &mut Set, days: std::ops::Range<i32>) {
    let last = days.end - 1;
    let mut before = News::default();
    (days.start..last).for_each(|day| before.add(&news_of(day, 1)));
    for news in [before, news_of(last, 1)] {
        set.save(&news, true, |_| {}).unwrap();
    }
}

fn opened(folder: &Folder) -> Set {
    match Set::open(folder.clone()) {
        Found::Set(set) => *set,
        Found::Nothing => panic!("there is none"),
        Found::Bad(bad) => panic!("{bad:?}"),
        Found::Failed(e) => panic!("{e}"),
    }
}

fn sum(folder: &Folder) -> Sum {
    look_in(folder).unwrap().unwrap().0.sum
}

fn files(folder: &Folder) -> BTreeMap<String, Vec<u8>> {
    let all = folder.names().unwrap().into_iter();
    all.map(|n| (n.clone(), std::fs::read(folder.path().join(n)).unwrap()))
        .collect()
}

#[test]
fn what_is_saved_is_there_after_the_next_start() {
    let temp = Temp::new();
    let set = a_set(&temp, 70);
    let expected = |see: &mut dyn FnMut(Day, &Totals)| {
        (0..70).for_each(|d| see(Day(d), &news_of(d, 1).days[&Day(d)]))
    };
    let again = opened(set.folder());
    for set in [&set, &again] {
        let mut wanted = BTreeMap::new();
        expected(&mut |day, of| drop(wanted.insert(day, of.clone())));
        let mut found = BTreeMap::new();
        set.each_day(Day(0)..=Day(99), |day, of| {
            assert!(found.insert(day, of.clone()).is_none())
        })
        .unwrap();
        assert_eq!(found, wanted);
        let (mut days, mut keys) = (Vec::new(), 0);
        set.each_day(Day(25)..=Day(33), |day, _| days.push(day.0))
            .unwrap();
        set.each_days_keys(Day(25)..=Day(33), |_, of| keys += of[&48])
            .unwrap();
        assert_eq!((days, keys), ((25..=33).collect(), 18));
    }
    // January, February and March of 1970, and today.
    let names: Vec<_> = files(set.folder()).into_keys().collect();
    let what: Vec<_> = names.iter().map(|n| n.split('.').next().unwrap()).collect();
    assert_eq!(
        what,
        [
            "days-1970-01",
            "days-1970-02",
            "days-1970-03",
            "index",
            "keys-1970-01",
            "keys-1970-02",
            "keys-1970-03",
            "names",
            "recent-keys",
            "recent"
        ]
    );
    assert!(names.iter().all(|n| is_own(n)));
}

#[test]
fn a_day_that_is_written_to_again_is_still_one() {
    let temp = Temp::new();
    let mut set = a_set(&temp, 40);
    // The clock was set back, and right again.
    for (day, many) in [(3, 2), (39, 2), (35, 2), (3, 3), (40, 1)] {
        set.save(&news_of(day, 1), true, |_| {}).unwrap();
        let mut times = BTreeMap::new();
        set.each_day(Day(0)..=Day(99), |d, of| {
            assert!(times.insert(d.0, of.hours[&9].get(Count::Left)).is_none());
        })
        .unwrap();
        assert_eq!(sum(set.folder()), sum(opened(set.folder()).folder()));
        assert_eq!(times[&day], many, "{day}");
    }
    let all = sum(set.folder());
    assert_eq!((all.days, all.counts[Count::Left as usize]), (41, 45));
    assert_eq!((all.days_with_keys, all.keys), (41, 45 * 3));
}

/// AS-REQ-206, AS-REQ-208: which keys were pressed is only there when that is said, and never as it was before.
#[test]
fn single_keys_are_kept_apart_and_only_as_they_are() {
    let temp = Temp::new();
    let mut set = a_set(&temp, 1);
    let keys = |set: &Set| {
        let all = files(set.folder()).into_iter();
        all.filter(|(n, _)| n.contains("keys")).collect::<Vec<_>>()
    };
    let before = keys(&set);
    for day in [0, 0, 1, 2] {
        set.save(&news_of(day, 5), false, |_| {}).unwrap();
        assert_eq!(keys(&set), before);
    }
    set.save(&news_of(2, 7), true, |_| {}).unwrap();
    let after = keys(&set);
    assert!(after.iter().all(|f| !before.contains(f)));
    let recent = after.iter().find(|(n, _)| n.starts_with("recent")).unwrap();
    let expected = BTreeMap::from([(Day(2), Keys::from([(30, 7), (48, 14)]))]);
    assert_eq!(code::read_keys(&recent.1), Ok(expected));
}

/// A content that the program may be ended in the middle of, at any step: what comes then does not happen any more.
fn breaks_at(
    path: std::path::PathBuf,
    step: Arc<AtomicUsize>,
    done: Arc<Mutex<Vec<String>>>,
) -> Folder {
    Folder::with_fault(path, move |what, name| {
        if what == Step::Read || what == Step::List {
            return None;
        }
        let left = step.load(Ordering::Relaxed);
        if left == 0 {
            return Some(io::Error::from_raw_os_error(112));
        }
        step.store(left - 1, Ordering::Relaxed);
        done.lock().unwrap().push(format!("{what:?} {name}"));
        None
    })
}

/// AS-REQ-209, AS-SAFE-13: whatever step it is that is not done, there is the whole content before or the whole one after.
#[test]
fn wherever_it_ends_one_whole_content_is_there() {
    let temp = Temp::new();
    let set = a_set(&temp, 40);
    let path = set.folder().path().to_owned();
    drop(set);
    let all = files(&Folder::new(&path));
    // Another month is written to, and today goes into its own.
    let mut news = news_of(5, 3);
    news.add(&news_of(60, 1));
    let (before, mut steps) = (sum(&Folder::new(&path)), 0);
    let mut seen = [false; 2];
    loop {
        std::fs::remove_dir_all(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        all.iter()
            .for_each(|(n, b)| std::fs::write(path.join(n), b).unwrap());
        let (left, did) = (Arc::new(AtomicUsize::new(usize::MAX)), Arc::default());
        let mut set = opened(&breaks_at(path.clone(), left.clone(), did));
        left.store(steps, Ordering::Relaxed);
        let done = set.save(&news, true, |m| m.saved = Some(9));
        let is_done = left.load(Ordering::Relaxed) > 0;
        drop(set);
        let after = opened(&Folder::new(&path));
        let is = sum(after.folder());
        assert_eq!(is != before, done.is_ok(), "after {steps} steps");
        assert_eq!(after.meta().saved.is_some(), done.is_ok());
        if is != before {
            assert_eq!(
                is.counts[Count::Left as usize],
                before.counts[Count::Left as usize] + 4
            );
            assert_eq!(is.keys, before.keys + 12);
        }
        seen[usize::from(done.is_ok())] = true;
        // And nothing is left of the other one.
        let names: BTreeSet<_> = after
            .index()
            .0
            .parts
            .iter()
            .map(Part::name)
            .chain([INDEX.into()])
            .collect();
        assert_eq!(
            files(after.folder()).into_keys().collect::<BTreeSet<_>>(),
            names
        );
        if is_done {
            break;
        }
        steps += 1;
    }
    assert!(seen == [true; 2] && steps > 10, "{steps}");
}

/// AS-REQ-211, AS-REQ-212: what could not be saved is saved the next time, once.
#[test]
fn what_failed_is_tried_again_without_a_loss() {
    let temp = Temp::new();
    let set = a_set(&temp, 2);
    let path = set.folder().path().to_owned();
    let before = files(set.folder());
    for steps in 0..6 {
        let left = Arc::new(AtomicUsize::new(usize::MAX));
        let mut set = opened(&breaks_at(path.clone(), left.clone(), Arc::default()));
        left.store(steps, Ordering::Relaxed);
        let many = sum(set.folder()).keys;
        if set.save(&news_of(1, 1), true, |_| {}).is_err() {
            left.store(usize::MAX, Ordering::Relaxed);
            set.save(&news_of(1, 1), true, |_| {}).unwrap();
        }
        assert_eq!(sum(set.folder()).keys, many + 3, "{steps}");
    }
    assert_ne!(files(&Folder::new(&path)), before);
}

/// An index took its place, but it cannot be said whether it did: no file of either content goes, and what was to be saved,
/// which is still new to whoever wanted that, is there once in the end.
#[test]
fn nothing_goes_while_it_is_not_known_which_index_is_there() {
    for (times, then) in [(1, "saves"), (2, "saves"), (2, "ends"), (1, "changes")] {
        let temp = Temp::new();
        let set = a_set(&temp, 40);
        let (path, before) = (set.folder().path().to_owned(), sum(set.folder()));
        drop(set);
        // 0: all is well. 1: the next that settles fails, and then nobody can read the index (2).
        let state = Arc::new(AtomicUsize::new(0));
        let of = state.clone();
        let folder = Folder::with_fault(&path, move |step, name| {
            let fails = match step {
                Step::Settle => of
                    .compare_exchange(1, 2, Ordering::Relaxed, Ordering::Relaxed)
                    .is_ok(),
                Step::Read => name == INDEX && of.load(Ordering::Relaxed) == 2,
                _ => false,
            };
            fails.then(|| io::Error::from_raw_os_error(32))
        });
        let (mut set, mut news) = (opened(&folder), News::default());
        for n in 0..times {
            news.add(&news_of(5 + 40 * n, 1));
            state.store(1, Ordering::Relaxed);
            let done = set.save(&news, true, |_| {});
            assert!(matches!(done, Err(Refused::Failed(_))));
            assert_eq!(state.swap(0, Ordering::Relaxed), 2);
            // Each is whole, should the program end here.
            let now = sum(&Folder::new(&path));
            assert_eq!(now.keys, before.keys + 3 * (n as u128 + 1));
        }
        if then == "changes" {
            // Somebody else writes to a file that only the new index names.
            let index = look_in(&Folder::new(&path)).unwrap().unwrap().0.index;
            let part = index.parts.iter().find(|p| p.what == What::Recent).unwrap();
            std::fs::write(path.join(part.name()), "mine").unwrap();
            let before = files(&folder);
            assert!(matches!(set.is_as_left(), Err(Refused::Changed)));
            let done = set.save(&news, true, |_| {});
            assert!(matches!(done, Err(Refused::Changed)));
            assert_eq!(files(&folder), before);
            continue;
        }
        if then == "saves" {
            set.is_as_left().map(drop).unwrap();
            news.add(&news_of(60, 1));
            set.save(&news, true, |_| {}).unwrap();
            assert_eq!(sum(&folder).keys, before.keys + 3 * (times as u128 + 1));
        }
        drop(set);
        let set = opened(&Folder::new(&path));
        let parts = set.index().0.parts.len();
        assert_eq!(files(set.folder()).len(), parts + 1, "no rest");
    }
}

/// What nobody could read again is not written, and what there is stays.
/// AS-REQ-212, AS-EDGE-204: why it was not saved is what the person can do something about.
#[test]
fn an_index_that_is_open_is_told_from_one_that_may_not_be_replaced() {
    let temp = Temp::new();
    let mut set = a_set(&temp, 2);
    let folder = set.folder().path().to_owned();
    let index = folder.join(INDEX);
    let mut fails = || match set.save(&news_of(1, 1), true, |_| {}) {
        Err(Refused::Failed(e)) => e.raw_os_error(),
        other => panic!("{other:?}"),
    };
    // So nobody can remove it.
    let other =
        std::os::windows::fs::OpenOptionsExt::share_mode(std::fs::File::options().read(true), 1)
            .open(&index)
            .unwrap();
    assert_eq!(fails(), Some(32));
    drop(other);
    let rights = |of: &std::path::Path, how: &[&str]| {
        let done = std::process::Command::new("icacls")
            .arg(of)
            .args(how)
            .output();
        assert!(done.unwrap().status.success());
    };
    rights(&folder, &["/deny", "*S-1-1-0:(DC)"]);
    rights(&index, &["/deny", "*S-1-1-0:(DE)"]);
    let denied = fails();
    rights(&index, &["/remove:d", "*S-1-1-0"]);
    rights(&folder, &["/remove:d", "*S-1-1-0"]);
    assert_eq!(denied, Some(5));
    assert!(set.save(&news_of(1, 1), true, |_| {}).is_ok());
}

#[test]
fn what_would_not_be_taken_is_not_saved() {
    let with = |change: &dyn Fn(&mut News)| {
        let mut news = news_of(40, 1);
        change(&mut news);
        news
    };
    let day = |news: &mut News, change: &dyn Fn(&mut Totals)| {
        change(news.days.get_mut(&Day(40)).unwrap());
    };
    let all = [
        with(&|n| {
            day(n, &|d| {
                d.programs.insert(77, Counts::default());
            })
        }),
        with(&|n| day(n, &|d| drop(d.nets.insert(77, Default::default())))),
        with(&|n| {
            day(n, &|d| {
                d.hours.insert(24, Counts::default());
            })
        }),
        with(&|n| {
            let long = Program {
                name: "x".repeat((1 << 16) + 1).into(),
                ..Program::default()
            };
            n.names.programs.insert(4, long);
        }),
        with(&|n| {
            n.days.insert(Day(-1), Totals::default());
        }),
        with(&|n| {
            n.keys.insert(Day(Day::LAST.0 + 1), Keys::new());
        }),
    ];
    let temp = Temp::new();
    let mut set = a_set(&temp, 40);
    let before = files(set.folder());
    for (n, news) in all.iter().enumerate() {
        let done = set.save(news, true, |_| {});
        assert!(matches!(done, Err(Refused::Failed(_))), "{n}");
        assert_eq!(files(set.folder()), before, "{n}");
    }
    set.save(&news_of(40, 1), true, |_| {}).unwrap();
}

/// Nor is what would be too long to be read.
#[test]
fn what_is_too_long_would_not_be_taken() {
    let index = |long| Index {
        version: VERSION,
        generation: 1,
        meta: Meta::default(),
        parts: vec![Part {
            what: What::Names,
            generation: 1,
            long,
            check: 0,
        }],
    };
    let taken = |index| would_be_taken(&index, &Files::new(), &Names::default()).is_ok();
    assert!(taken(index(LONGEST_PART)) && !taken(index(LONGEST_PART + 1)));
    let mut long = index(1);
    long.meta.without_copy = (0..=Day::LAST.0).map(Day).collect();
    assert!(!taken(long), "the index itself");
}

/// AS-EDGE-207.
#[test]
fn what_somebody_changed_is_not_written_over() {
    for how in 0..8 {
        let temp = Temp::new();
        let mut set = a_set(&temp, 40);
        let path = set.folder().path().to_owned();
        // The days that are written to, and for the last one the month into which yesterday goes.
        let is_it = |p: &&Part| match p.what {
            What::Days(month) => how == 7 && month == Day(39).month(),
            what => how != 7 && what == What::Recent,
        };
        let part = path.join(set.index().0.parts.iter().find(is_it).unwrap().name());
        let bytes = std::fs::read(&part).unwrap();
        match how {
            0 => std::fs::remove_dir_all(&path).unwrap(),
            1 => std::fs::remove_file(path.join(INDEX)).unwrap(),
            2 => std::fs::remove_file(&part).unwrap(),
            3 => std::fs::write(&part, vec![0; bytes.len()]).unwrap(),
            // One that is whole, and as long, but of another time, or not even that.
            4 | 6 | 7 => {
                let (day, of) = code::read_days(&bytes).unwrap().pop_first().unwrap();
                let mut days = code::read_days(&bytes).unwrap();
                let mut other = of.clone();
                other.hours.get_mut(&9).unwrap().0[Count::Keys as usize] += 1;
                days.insert(day, other);
                let other = code::days(&days, VERSION);
                assert!(other.len() == bytes.len() && other != bytes);
                let time = std::fs::metadata(&part).unwrap().modified().unwrap();
                std::fs::write(&part, other).unwrap();
                if how > 4 {
                    let file = std::fs::File::options().write(true).open(&part).unwrap();
                    file.set_modified(time).unwrap();
                }
            }
            _ => Set::make(&Folder::new(&path), Meta::default()).unwrap(),
        }
        let before = path.exists().then(|| files(&Folder::new(&path)));
        let done = set.save(&news_of(40, 1), true, |_| {});
        assert!(matches!(done, Err(Refused::Changed)), "{how}");
        assert_eq!(path.exists().then(|| files(&Folder::new(&path))), before);
    }
    // Somebody wrote the same to it.
    let temp = Temp::new();
    let mut set = a_set(&temp, 3);
    let part = set.folder().path().join(set.index().0.parts[2].name());
    let bytes = std::fs::read(&part).unwrap();
    std::thread::sleep(Duration::from_millis(20));
    std::fs::write(&part, bytes).unwrap();
    set.save(&news_of(40, 1), true, |_| {}).unwrap();
}

/// AS-REQ-218, AS-SAFE-14: whatever is wrong with it is known at the start, and nothing of it is changed.
#[test]
fn what_is_damaged_is_known_and_stays_as_it_is() {
    let temp = Temp::new();
    let set = a_set(&temp, 40);
    let folder = set.folder().clone();
    drop(set);
    // The rest of something that was broken off.
    std::fs::write(folder.path().join("recent.9999.dat"), "x").unwrap();
    for name in folder
        .names()
        .unwrap()
        .iter()
        .filter(|n| !n.contains("9999"))
    {
        let path = folder.path().join(name);
        let bytes = std::fs::read(&path).unwrap();
        let mut other = bytes.clone();
        other[bytes.len() / 2] ^= 1;
        for content in [
            Some(other),
            Some(bytes[..bytes.len() - 1].into()),
            Some(Vec::new()),
            None,
        ] {
            match &content {
                Some(content) => std::fs::write(&path, content).unwrap(),
                None => std::fs::remove_file(&path).unwrap(),
            }
            let before = files(&folder);
            match Set::open(folder.clone()) {
                Found::Bad(Bad::Damaged) => assert!(name != INDEX || content.is_some()),
                Found::Nothing => assert!(name == INDEX && content.is_none()),
                _ => panic!("{name} was taken"),
            }
            assert_eq!(files(&folder), before);
        }
        std::fs::write(&path, bytes).unwrap();
    }
    assert!(matches!(Set::open(folder.clone()), Found::Set(_)));
    assert!(!folder.names().unwrap().contains(&"recent.9999.dat".into()));
}

#[test]
fn a_later_version_is_not_touched() {
    let temp = Temp::new();
    let set = a_set(&temp, 2);
    let folder = set.folder().clone();
    let mut index = set.index().0.clone();
    index.version = VERSION + 1;
    std::fs::write(folder.path().join(INDEX), index.bytes()).unwrap();
    let before = files(&folder);
    assert!(matches!(Set::open(folder.clone()), Found::Bad(Bad::Later)));
    assert_eq!(files(&folder), before);
}

/// A day that is in two files would be counted twice.
#[test]
fn what_does_not_fit_together_is_not_taken() {
    let temp = Temp::new();
    let set = a_set(&temp, 3);
    let (index, _) = set.index();
    let recent = index.parts.iter().find(|p| p.what == What::Recent).unwrap();
    let month = index
        .parts
        .iter()
        .find(|p| matches!(p.what, What::Days(_)))
        .unwrap();
    let bytes = |part: &Part| std::fs::read(set.folder().path().join(part.name())).unwrap();
    let with = |what, content: Vec<u8>| {
        let files = [(what, Some(content.clone()))];
        let index = with_parts(index.clone(), &files);
        look(&index.bytes(), |p| {
            Ok(if p.what == what {
                content.clone()
            } else {
                bytes(p)
            })
        })
        .is_ok()
    };
    assert!(with(month.what, bytes(month)));
    // Each is whole, and as long as the one the index names.
    let mut other = code::read_days(&bytes(recent)).unwrap();
    other
        .values_mut()
        .for_each(|d| d.hours.get_mut(&9).unwrap().0[Count::Keys as usize] += 1);
    let other = code::days(&other, VERSION);
    assert_eq!(other.len() as u64, recent.long);
    let taken = look(&index.bytes(), |p| {
        Ok(if p.what == What::Recent {
            other.clone()
        } else {
            bytes(p)
        })
    });
    assert!(taken.is_err(), "it is not the one that was saved");
    let mut days = code::read_days(&bytes(month)).unwrap();
    days.extend(code::read_days(&bytes(recent)).unwrap());
    assert!(
        !with(month.what, code::days(&days, VERSION)),
        "a day is twice"
    );
    days.retain(|d, _| *d == Day(0));
    let other = days[&Day(0)].clone();
    days.insert(Day(31), other.clone());
    assert!(
        !with(month.what, code::days(&days, VERSION)),
        "it is of another month"
    );
    let mut unnamed = other;
    unnamed.programs.insert(77, Counts::default());
    assert!(
        !with(month.what, code::days(&[(Day(0), unnamed)].into(), VERSION)),
        "nobody knows what 77 is"
    );
    assert!(!with(month.what, code::days(&BTreeMap::new(), VERSION)));
}

#[test]
fn only_the_names_it_gives_are_its_own() {
    for name in [
        "index.dat",
        "names.1.dat",
        "recent.0.dat",
        "recent-keys.12.dat",
        "days-2027-01.7.dat",
        "keys-9999-12.7.dat",
    ] {
        assert!(is_own(name), "{name}");
    }
    for name in [
        "index.dat.bak",
        "names.01.dat",
        "names.dat",
        "days-2027-1.7.dat",
        "days-2027-13.7.dat",
        "days-2027-00.7.dat",
        "recent.-1.dat",
        "other.1.dat",
        "days-.1.dat",
    ] {
        assert!(!is_own(name), "{name}");
    }
}

/// AS-REQ-201, AS-REQ-202: nothing that was pressed is anywhere else than in the files for it.
#[test]
fn which_keys_were_pressed_is_in_no_other_file() {
    let temp = Temp::new();
    let mut set = a_set(&temp, 1);
    let mut news = News::default();
    let day = news.days.entry(Day(9)).or_default();
    day.hours.insert(9, Counts::of(&[(Count::Keys, 3)]));
    day.of_mut(Of::Recorded).add(540, 541);
    let mut other = news.clone();
    news.keys.insert(Day(9), Keys::from([(1, 3)]));
    other.keys.insert(Day(9), Keys::from([(2, 1), (3, 2)]));
    let folder = set.folder().clone();
    let before = files(&folder);
    let mut of = |news: &News| {
        let path = folder.path();
        std::fs::remove_dir_all(path).unwrap();
        std::fs::create_dir(path).unwrap();
        before
            .iter()
            .for_each(|(n, b)| std::fs::write(path.join(n), b).unwrap());
        set = opened(&folder);
        set.save(news, true, |_| {}).unwrap();
        files(&folder)
    };
    let (one, two) = (of(&news), of(&other));
    for (name, content) in &one {
        // The index has the check of those that are for it.
        let may = name.starts_with("recent-keys") || name == INDEX;
        assert_eq!(content != &two[name], may, "{name}");
    }
}

/// AS-REQ-224: that many keys, programs and interfaces in every hour or on every day.
fn a_full_day(day: i32, names: &Names, number: &mut u64) -> News {
    let mut next = |most: u64| {
        *number = number
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (*number >> 33) % most
    };
    let mut totals = Totals::default();
    let mut counts = |by: u64| {
        let mut counts = Counts::default();
        counts.0.iter_mut().for_each(|n| *n = 1 + next(40_000 / by));
        counts.0[Count::Distance as usize] *= 100_000;
        counts
    };
    for hour in 0..24 {
        let mut of = counts(1);
        of.0[Count::Unheard as usize] = 0;
        totals.hours.insert(hour, of);
    }
    for id in names.programs.keys() {
        let mut of = counts(2);
        of.0[Count::On as usize] = 0;
        totals.programs.insert(*id, of);
    }
    for id in names.nets.keys() {
        let to = totals.nets.entry(*id).or_default();
        for hour in 0..24 {
            let flow = crate::stats::day::Flow {
                down: next(20_000_000_000),
                up: next(2_000_000_000),
            };
            to.hours.insert(hour, flow);
        }
    }
    for of in Of::ALL {
        (0..8u16).for_each(|n| {
            totals
                .of_mut(of)
                .add(n * 180, n * 180 + 1 + next(170) as u16)
        });
    }
    let keys = (0..110).map(|key| (key, 1 + next(5_000))).collect();
    News {
        days: [(Day(day), totals)].into(),
        keys: [(Day(day), keys)].into(),
        names: Names::default(),
    }
}

/// Bytes this process has written so far.
#[allow(unsafe_code)]
fn written() -> u64 {
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessIoCounters, IO_COUNTERS};
    let mut of = IO_COUNTERS::default();
    // SAFETY: the structure outlives the call.
    unsafe { GetProcessIoCounters(GetCurrentProcess(), &mut of) }.unwrap();
    of.WriteTransferCount
}

/// AS-REQ-224, AS-REQ-226. By itself and in a release build: `cargo test --release -p activity-stats --lib ten_years --
/// --ignored --nocapture`.
#[test]
#[ignore = "measures, for a release build, by itself"]
fn ten_years_are_small_and_quick() {
    use std::time::Instant;
    let temp = Temp::new();
    let folder = Folder::new(temp.0.join("stats"));
    Set::make(&folder, Meta::default()).unwrap();
    let mut set = opened(&folder);
    let mut names = Names::default();
    for id in 1..=40 {
        let program = Program {
            name: format!("Program {id}").into(),
            file: format!("program-{id}.exe").into(),
            product: format!("Program {id}").into(),
            path: format!(r"C:\Program Files\Somebody {id}\Program {id}\program-{id}.exe").into(),
            ..Program::default()
        };
        names.programs.insert(id, program);
    }
    (1..=4).for_each(|id| drop(names.nets.insert(id, Interface::default())));
    const DAYS: i32 = 3_652;
    let (first, mut number) = (20_454 - DAYS, 1);
    let mut news = News {
        names: names.clone(),
        ..News::default()
    };
    for day in first..first + DAYS {
        news.add(&a_full_day(day, &names, &mut number));
        if day % 30 == 0 || day + 1 == first + DAYS {
            set.save(&std::mem::take(&mut news), true, |_| {}).unwrap();
        }
    }
    let size = || -> u64 {
        folder
            .listing()
            .unwrap()
            .iter()
            .map(|(_, long, _)| long)
            .sum()
    };
    println!(
        "{} files, {:.1} MB",
        folder.listing().unwrap().len(),
        size() as f64 / 1e6
    );
    assert!(
        size() < 50_000_000,
        "with three copies of it that is 200 MB"
    );

    let took = |what: &str, most: u64, does: &mut dyn FnMut()| {
        let began = Instant::now();
        does();
        let took = began.elapsed();
        println!("{what}: {took:?}");
        assert!(took < Duration::from_millis(most));
    };
    took("the start, with a look at all of it", 500, &mut || {
        drop(opened(&folder))
    });
    for year in 0..10 {
        let from = first + year * 365;
        let mut days = 0;
        took("a year, day by day", 500, &mut || {
            set.each_day(Day(from)..=Day(from + 364), |_, of| {
                days += i32::from(of.whole().get(Count::Keys) > 0)
            })
            .unwrap();
        });
        assert_eq!(days, 365);
    }
    took("all of it, day by day", 1000, &mut || {
        let (mut days, mut keys) = (0, 0);
        set.each_day(Day(0)..=Day::LAST, |_, of| {
            days += i32::from(!of.is_empty())
        })
        .unwrap();
        set.each_days_keys(Day(0)..=Day::LAST, |_, of| keys += of.len())
            .unwrap();
        assert_eq!((days, keys), (DAYS, DAYS as usize * 110));
    });
    let copies = crate::stats::copy::Copies(Folder::new(temp.0.join("copies")));
    took("a copy", 2000, &mut || {
        copies
            .make(&folder, crate::stats::copy::Why::Daily, 0, Day(1))
            .unwrap();
    });

    // A day that is as full from its first minute on, saved every 45 seconds, and the keys once an hour.
    let (before, today) = (written(), a_full_day(first + DAYS, &names, &mut number));
    let (began, mut longest) = (Instant::now(), Duration::ZERO);
    const SAVES: u64 = 24 * 3600 / 45;
    for n in 0..SAVES {
        let of_one = Instant::now();
        set.save(&today, n % 80 == 79, |m| m.saved = Some(n))
            .unwrap();
        longest = longest.max(of_one.elapsed());
    }
    copies
        .make(&folder, crate::stats::copy::Why::Daily, 0, Day(2))
        .unwrap();
    let many = written() - before;
    println!(
        "{SAVES} saves: {:.1} MB with a copy, {:?} each, {longest:?} the longest",
        many as f64 / 1e6,
        began.elapsed() / SAVES as u32
    );
    assert!(many < 200_000_000);
}
