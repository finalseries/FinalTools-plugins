//! A program that fails leaves a note (04-preferences' REQ-455). Each case runs this test program again as the one
//! that fails, since a hook and a filter are for the whole program.

use std::process::Command;

use super::*;

const HOW: &str = "FT_CRASH_HOW";
const WHERE: &str = "FT_CRASH_WHERE";

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ft-crash-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The notes there are, taken for good.
fn taken(dir: &Path) -> Vec<Crash> {
    let all = collect(dir);
    assert_eq!(all, collect(dir), "a note stays until it is forgotten");
    all.into_iter()
        .map(|n| {
            assert!(forget(dir, &n.name) && forget(dir, &n.name));
            n.crash
        })
        .collect()
}

/// While it holds, no note is settled, however slow or quick the computer is.
static HOLDS: AtomicBool = AtomicBool::new(false);

pub(super) fn held() {
    while HOLDS.load(Ordering::Acquire) {
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Of this kind, how many files there are.
fn count(dir: &Path, kind: &str) -> usize {
    found(&dir.join(FOLDER), kind).unwrap().len()
}

/// Nobody else can read it until this goes.
fn alone(path: &Path) -> File {
    OpenOptions::new().read(true).share_mode(0).open(path).unwrap()
}

fn until(what: &str, done: impl Fn() -> bool) {
    let from = Instant::now();
    while !done() {
        assert!(from.elapsed() < Duration::from_secs(60), "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn runs(how: &str, dir: &Path) -> Command {
    let mut run = Command::new(std::env::current_exe().unwrap());
    run.args(["crash::tests::the_one_that_fails", "--exact", "--nocapture"]).env(HOW, how).env(WHERE, dir);
    run
}

fn fails(how: &str, dir: &Path) -> bool {
    runs(how, dir).output().unwrap().status.success()
}

/// An exception as Windows raises it, which nobody handles.
fn access_violation() {
    const NONCONTINUABLE: u32 = 1;
    // SAFETY: it takes numbers alone, and does not come back.
    unsafe { windows::Win32::System::Diagnostics::Debug::RaiseException(0xC000_0005, NONCONTINUABLE, None) };
}

/// Not a case of its own: what the cases start.
#[test]
fn the_one_that_fails() {
    let (Ok(how), Ok(dir)) = (std::env::var(HOW), std::env::var(WHERE)) else { return };
    let dir = Path::new(&dir);
    if how == "dealt with, then fault" {
        // Another's, from before. It deals with what is not an access violation.
        unsafe extern "system" fn deals(info: *const EXCEPTION_POINTERS) -> i32 {
            // SAFETY: Windows hands it its own record.
            let code = unsafe { (*(*info).ExceptionRecord).ExceptionCode.0 as u32 };
            if code == 0xC000_0005 { 0 } else { -1 }
        }
        // SAFETY: the filter is a plain function that lives as long as the program.
        unsafe { SetUnhandledExceptionFilter(Some(deals)) };
    }
    install(dir, "9.8.7", [10, 0, 1, 2], Program::Main);
    HOLDS.store(how != "caught", Ordering::Release);
    let secret = String::from("secret-原文");
    // Of another thread than the main one, which is the one that installed.
    let caught = || std::thread::scope(|s| drop(s.spawn(|| panic!("{secret}")).join()));
    match how.as_str() {
        "caught" => {
            caught();
            caught();
            until("both settle", || collect(dir).len() == 2);
        }
        // Cleared before the note could settle: it does not come back when it does, which is before the next one does.
        "cleared" => {
            caught();
            assert!(clear(dir));
            caught();
            HOLDS.store(false, Ordering::Release);
            until("the second settles", || !collect(dir).is_empty());
            assert_eq!(taken(dir).len(), 1);
        }
        "caught, then fault" => {
            caught();
            access_violation();
        }
        // Again and again, and then it ends in one way or another.
        "many, then panic" | "many, then fault" | "many, then well" => {
            for _ in 0..130 {
                caught();
            }
            assert_eq!(count(dir, NOTE), 130, "any of them may be the last one");
            match how.as_str() {
                "many, then panic" => {
                    let _ = std::panic::catch_unwind(|| std::panic::panic_any(1));
                    std::process::exit(3);
                }
                "many, then fault" => access_violation(),
                _ => ends_well(),
            }
        }
        "many" => {
            for _ in 0..130 {
                caught();
            }
            HOLDS.store(false, Ordering::Release);
            until("those beyond the hundred go", || count(dir, NOTE) == 100 && collect(dir).len() == 100);
        }
        // What could not be noted takes no room from what can.
        "no room" => {
            std::fs::write(dir.join(FOLDER), "in the way").unwrap();
            let told = || std::thread::spawn(|| crate::util::guarded("a test", || -> u8 { panic!("another") })).join().unwrap();
            (0..130).for_each(|_| assert_eq!(told(), None));
            std::fs::remove_file(dir.join(FOLDER)).unwrap();
            told();
            assert_eq!(collect(dir).len(), 1);
        }
        // One is caught and told while the one before it did not settle, and that is what it ends with.
        "many, then one told" => {
            for _ in 0..130 {
                caught();
            }
            std::thread::spawn(|| crate::util::guarded("a test", || -> u8 { panic!("another") })).join().unwrap();
            assert_eq!(count(dir, NOTE), 131);
            std::process::exit(3);
        }
        // Before the note could settle.
        "well after all" => {
            caught();
            assert!(collect(dir).is_empty(), "it is still here");
            // One of an earlier run is not, though that one had the same number.
            let note = found(&dir.join(FOLDER), NOTE).unwrap().remove(0);
            let earlier = format!("5-{}-0-0-0.txt", std::process::id());
            std::fs::copy(&note, note.with_file_name(&earlier)).unwrap();
            assert!(collect(dir).iter().map(|n| &n.name).eq([&earlier]) && forget(dir, &earlier));
            ends_well();
        }
        "well before" => {
            let notes = NOTES.get().unwrap();
            let number = notes.next.fetch_add(1, Ordering::Relaxed);
            ends_well();
            let calls = vec![Place::offset("a.dll", 1); 4];
            assert!(write(notes, &crash(notes, Fault::Panic, Place::offset("a.dll", 1), calls), false, number).is_some());
        }
        "well, then fault" => {
            caught();
            ends_well();
            access_violation();
        }
        // Until whoever started it lets it go.
        "stays" => {
            caught();
            let _ = std::io::stdin().read(&mut [0]);
            std::process::exit(3);
        }
        "ended" => {
            caught();
            std::process::exit(3);
        }
        // The main thread's, and whoever caught it says so.
        "caught and told" => {
            for _ in 0..2 {
                assert_eq!(crate::util::guarded("a test", || -> u8 { panic!("{secret}") }), None);
            }
            assert!(collect(dir).iter().map(|n| n.crash.outcome).eq([Outcome::WentOn; 2]));
            // Another thread that says so is not waited for either.
            std::thread::spawn(|| crate::util::guarded("a test", || -> u8 { panic!("another") })).join().unwrap();
            assert_eq!(collect(dir).len(), 3);
        }
        // It takes longer to go than another thread's would wait.
        "slowly out" => {
            struct Slow;
            impl Drop for Slow {
                fn drop(&mut self) {
                    std::thread::sleep(SETTLES + Duration::from_millis(500));
                }
            }
            HOLDS.store(false, Ordering::Release);
            let _ = std::panic::catch_unwind(|| {
                let _slow = Slow;
                panic!("{secret}");
            });
            std::process::exit(3);
        }
        // Another thread fails and is over it while the main one is still on its way out.
        "both" | "many, then both" | "one within" | "many, then one within" | "thrown on within" => {
            for _ in 0..if how.contains("many") { 130 } else { 0 } {
                caught();
            }
            struct Last<F: Fn()>(F);
            impl<F: Fn()> Drop for Last<F> {
                fn drop(&mut self) {
                    (self.0)();
                }
            }
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let _last = Last(|| match how.as_str() {
                    "one within" | "many, then one within" => drop(crate::util::guarded("a test", || -> u8 { panic!("{secret}") })),
                    // No hook hears of it, so there is no note that it is about.
                    "thrown on within" => drop(crate::util::guarded("a test", || -> u8 { std::panic::resume_unwind(Box::new(1)) })),
                    _ => caught(),
                });
                std::panic::panic_any(1);
            }));
            std::process::exit(3);
        }
        // Somebody has the file open.
        "held" => {
            let _ = std::panic::catch_unwind(|| panic!("{secret}"));
            let open = alone(&found(&dir.join(FOLDER), NOTE).unwrap()[0]);
            super::caught(0);
            assert!(collect(dir).is_empty());
            drop(open);
            assert!(collect(dir).iter().map(|n| n.crash.outcome).eq([Outcome::WentOn]));
        }
        "abort" => {
            extern "system" fn stays(secret: &String) {
                panic!("{secret}");
            }
            stays(&secret);
        }
        // Another thread's, which takes longer to go than it is waited for.
        "abort slowly" => {
            HOLDS.store(false, Ordering::Release);
            extern "system" fn stays(dir: &PathBuf) {
                struct Slow<'a>(&'a Path);
                impl Drop for Slow<'_> {
                    fn drop(&mut self) {
                        // Another one there, which is caught, says nothing of the first.
                        assert_eq!(crate::util::guarded("a test", || -> u8 { panic!("another") }), None);
                        std::thread::sleep(SETTLES + Duration::from_millis(500));
                        // Whoever looks now takes nothing away.
                        let all = collect(self.0);
                        assert!(all.len() == 1 && forget(self.0, &all[0].name) && count(self.0, NOTE) == 1);
                    }
                }
                let _slow = Slow(dir);
                panic!("secret");
            }
            std::thread::scope(|s| drop(s.spawn(|| stays(&dir.into())).join()));
        }
        "fault" => {
            access_violation();
        }
        "dealt with, then fault" => {
            // SAFETY: it takes numbers alone.
            unsafe { windows::Win32::System::Diagnostics::Debug::RaiseException(0xE000_0001, 0, None) };
            assert!(!dir.join(FOLDER).exists(), "the program went on");
            access_violation();
        }
        _ => {}
    }
}

fn one(dir: &Path) -> Crash {
    let mut all = taken(dir);
    assert_eq!(all.len(), 1, "{all:?}");
    assert!(collect(dir).is_empty(), "a note is taken once");
    let c = all.remove(0);
    let text = c.encode();
    assert!(!text.contains("secret") && !text.contains('\\'), "{text}");
    assert_eq!((c.version.as_str(), c.program), ("9.8.7", Program::Main));
    assert!(c.windows[0] >= 10 && c.at > 1_700_000_000 && c.calls.len() > 3, "{text}");
    c
}

#[test]
fn a_failure_that_was_caught_went_on() {
    let dir = folder("caught");
    assert!(fails("caught", &dir));
    let all = taken(&dir);
    assert_eq!(all.len(), 2, "each time it comes: {all:?}");
    assert!(all.iter().all(|c| c.outcome == Outcome::WentOn && c.fault == Fault::Panic), "{all:?}");
    assert!(all[0].encode().contains("tests.rs:"));
}

#[test]
fn what_it_caught_just_before_it_ended_with_another_went_on() {
    for how in ["caught, then fault", "well, then fault"] {
        let dir = folder(how);
        assert!(!fails(how, &dir));
        let all: Vec<_> = taken(&dir).iter().map(|c| (c.fault == Fault::Panic, c.outcome)).collect();
        assert_eq!(all, [(true, Outcome::WentOn), (false, Outcome::Ended)], "{how}");
    }
}

/// Another program that still runs may go on after it, or end with it.
#[test]
fn what_a_program_that_still_runs_did_not_say_waits_until_it_ends() {
    let dir = folder("stays");
    let mut run = runs("stays", &dir).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap();
    until("its note", || found(&dir.join(FOLDER), NOTE).is_ok_and(|n| n.len() == 1));
    assert!(collect(&dir).is_empty() && count(&dir, RUN) == 1);
    drop(run.stdin.take());
    assert!(!run.wait().unwrap().success());
    assert_eq!(one(&dir).outcome, Outcome::Ended);
    assert_eq!(count(&dir, RUN), 0, "nothing of it is left");
}

#[test]
fn one_that_fails_again_and_again_keeps_so_many_and_what_it_ends_with() {
    let ends = |how: &str| {
        let dir = folder(how);
        let well = fails(how, &dir);
        let (ended, on): (Vec<_>, Vec<_>) = taken(&dir).into_iter().partition(|c| c.outcome == Outcome::Ended);
        (well, on, ended)
    };
    for how in ["many", "many, then well"] {
        let (well, on, ended) = ends(how);
        assert!(well && on.len() == 100 && ended.is_empty(), "{how}: {} {ended:?}", on.len());
    }
    let (well, on, ended) = ends("no room");
    assert!(well && on.len() == 1 && ended.is_empty());
    let (well, on, ended) = ends("many, then fault");
    assert!(!well && on.len() == 100 && ended.len() == 1 && ended[0].fault == Fault::Exception(0xC000_0005), "{} {ended:?}", on.len());
    let (well, on, ended) = ends("many, then one told");
    assert!(!well && on.len() == 100 && ended.len() == 1 && ended[0].place == on[0].place, "{} {ended:?}", on.len());
    let (well, on, ended) = ends("many, then panic");
    assert!(!well && on.len() == 100 && on.iter().all(|c| c.place == on[0].place) && ended.len() == 1 && ended[0].place != on[0].place, "{} {ended:?}", on.len());
}

#[test]
fn those_of_one_second_come_as_they_were_written() {
    let dir = folder("order");
    std::fs::create_dir_all(dir.join("crashes")).unwrap();
    let names = ["100-7-0-9-7.txt", "100-7-0-10-0.txt", "200-7-0-1-9.txt"];
    for (n, name) in names.iter().enumerate().rev() {
        let at = 5;
        std::fs::write(dir.join("crashes").join(name), format!("ft-crash 1\nversion 1\nprogram main\nwindows 10.0.1.1\nat {at}\noutcome ended\nfault panic\nplace a.exe\ta.rs:{n}\n")).unwrap();
    }
    let all = collect(&dir);
    assert!(all.iter().map(|n| n.name.as_str()).eq(names) && all.iter().map(|n| n.turn).eq([(7, 9), (0, 10), (9, 1)]), "{all:?}");
}

#[test]
fn what_says_how_one_went_waits_until_that_one_can_be_read() {
    let dir = folder("unread");
    std::fs::create_dir_all(dir.join(FOLDER)).unwrap();
    let put = |name: &str| std::fs::write(dir.join(FOLDER).join(name), a_crash().encode()).unwrap();
    ["1-2-0-0-0.txt", "1-2-1-1-0.txt", "3-2-0-0-0.txt"].iter().for_each(|name| put(name));
    let held = alone(&dir.join(FOLDER).join("1-2-0-0-0.txt"));
    assert!(collect(&dir).iter().map(|n| n.name.as_str()).eq(["3-2-0-0-0.txt"]));
    drop(held);
    let how: Vec<_> = collect(&dir).into_iter().map(|n| (n.name, n.crash.outcome)).collect();
    assert_eq!(how, [("1-2-0-0-0.txt".into(), Outcome::WentOn), ("1-2-1-1-0.txt".into(), Outcome::Ended), ("3-2-0-0-0.txt".into(), Outcome::Ended)]);
}

#[test]
fn a_retry_skips_only_a_finished_run_whose_notes_were_all_taken() {
    let dir = folder("retry");
    let folder = dir.join(FOLDER);
    std::fs::create_dir(&folder).unwrap();
    let run = folder.join("1-2.run");
    let taken = [String::from("1-2-0-0-0.txt")];
    std::fs::write(&run, "ft-crash run 1\n0\n").unwrap();
    std::fs::write(folder.join(&taken[0]), a_crash().encode()).unwrap();
    let writer = OpenOptions::new().append(true).open(&run).unwrap();
    assert_eq!(collect_for_retry(&dir, &taken).len(), 1);
    drop(writer);
    assert!(collect_for_retry(&dir, &taken).is_empty());
    assert_eq!(collect(&dir).len(), 1);

    // Another of the same number is still a different note. Both are needed to judge the run.
    std::fs::write(folder.join("1-2-0-0-1.txt"), a_crash().encode()).unwrap();
    let held = alone(&folder.join(&taken[0]));
    assert!(collect_for_retry(&dir, &taken).is_empty());
    drop(held);
    let both = collect_for_retry(&dir, &taken);
    assert_eq!(both.len(), 2);
    assert!(both.iter().any(|n| n.name == "1-2-0-0-1.txt"));
    assert!(both.iter().all(|n| n.crash.outcome == Outcome::WentOn));
}

#[test]
fn a_retry_still_removes_empty_runs_and_notes_beyond_the_limit() {
    let dir = folder("retry-cleanup");
    let folder = dir.join(FOLDER);
    std::fs::create_dir(&folder).unwrap();
    let taken = [String::from("1-2-0-0-0.txt"), String::from("2-2-0-100-0.txt")];
    for name in &taken {
        std::fs::write(folder.join(name), a_crash().encode()).unwrap();
    }
    std::fs::write(folder.join("1-2.run"), "ft-crash run 1\n0\nbeyond 0\n").unwrap();
    let kept: String = (0..MOST).map(|n| format!("{n}\n")).collect();
    std::fs::write(folder.join("2-2.run"), format!("ft-crash run 1\n{kept}well 101\n")).unwrap();
    assert!(collect_for_retry(&dir, &taken).is_empty());
    assert_eq!(count(&dir, NOTE), 0);
    assert!(collect_for_retry(&dir, &taken).is_empty());
    assert_eq!(count(&dir, RUN), 0);
}

#[test]
fn one_beyond_the_most_is_not_taken_for_what_the_program_ended_with() {
    let dir = folder("beyond");
    std::fs::create_dir_all(dir.join(FOLDER)).unwrap();
    let put = |name: &str| std::fs::write(dir.join(FOLDER).join(name), a_crash().encode()).unwrap();
    ["1-2-0-3-0.txt", "1-2-1-5-0.txt", "1-2-0-100-0.txt"].iter().for_each(|name| put(name));
    std::fs::write(dir.join(FOLDER).join("1-2.run"), "ft-crash run 1\n3\nbeyond 100\n").unwrap();
    // It can be read, and not removed.
    let held = OpenOptions::new().read(true).share_mode(FILE_SHARE_READ.0).open(dir.join(FOLDER).join("1-2-0-100-0.txt")).unwrap();
    assert!(collect(&dir).is_empty());
    drop(held);
    let how: Vec<_> = collect(&dir).into_iter().map(|n| (n.name, n.crash.outcome)).collect();
    assert_eq!(how, [("1-2-0-3-0.txt".into(), Outcome::WentOn), ("1-2-1-5-0.txt".into(), Outcome::Ended)]);
    // A run that lives and could not remove one of these itself.
    put("1-2-0-101-0.txt");
    std::fs::write(dir.join(FOLDER).join("1-2.run"), "ft-crash run 1\n3\nbeyond 101\n").unwrap();
    let writes = OpenOptions::new().append(true).open(dir.join(FOLDER).join("1-2.run")).unwrap();
    assert!(collect(&dir).iter().map(|n| n.name.as_str()).eq(["1-2-0-3-0.txt"]) && !dir.join(FOLDER).join("1-2-0-101-0.txt").exists());
    drop(writes);
    // That nobody may write what the run said does not mean that it lives.
    let run = dir.join(FOLDER).join("1-2.run");
    let may = |not: bool| {
        let mut may = std::fs::metadata(&run).unwrap().permissions();
        may.set_readonly(not);
        std::fs::set_permissions(&run, may).unwrap();
    };
    may(true);
    assert_eq!(collect(&dir).len(), 2);
    may(false);
    // Two of one number are two, and one ends it at most.
    put("1-2-0-5-0.txt");
    let how: Vec<_> = collect(&dir).into_iter().map(|n| (n.name, n.crash.outcome)).collect();
    assert!(how.len() == 3 && how.iter().filter(|h| h.1 == Outcome::Ended).eq([&("1-2-1-5-0.txt".into(), Outcome::Ended)]), "{how:?}");
    // What a later version says there is for that one to read.
    for later in ["ft-crash run 2\n", "ft-crash run 10\n"] {
        std::fs::write(dir.join(FOLDER).join("1-2.run"), later).unwrap();
        assert!(collect(&dir).is_empty());
    }
    // That one needs all of them to judge them.
    let held = OpenOptions::new().read(true).share_mode(FILE_SHARE_READ.0).open(dir.join(FOLDER).join("1-2-0-5-0.txt")).unwrap();
    let there = count(&dir, NOTE);
    assert!(!clear(&dir) && count(&dir, NOTE) == there);
    drop(held);
    assert!(clear(&dir) && std::fs::read_dir(dir.join(FOLDER)).unwrap().count() == 0);
}

#[test]
fn what_could_not_be_cleared_is_still_what_it_was() {
    let dir = folder("half");
    std::fs::create_dir_all(dir.join(FOLDER)).unwrap();
    // Another thread's that did not settle, and the main one's, which the program ended with.
    ["1-2-0-0-0.txt", "1-2-1-1-0.txt"].iter().for_each(|name| std::fs::write(dir.join(FOLDER).join(name), a_crash().encode()).unwrap());
    std::fs::write(dir.join(FOLDER).join("1-2.run"), "ft-crash run 1\n").unwrap();
    let before = collect(&dir);
    let reads = |share: u32| OpenOptions::new().read(true).share_mode(share).open(dir.join(FOLDER).join("1-2-0-0-0.txt")).unwrap();
    // It can be read or not, and not be removed either way.
    for share in [0, FILE_SHARE_READ.0] {
        let held = reads(share);
        assert!(!clear(&dir));
        drop(held);
        assert_eq!(collect(&dir), before);
    }
    // Nothing is said of the others while one of them cannot be understood, not even after a half clearing.
    let broken = dir.join(FOLDER).join("1-2-1-1-0.txt");
    for text in [&b"ft-crash 2\nnew"[..], b"ft-crash 1\n\xff", b"ft-crash 1\nversion"] {
        std::fs::write(&broken, text).unwrap();
        let held = reads(FILE_SHARE_READ.0);
        assert!(collect(&dir).is_empty() && !clear(&dir) && broken.exists());
        drop(held);
    }
    // Nor is any removed while another can be read and not removed, or removed and not read.
    std::fs::write(dir.join(FOLDER).join("1-2-1-3-0.txt"), Crash { fault: Fault::Exception(5), ..a_crash() }.encode()).unwrap();
    for share in [FILE_SHARE_READ.0, FILE_SHARE_DELETE.0] {
        let held = reads(share);
        assert!(!clear(&dir) && count(&dir, NOTE) == 3, "{share}");
        drop(held);
    }
    let writes = OpenOptions::new().append(true).open(dir.join(FOLDER).join("1-2-0-0-0.txt")).unwrap();
    assert!(!clear(&dir) && count(&dir, NOTE) == 3);
    drop(writes);
    std::fs::remove_file(dir.join(FOLDER).join("1-2-1-3-0.txt")).unwrap();
    // The broken one, one that cannot be read now, and what the run ended with: that one stays for the second.
    std::fs::write(dir.join(FOLDER).join("1-2-1-2-0.txt"), a_crash().encode()).unwrap();
    let held = reads(0);
    assert!(!clear(&dir) && count(&dir, NOTE) == 3 && size(&dir) > 3 * 20);
    drop(held);
    assert!(clear(&dir) && std::fs::read_dir(dir.join(FOLDER)).unwrap().count() == 0 && size(&dir) == 0);
}

#[test]
fn what_a_run_said_is_read_unless_it_is_far_too_long() {
    let run = folder("long").join("1-2.run");
    let wanted = HashSet::from([5, 99_999, 200_000]);
    let is = |text: &str| {
        std::fs::write(&run, text).unwrap();
        said(&run, &wanted).unwrap()
    };
    let numbers: String = (0..100_000).map(|n| format!("{n}\n")).collect();
    assert_eq!(is(&format!("ft-crash run 1\n{numbers}well 7\n")), Some(Said { told: HashSet::from([5, 99_999]), well: 7, kept: 100_000, ..Said::default() }));
    assert_eq!(is(&format!("ft-crash run 1\n{}", "5\n".repeat(600_000))), None);
    assert_eq!(is(&format!("ft-crash run 1\n{}8\nwell 2\n", "5\n".repeat(100))), Some(Said { told: HashSet::from([5]), well: 2, kept: 2, ..Said::default() }), "said twice, it is one");
    assert_eq!(is("ft-crash run 1\n5\nwell 1"), None, "the end was cut off");
    assert_eq!(is("ft-crash run 1\nended 5\nended 6\n5\n"), Some(Said { told: HashSet::from([5]), ended: HashSet::from([5]), kept: 1, ..Said::default() }));
    std::fs::write(&run, b"ft-crash run 1\n\xff\nwell 1\n").unwrap();
    assert_eq!(said(&run, &wanted).unwrap(), None);
    for other in ["", "ft-crash run 1", "ft-crash run 2\n5\n", "ft-crash run 1\nwell 1x\n", "ft-crash run 1\n5x\n", "ft-crash run 1\nended\n", "ft-crash run 1\n\n", &format!("ft-crash run 1\n{}\n", "5".repeat(40))] {
        assert_eq!(is(other), None, "{other}");
    }
    std::fs::remove_file(&run).unwrap();
    assert_eq!(said(&run, &wanted).unwrap(), Some(Said::default()));
}

/// A thread has its number, and its note comes only after the program said that it ends well.
#[test]
fn an_end_that_was_said_before_the_first_note_counts_for_it() {
    let dir = folder("before");
    assert!(fails("well before", &dir));
    assert_eq!(one(&dir).outcome, Outcome::WentOn);
}

#[test]
fn what_was_cleared_stays_away() {
    let dir = folder("cleared");
    assert!(clear(&dir), "nothing there yet");
    assert!(fails("cleared", &dir));
    assert!(collect(&dir).is_empty());
    assert_eq!(std::fs::read_dir(dir.join("crashes")).unwrap().count(), 0);
    // A folder in a note's place is somebody else's. It says nothing of the others of its run.
    std::fs::create_dir(dir.join("crashes").join("1-2-0-3-0.txt")).unwrap();
    std::fs::write(dir.join("crashes").join("1-2-0-4-0.txt"), a_crash().encode()).unwrap();
    assert_eq!(collect(&dir).len(), 1);
    assert!(clear(&dir));
    assert_eq!(std::fs::read_dir(dir.join("crashes")).unwrap().count(), 1);
}

#[test]
fn a_program_that_ended_well_soon_after_went_on() {
    let dir = folder("well-after");
    assert!(fails("well after all", &dir));
    // Though somebody had the note open then, and still has, and it could not be cleared.
    let held = alone(&found(&dir.join(FOLDER), NOTE).unwrap()[0]);
    assert!(collect(&dir).is_empty() && !clear(&dir));
    drop(held);
    assert_eq!(one(&dir).outcome, Outcome::WentOn);
}

/// A program that comes with this one: where to and which version stand in its command line. What it had before still
/// runs, after the note.
#[test]
fn a_helper_notes_where_it_was_told() {
    if let Ok(how) = std::env::var("FT_CRASH_HELPER") {
        std::panic::set_hook(Box::new(|_| std::process::exit(7)));
        install_as_told(Program::Files);
        let quoted: Vec<String> = tells().iter().map(|w| format!(" \"{}\"", w.display())).collect();
        // Not by a panic: that is what the case is about.
        if quoted.len() != 4 || tells_line().display().to_string() != quoted.concat() || how != "panic" {
            std::process::exit(8);
        }
        panic!("secret-原文");
    }
    let dir = folder("helper 名");
    let me = std::env::current_exe().unwrap();
    // The test program takes what follows `--` as names of tests, of which only the first is one.
    let run = Command::new(me)
        .args(["crash::tests::a_helper_notes_where_it_was_told", "--exact", "--nocapture", "--", "--crash-notes"])
        .arg(dir.join("crashes"))
        .args(["9.8.7", "10.0.26300.4"])
        .env("FT_CRASH_HELPER", "panic")
        .output()
        .unwrap();
    assert_eq!(run.status.code(), Some(7), "{run:?}");
    let all = taken(&dir);
    assert_eq!(all.len(), 1);
    assert_eq!((all[0].program, all[0].outcome, all[0].version.as_str(), all[0].windows), (Program::Files, Outcome::Ended, "9.8.7", [10, 0, 26300, 4]));
}

#[test]
fn the_main_threads_own_went_on_once_it_is_said_to_be_caught_and_not_by_time() {
    let dir = folder("told");
    assert!(fails("caught and told", &dir));
    assert_eq!(taken(&dir).len(), 3);
    let dir = folder("held");
    assert!(fails("held", &dir));
    for how in ["both", "many, then both", "one within", "many, then one within", "thrown on within"] {
        let dir = folder(how);
        assert!(!fails(how, &dir));
        let all = collect(&dir);
        let ended: Vec<_> = all.iter().filter(|n| n.crash.outcome == Outcome::Ended).collect();
        assert!(ended.len() == 1 && numbers(Path::new(&ended[0].name)).unwrap()[2] == 1, "{how}: {ended:?}");
        assert_eq!(all.len(), match how { "thrown on within" => 1, how if how.contains("many") => 101, _ => 2 }, "{how}");
    }
    let dir = folder("slowly");
    assert!(!fails("slowly out", &dir));
    assert_eq!(one(&dir).outcome, Outcome::Ended);
}

#[test]
fn a_program_that_ended_with_it_says_so() {
    let dir = folder("ended");
    assert!(!fails("ended", &dir));
    assert_eq!(one(&dir).outcome, Outcome::Ended);
}

#[test]
fn a_panic_that_cannot_unwind_is_one_note() {
    for how in ["abort", "abort slowly"] {
        let dir = folder(how);
        assert!(!fails(how, &dir));
        let c = one(&dir);
        assert_eq!((c.outcome, c.fault), (Outcome::Ended, Fault::Panic), "{how}");
        assert!(c.encode().contains("tests.rs:"), "{c:?}");
    }
}

#[test]
fn an_exception_of_windows_is_noted_with_its_code() {
    for how in ["fault", "dealt with, then fault"] {
        let dir = folder(how);
        assert!(!fails(how, &dir));
        let c = one(&dir);
        assert_eq!((c.outcome, c.fault), (Outcome::Ended, Fault::Exception(0xC000_0005)));
    }
}

#[test]
fn a_program_that_ended_well_leaves_nothing_and_a_strangers_file_stays() {
    let dir = folder("well");
    assert!(fails("well", &dir));
    assert!(collect(&dir).is_empty());
    let notes = dir.join("crashes");
    std::fs::create_dir_all(&notes).unwrap();
    std::fs::write(notes.join("1-2-0-0-0.part"), "ft-crash 1\nver").unwrap();
    // Even one that is named as a note is.
    let strangers = ["2026-12-31-1.txt", "2026-12-31-2.txt", "2026-12-31-2.part", "2026-12-01-2.txt", "2026-12-31-1.part", "2026-12-31.txt", "2026-12-x.txt", "1-2.txt", "a.part", "todo.txt", "3-4.run", "1.run"];
    for name in strangers {
        std::fs::write(notes.join(name), if name.contains("1-2.") { "ft-crash 1\n" } else { "hello" }).unwrap();
    }
    // A note of another version is left for the version that knows it, until all are cleared.
    std::fs::write(notes.join("1-2-0-1-0.txt"), "ft-crash 2\nnew").unwrap();
    assert!(collect(&dir).is_empty());
    tidy(&dir);
    assert!(notes.join("1-2-0-1-0.txt").exists() && !notes.join("1-2-0-0-0.part").exists());
    assert!(clear(&dir));
    // Nothing outside the folder, and nothing that is no note, by whatever name.
    std::fs::write(dir.join("1-2-0-1-0.txt"), "ft-crash 1\n").unwrap();
    for name in [r"..\1-2-0-1-0.txt", "../1-2-0-1-0.txt", "2026-12-31.txt"] {
        assert!(forget(&dir, name));
    }
    assert!(dir.join("1-2-0-1-0.txt").exists());
    let mut left: Vec<_> = std::fs::read_dir(&notes).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    left.sort();
    let mut all = strangers.to_vec();
    all.sort();
    assert_eq!(left, all);
}

fn a_crash() -> Crash {
    Crash {
        version: "1.2.3".into(),
        program: Program::Main,
        windows: [10, 0, 1, 1],
        at: 1,
        outcome: Outcome::Ended,
        fault: Fault::Panic,
        place: Place::offset("a.dll", 1),
        calls: Vec::new(),
    }
}

#[test]
fn a_note_takes_no_other_files_place() {
    let dir = folder("put");
    let (path, part) = (dir.join("1-2-0-0-0.txt"), dir.join("1-2-0-0-0.part"));
    let crash = a_crash();
    for there in [&part, &path] {
        std::fs::write(there, "mine").unwrap();
        assert_eq!(put(&path, &crash.encode()).unwrap_err().kind(), ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read_to_string(there).unwrap(), "mine");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_file(there).unwrap();
    }
    put(&path, &crash.encode()).unwrap();
    assert!(read(&path).unwrap() == Some(crash.clone()) && !part.exists());
    // Beyond what Windows takes without more ado.
    let deep = dir.join("a".repeat(120)).join("b".repeat(120));
    std::fs::create_dir_all(&deep).unwrap();
    put(&deep.join("1-2-0-0-0.txt"), &crash.encode()).unwrap();
    assert_eq!(read(&deep.join("1-2-0-0-0.txt")).unwrap(), Some(crash));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A disk without room, as far as a file that may not be written is one.
#[test]
fn what_there_was_no_room_for_is_said_before_anything_later() {
    let path = folder("room").join("1-2.run");
    std::fs::write(&path, "ft-crash run 1\n").unwrap();
    let mut says = Says { file: Some(File::open(&path).unwrap()), waits: b"3\n".to_vec() };
    assert!(!says.written() && says.waits == b"3\n");
    says.waits.extend(b"4\n");
    says.file = Some(OpenOptions::new().append(true).open(&path).unwrap());
    assert!(says.written() && says.waits.is_empty());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "ft-crash run 1\n3\n4\n");
}

#[test]
fn only_the_core_library_reports_a_panic_twice() {
    for file in ["/rustc/0123/library/core/src/panicking.rs", r"C:\rust\library\core\src\panicking.rs"] {
        assert!(is_cores(file), "{file}");
    }
    for file in ["src/panicking.rs", "crates/a/src/panicking.rs", "core/src/panicking.rs", "panicking.rs", "library/core/src/my_panicking.rs"] {
        assert!(!is_cores(file), "{file}");
    }
}

#[test]
fn what_is_held_to_be_removed_cannot_be_kept_by_another() {
    let path = folder("held for removal").join("1-2-0-0-0.txt");
    std::fs::write(&path, a_crash().encode()).unwrap();
    let held = may_go(&path).unwrap();
    assert!(OpenOptions::new().read(true).share_mode(FILE_SHARE_READ.0).open(&path).is_err());
    assert!(remove_note(&path, Instant::now()).is_ok());
    drop(held);
    assert!(!path.exists() && may_go(&path).unwrap().is_none());
}

/// By the file that is open, not by a name another may have by then.
#[test]
fn an_open_file_gets_its_name_and_goes() {
    let dir = folder("by handle");
    let new = |name: &str| OpenOptions::new().write(true).access_mode((FILE_GENERIC_WRITE | DELETE).0).create_new(true).share_mode(0).open(dir.join(name)).unwrap();
    let whole = dir.canonicalize().unwrap();
    std::fs::write(dir.join("there"), "mine").unwrap();
    let file = new("a");
    assert!(rename(&file, &whole.join("there")).is_err() && dir.join("a").exists());
    rename(&file, &whole.join("b 名")).unwrap();
    // Another has the first name now.
    std::fs::write(dir.join("a"), "mine").unwrap();
    delete(&file).unwrap();
    drop(file);
    assert!(!dir.join("b 名").exists() && ["a", "there"].iter().all(|n| std::fs::read_to_string(dir.join(n)).unwrap() == "mine"));
}

#[test]
fn a_file_elsewhere_that_one_here_stands_for_stays() {
    let dir = folder("stands for");
    std::fs::create_dir_all(dir.join(FOLDER)).unwrap();
    let (elsewhere, link) = (dir.join("elsewhere"), dir.join(FOLDER).join("1-2-0-0-0.txt"));
    std::fs::write(&elsewhere, a_crash().encode()).unwrap();
    // Windows lets not everybody make one.
    if std::os::windows::fs::symlink_file(&elsewhere, &link).is_err() {
        return;
    }
    assert!(collect(&dir).is_empty() && clear(&dir) && removed(&link));
    assert!(elsewhere.exists() && link.is_symlink());
}

#[test]
fn one_that_somebody_may_write_does_not_go() {
    let path = folder("written").join("1-2-0-0-0.txt");
    std::fs::write(&path, a_crash().encode()).unwrap();
    let writes = OpenOptions::new().append(true).open(&path).unwrap();
    assert!(!removed(&path) && path.exists());
    drop(writes);
    assert!(removed(&path) && !path.exists());
}

#[test]
fn many_that_cannot_be_removed_take_no_longer_than_a_few() {
    let dir = folder("many held");
    std::fs::create_dir_all(dir.join(FOLDER)).unwrap();
    let held: Vec<_> = (0..100).map(|n| {
        let path = dir.join(FOLDER).join(format!("1-2-0-{n}-0.txt"));
        std::fs::write(&path, a_crash().encode()).unwrap();
        OpenOptions::new().read(true).share_mode(FILE_SHARE_READ.0).open(path).unwrap()
    }).collect();
    let from = Instant::now();
    assert!(!clear(&dir) && from.elapsed() < Duration::from_secs(10), "{:?}", from.elapsed());
    drop(held);
    assert!(clear(&dir));
}

/// Both say that the program ended with it: the exception comes last, whatever number it has.
#[test]
fn an_exception_goes_before_a_panic_that_ended_it() {
    let dir = folder("both ended");
    std::fs::create_dir_all(dir.join(FOLDER)).unwrap();
    std::fs::write(dir.join(FOLDER).join("1-2-1-0-0.txt"), a_crash().encode()).unwrap();
    std::fs::write(dir.join(FOLDER).join("1-2-0-1-0.txt"), Crash { fault: Fault::Exception(5), ..a_crash() }.encode()).unwrap();
    std::fs::write(dir.join(FOLDER).join("1-2.run"), "ft-crash run 1\nended 0\n").unwrap();
    assert!(collect(&dir).iter().map(|n| (n.turn.1, n.crash.outcome)).eq([(0, Outcome::WentOn), (1, Outcome::Ended)]));
}

/// A folder in the place of what the run said does not open, whoever asks.
#[test]
fn a_run_that_cannot_be_asked_counts_as_one_that_lives() {
    let dir = folder("asked");
    let run = dir.join(FOLDER).join("1-2.run");
    std::fs::create_dir_all(&run).unwrap();
    std::fs::write(dir.join(FOLDER).join("1-2-1-0-0.txt"), a_crash().encode()).unwrap();
    assert!(lives(&run) && collect(&dir).is_empty());
    std::fs::remove_dir(&run).unwrap();
    assert!(!lives(&run) && collect(&dir).len() == 1);
}

/// Whoever clears cannot take one away that is not whole yet, and says so.
#[test]
fn a_note_that_is_being_written_is_not_cleared() {
    let dir = folder("writing");
    std::fs::create_dir_all(dir.join(FOLDER)).unwrap();
    let writes = OpenOptions::new().write(true).create_new(true).share_mode(0).open(dir.join(FOLDER).join("1-2-0-0-0.part")).unwrap();
    assert!(!clear(&dir));
    drop(writes);
}

#[test]
fn a_path_that_was_cut_off_has_no_name() {
    let path: Vec<u16> = r"C:\secret\a.dll".encode_utf16().chain([0]).collect();
    assert_eq!(name_in(&path, path.len() - 1).as_deref(), Some("a.dll"));
    assert_eq!(name_in(&path[..8], 8), None);
    assert_eq!(name_in(&path, 0), None);
}
