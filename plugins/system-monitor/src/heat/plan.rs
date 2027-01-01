//! In which order the driver and the service are put into place and taken away, and what is done when a step fails: whatever
//! was there before is there again. What is asked of Windows is in [`super::setup`]; here it is [`Hands`], so that the tests
//! can have any step fail without a computer that is changed.

use std::fs::{self, File};
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{ERROR_SHARING_VIOLATION, ERROR_SUCCESS_REBOOT_REQUIRED};
use windows::Win32::Storage::FileSystem::{DELETE, FILE_FLAG_DELETE_ON_CLOSE, FILE_GENERIC_WRITE};

use super::ask::Outcome;
use super::PROGRAM;

pub const PAWNIO_NAME: &str = "PawnIO_setup.exe";
/// How the name of one begins that is no longer used, but may still run.
const OLD: &str = "removed-";
const NEW: &str = "new.exe";
const BUSY: &str = "busy";
const REBOOT: i32 = ERROR_SUCCESS_REBOOT_REQUIRED.0 as i32;

/// Did not go. Why is of no use to anybody: what could not be done is what the person is told.
pub struct Failed;

impl<E: std::error::Error> From<E> for Failed {
    fn from(_: E) -> Failed {
        Failed
    }
}

type Done<T = ()> = Result<T, Failed>;

/// What is done to Windows.
pub trait Hands {
    fn has_service(&self) -> Done<bool>;
    /// Until its process is gone. Nothing when there is none.
    fn stop(&self) -> Done;
    fn delete(&self) -> Done;
    /// Anew, in the place of one that is there.
    fn create(&self, program: &Path) -> Done;
    /// Whether the driver is there, whoever brought it. What cannot be read is not the same as no.
    fn has_driver(&self) -> Done<bool>;
    /// Runs the driver's own setup to its end, and has the number it ends with.
    fn driver(&self, folder: &Path, what: &str) -> Done<i32>;
    /// Whether it is among the programs that Windows lists.
    fn is_listed(&self) -> Done<bool>;
    fn list(&self, program: &Path) -> Done;
    fn unlist(&self) -> Done;
    /// Whether the driver came with it: that is written down before it is.
    fn brought(&self) -> Done<bool>;
    fn set_brought(&self, is: bool) -> Done;
    /// Deleted when Windows starts the next time.
    fn later(&self, of: &Path);
}

/// Only one at a time, from the first look to the last step: the file is held as long as this is, and goes with it.
struct Alone {
    folder: PathBuf,
    file: Option<File>,
}

impl Alone {
    fn at(folder: &Path) -> Result<Alone, Outcome> {
        let since = Instant::now();
        loop {
            let mut options = File::options();
            options.create(true).write(true).share_mode(0);
            options.access_mode(FILE_GENERIC_WRITE.0 | DELETE.0);
            options.custom_flags(FILE_FLAG_DELETE_ON_CLOSE.0);
            let file = fs::create_dir_all(folder).and_then(|()| options.open(folder.join(BUSY)));
            match file {
                Ok(file) => {
                    return Ok(Alone {
                        folder: folder.to_owned(),
                        file: Some(file),
                    })
                }
                Err(e) if e.raw_os_error() == Some(ERROR_SHARING_VIOLATION.0 as i32) => {
                    return Err(Outcome::Busy)
                }
                // The one before is just taking its folder away.
                Err(_) if since.elapsed() < Duration::from_secs(1) => {
                    std::thread::sleep(Duration::from_millis(50));
                }
                Err(_) => return Err(Outcome::Files),
            }
        }
    }
}

impl Drop for Alone {
    fn drop(&mut self) {
        drop(self.file.take());
        // Only if nothing is in them, as all of these.
        let _ = fs::remove_dir(&self.folder);
        if let Some(all) = self.folder.parent() {
            let _ = fs::remove_dir(all);
        }
    }
}

/// `own` is the program that runs. Without `with_driver` one that is there is left as it is.
pub fn install(hands: &impl Hands, folder: &Path, own: &Path, with_driver: bool) -> Outcome {
    let _alone = match Alone::at(folder) {
        Ok(alone) => alone,
        Err(why) => return why,
    };
    let before = match Before::look(hands) {
        Ok(before) => before,
        Err(why) => return why,
    };
    let mut change = Change {
        hands,
        folder,
        own,
        program: folder.join(PROGRAM),
        old: folder.join(format!("{OLD}{}", std::process::id())),
        before,
        with_driver,
        has_file: false,
        has_moved: false,
        has_service: false,
        has_driver: false,
    };
    let done = change.make();
    match done {
        Ok(outcome) => {
            if change.has_moved && deleted(&change.old).is_err() {
                hands.later(&change.old);
            }
            outcome
        }
        Err(why) => {
            change.undo();
            why
        }
    }
}

#[derive(Clone, Copy)]
struct Before {
    service: bool,
    driver: bool,
    listed: bool,
    brought: bool,
}

impl Before {
    fn look(hands: &impl Hands) -> Result<Before, Outcome> {
        let unsure = |_: Failed| Outcome::Unsure;
        Ok(Before {
            service: hands.has_service().map_err(|_| Outcome::Service)?,
            driver: hands.has_driver().map_err(unsure)?,
            listed: hands.is_listed().map_err(unsure)?,
            brought: hands.brought().map_err(unsure)?,
        })
    }
}

/// What was changed so far.
struct Change<'a, H: Hands> {
    hands: &'a H,
    folder: &'a Path,
    own: &'a Path,
    program: PathBuf,
    old: PathBuf,
    before: Before,
    with_driver: bool,
    /// The new program is in the place of the one before, if there was one.
    has_file: bool,
    /// The one before is called [`Change::old`].
    has_moved: bool,
    has_service: bool,
    has_driver: bool,
}

impl<H: Hands> Change<'_, H> {
    fn make(&mut self) -> Result<Outcome, Outcome> {
        let hands = self.hands;
        let files = |_: io::Error| Outcome::Files;
        // All that can fail for want of room or rights comes before anything is touched.
        let new = self.folder.join(NEW);
        copy(self.own, &new).map_err(files)?;
        let mut outcome = Outcome::Done;
        if self.with_driver && !self.before.driver {
            // First, so that it is known whose it is even if this ends in the middle.
            hands.set_brought(true).map_err(|_| Outcome::Files)?;
            self.has_driver = true;
            match hands.driver(self.folder, "-install") {
                Ok(0) => {}
                Ok(REBOOT) => outcome = Outcome::NeedsRestart,
                _ => return Err(Outcome::Driver),
            }
            if !hands.has_driver().unwrap_or(false) {
                return Err(Outcome::Driver);
            }
        }
        hands.stop().map_err(|_| Outcome::Service)?;
        match fs::rename(&self.program, &self.old) {
            Ok(()) => self.has_moved = true,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(files(e)),
        }
        fs::rename(&new, &self.program).map_err(files)?;
        self.has_file = true;
        // Also when it fails: the one before may be gone by then.
        self.has_service = true;
        hands.create(&self.program).map_err(|_| Outcome::Service)?;
        hands.list(&self.program).map_err(|_| Outcome::Files)?;
        Ok(outcome)
    }

    /// As well as it goes.
    fn undo(&mut self) {
        let (hands, before) = (self.hands, self.before);
        let _ = deleted(&self.folder.join(NEW));
        if self.has_service {
            let _ = hands.stop();
            if !before.service {
                let _ = hands.delete();
            }
        }
        // A driver that will not go again can still be removed in the list of programs, for which the program has to stay.
        let stays = self.has_driver && !self.takes_driver_back();
        if stays {
            if !self.has_file && !self.has_moved && !before.service {
                let _ = copy(self.own, &self.program);
            }
            let _ = hands.list(&self.program);
        }
        if self.has_moved {
            let _ = deleted(&self.program);
            let _ = fs::rename(&self.old, &self.program);
        } else if self.has_file && !stays {
            let _ = deleted(&self.program);
        }
        if self.has_service && before.service {
            let _ = hands.create(&self.program);
        }
        if !before.listed && !stays {
            let _ = hands.unlist();
        }
    }

    /// Whether the one that came just now is gone, and what is written of it is as before.
    fn takes_driver_back(&self) -> bool {
        let hands = self.hands;
        match hands.has_driver() {
            Ok(false) => {}
            Ok(true) => match hands.driver(self.folder, "-uninstall") {
                Ok(0 | REBOOT) => {}
                _ => return false,
            },
            Err(_) => return false,
        }
        hands.set_brought(self.before.brought).is_ok()
    }
}

pub fn remove(hands: &impl Hands, folder: &Path, own: &Path) -> Outcome {
    let _alone = match Alone::at(folder) {
        Ok(alone) => alone,
        Err(why) => return why,
    };
    match take_away(hands, folder, own) {
        Ok(outcome) | Err(outcome) => outcome,
    }
}

/// Only the driver, and only if it came with it.
pub fn remove_driver(hands: &impl Hands, folder: &Path) -> Outcome {
    let _alone = match Alone::at(folder) {
        Ok(alone) => alone,
        Err(why) => return why,
    };
    let done = Before::look(hands).and_then(|before| {
        // It holds the driver. Whoever listens has it begin again.
        hands.stop().map_err(|_| Outcome::Service)?;
        take_driver_away(hands, folder, before)
    });
    done.unwrap_or_else(|why| why)
}

fn take_driver_away(hands: &impl Hands, folder: &Path, before: Before) -> Result<Outcome, Outcome> {
    let mut outcome = Outcome::Done;
    if before.brought && before.driver {
        match hands.driver(folder, "-uninstall") {
            Ok(0) if !hands.has_driver().unwrap_or(true) => {}
            Ok(REBOOT) => outcome = Outcome::NeedsRestart,
            _ => return Err(Outcome::KeptDriver),
        }
    }
    if before.brought {
        // One that somebody else puts there from now on is not ours.
        hands.set_brought(false).map_err(|_| Outcome::Files)?;
    }
    Ok(outcome)
}

/// The entry in the list of programs goes last, so that whatever fails can be tried again from there.
fn take_away(hands: &impl Hands, folder: &Path, own: &Path) -> Result<Outcome, Outcome> {
    let before = Before::look(hands)?;
    let gone = hands.stop().and_then(|()| hands.delete());
    gone.map_err(|_| Outcome::Service)?;
    let outcome = take_driver_away(hands, folder, before)?;
    let files = |_: io::Error| Outcome::Files;
    let program = folder.join(PROGRAM);
    if own.starts_with(folder) {
        // It cannot delete itself: Windows does it when it starts the next time. Only under another name, or one that is put
        // there again before that would be deleted with it.
        let old = folder.join(format!("{OLD}{}", std::process::id()));
        match fs::rename(&program, &old) {
            Ok(()) => hands.later(&old),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(files(e)),
        }
        // Only if it is empty by then.
        hands.later(folder);
    } else {
        deleted(&program).map_err(files)?;
    }
    for name in [PAWNIO_NAME, NEW] {
        deleted(&folder.join(name)).map_err(files)?;
    }
    // Of earlier times, unless they still run.
    for old in fs::read_dir(folder).map_err(files)?.flatten() {
        if old.file_name().to_string_lossy().starts_with(OLD) {
            let _ = fs::remove_file(old.path());
        }
    }
    hands.unlist().map_err(|_| Outcome::Files)?;
    Ok(outcome)
}

/// What was running a moment ago, or is being looked at by a virus scanner, is free again soon. None there is as good.
fn deleted(file: &Path) -> io::Result<()> {
    let limit = match cfg!(test) {
        true => Duration::from_millis(50),
        false => Duration::from_secs(5),
    };
    let since = Instant::now();
    loop {
        match fs::remove_file(file) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(_) if since.elapsed() < limit => std::thread::sleep(Duration::from_millis(20)),
            done => return done,
        }
    }
}

/// Whoever could change it before it was opened could have changed it before the person was asked, too: from then on nobody
/// can.
fn copy(from: &Path, to: &Path) -> io::Result<()> {
    use windows::Win32::Storage::FileSystem::FILE_SHARE_READ;
    let mut options = File::options();
    let mut from = options
        .read(true)
        .share_mode(FILE_SHARE_READ.0)
        .open(from)?;
    let mut to = File::create(to)?;
    io::copy(&mut from, &mut to)?;
    to.sync_all()
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use super::*;
    use crate::disk::tests::Temp;

    #[derive(Clone, Debug, Default, PartialEq)]
    struct Is {
        service: bool,
        driver: bool,
        listed: bool,
        brought: bool,
    }

    /// A computer that is made up.
    #[derive(Default)]
    struct Made {
        is: RefCell<Is>,
        /// The steps that change something, in their order.
        steps: RefCell<Vec<&'static str>>,
        /// Which of them fails, counted from one.
        fails: Cell<usize>,
        /// The driver is in use, or its setup does nothing.
        driver_stays: Cell<bool>,
        is_unsure: Cell<bool>,
        reboots: Cell<bool>,
        later: RefCell<Vec<PathBuf>>,
    }

    impl Made {
        fn step(&self, name: &'static str) -> Done {
            let mut steps = self.steps.borrow_mut();
            steps.push(name);
            match steps.len() == self.fails.get() {
                true => Err(Failed),
                false => Ok(()),
            }
        }

        fn is(&self) -> Is {
            self.is.borrow().clone()
        }
    }

    impl Hands for Made {
        fn has_service(&self) -> Done<bool> {
            Ok(self.is.borrow().service)
        }
        fn stop(&self) -> Done {
            self.step("stop")
        }
        fn delete(&self) -> Done {
            self.step("delete")?;
            self.is.borrow_mut().service = false;
            Ok(())
        }
        fn create(&self, program: &Path) -> Done {
            assert!(program.exists(), "there is something to run");
            // The one before is gone first, as in truth.
            self.is.borrow_mut().service = false;
            self.step("create")?;
            self.is.borrow_mut().service = true;
            Ok(())
        }
        fn has_driver(&self) -> Done<bool> {
            match self.is_unsure.get() {
                true => Err(Failed),
                false => Ok(self.is.borrow().driver),
            }
        }
        fn driver(&self, _: &Path, what: &str) -> Done<i32> {
            let puts = what == "-install";
            self.step(if puts { "driver" } else { "no driver" })?;
            if !puts && self.driver_stays.get() {
                return Ok(1);
            }
            self.is.borrow_mut().driver = puts;
            Ok(if self.reboots.get() { REBOOT } else { 0 })
        }
        fn is_listed(&self) -> Done<bool> {
            Ok(self.is.borrow().listed)
        }
        fn list(&self, _: &Path) -> Done {
            self.step("list")?;
            self.is.borrow_mut().listed = true;
            Ok(())
        }
        fn unlist(&self) -> Done {
            self.step("unlist")?;
            let mut is = self.is.borrow_mut();
            (is.listed, is.brought) = (false, false);
            Ok(())
        }
        fn brought(&self) -> Done<bool> {
            Ok(self.is.borrow().brought)
        }
        fn set_brought(&self, brought: bool) -> Done {
            self.step("brought")?;
            self.is.borrow_mut().brought = brought;
            Ok(())
        }
        fn later(&self, of: &Path) {
            self.later.borrow_mut().push(of.to_owned());
        }
    }

    struct Case {
        temp: Temp,
        made: Made,
    }

    impl Case {
        fn new() -> Case {
            let temp = Temp::new();
            fs::write(temp.0.join("own.exe"), "new").unwrap();
            Case {
                temp,
                made: Made::default(),
            }
        }

        /// It was put there by an earlier version, with the driver.
        fn with_one() -> Case {
            let case = Case::new();
            fs::write(case.own(), "old").unwrap();
            assert_eq!(case.install(), Outcome::Done);
            fs::write(case.own(), "new").unwrap();
            case.made.steps.borrow_mut().clear();
            case
        }

        fn own(&self) -> PathBuf {
            self.temp.0.join("own.exe")
        }

        fn folder(&self) -> PathBuf {
            self.temp.0.join("FinalTools").join("SystemMonitor")
        }

        fn install(&self) -> Outcome {
            install(&self.made, &self.folder(), &self.own(), true)
        }

        fn install_reader(&self) -> Outcome {
            install(&self.made, &self.folder(), &self.own(), false)
        }

        fn remove_driver(&self) -> Outcome {
            remove_driver(&self.made, &self.folder())
        }

        fn remove(&self) -> Outcome {
            remove(&self.made, &self.folder(), &self.own())
        }

        /// All that is in the folder, and what is in the program.
        fn files(&self) -> Vec<(String, String)> {
            let all = fs::read_dir(self.folder()).into_iter().flatten().flatten();
            let read = |f: fs::DirEntry| {
                let name = f.file_name().to_string_lossy().into_owned();
                (name, fs::read_to_string(f.path()).unwrap())
            };
            all.map(read).collect()
        }

        fn is_all_gone(&self) -> bool {
            !self.folder().parent().unwrap().exists() && self.made.is() == Is::default()
        }
    }

    const ALL: Is = Is {
        service: true,
        driver: true,
        listed: true,
        brought: true,
    };

    fn program(what: &str) -> Vec<(String, String)> {
        vec![(PROGRAM.to_owned(), what.to_owned())]
    }

    #[test]
    fn it_comes_and_goes_and_leaves_nothing() {
        let case = Case::new();
        assert_eq!(case.install(), Outcome::Done);
        assert_eq!((case.made.is(), case.files()), (ALL, program("new")));
        assert_eq!(case.remove(), Outcome::Done);
        assert!(case.is_all_gone());
        assert!(case.made.later.borrow().is_empty());
        // Where there is none that is no failure.
        assert_eq!(case.remove(), Outcome::Done);
        assert!(case.is_all_gone());
    }

    #[test]
    fn whichever_step_fails_all_is_as_it_was() {
        let count = |case: &Case| {
            assert_eq!(case.install(), Outcome::Done);
            case.made.steps.borrow().len()
        };
        let steps = count(&Case::new());
        assert!(steps >= 5);
        for n in 1..=steps {
            let case = Case::new();
            case.made.fails.set(n);
            assert!(!case.install().is_good(), "{n}");
            assert!(case.is_all_gone(), "{n}: {:?}", case.made.steps.borrow());
        }
        let steps = count(&Case::with_one());
        assert!(steps >= 3);
        for n in 1..=steps {
            let case = Case::with_one();
            case.made.fails.set(n);
            assert!(!case.install().is_good(), "{n}");
            let is = (case.made.is(), case.files());
            assert_eq!(is, (ALL, program("old")), "{n}");
        }
    }

    const ALONE: Is = Is {
        service: true,
        driver: false,
        listed: true,
        brought: false,
    };

    #[test]
    fn the_service_is_there_without_the_driver_and_after_it() {
        let case = Case::new();
        assert_eq!(case.install_reader(), Outcome::Done);
        assert_eq!((case.made.is(), case.files()), (ALONE, program("new")));
        assert_eq!(case.install(), Outcome::Done);
        assert_eq!(case.made.is(), ALL);
        // A new version of the service leaves the driver alone.
        assert_eq!(case.install_reader(), Outcome::Done);
        assert_eq!(case.made.is(), ALL);
        assert_eq!(case.remove_driver(), Outcome::Done);
        assert_eq!((case.made.is(), case.files()), (ALONE, program("new")));
        // There is none any more, and that is no failure.
        assert_eq!(case.remove_driver(), Outcome::Done);
        assert_eq!(case.remove(), Outcome::Done);
        assert!(case.is_all_gone());
    }

    #[test]
    fn a_driver_that_fails_leaves_the_service_that_was_there() {
        let steps = {
            let case = Case::new();
            case.install_reader();
            case.made.steps.borrow_mut().clear();
            assert_eq!(case.install(), Outcome::Done);
            let steps = case.made.steps.borrow().len();
            steps
        };
        for n in 1..=steps {
            let case = Case::new();
            case.install_reader();
            case.made.steps.borrow_mut().clear();
            case.made.fails.set(n);
            assert!(!case.install().is_good(), "{n}");
            assert_eq!(
                (case.made.is(), case.files()),
                (ALONE, program("new")),
                "{n}"
            );
        }
    }

    #[test]
    fn only_a_driver_that_came_with_it_goes_alone() {
        let case = Case::new();
        case.made.is.borrow_mut().driver = true;
        case.install_reader();
        assert_eq!(case.remove_driver(), Outcome::Done);
        assert!(case.made.is().driver);
        let case = Case::with_one();
        case.made.driver_stays.set(true);
        assert_eq!(case.remove_driver(), Outcome::KeptDriver);
        assert_eq!(case.made.is(), ALL);
    }

    /// The one that runs is held, as by another person's window: nothing of it is lost.
    #[test]
    fn one_that_cannot_be_replaced_stays() {
        let case = Case::with_one();
        let mut options = File::options();
        let held = options.read(true).share_mode(1);
        let held = held.open(case.folder().join(PROGRAM)).unwrap();
        assert_eq!(case.install(), Outcome::Files);
        drop(held);
        assert_eq!((case.made.is(), case.files()), (ALL, program("old")));
    }

    #[test]
    fn a_driver_of_somebody_else_stays() {
        let case = Case::new();
        case.made.is.borrow_mut().driver = true;
        assert_eq!(case.install(), Outcome::Done);
        assert!(!case.made.is().brought);
        assert_eq!(case.remove(), Outcome::Done);
        let only = Is {
            driver: true,
            ..Is::default()
        };
        assert_eq!(case.made.is(), only);
        let steps = case.made.steps.borrow();
        assert!(!steps.iter().any(|s| s.contains("driver")), "{steps:?}");
    }

    #[test]
    fn a_driver_that_will_not_go_can_be_removed_later() {
        let case = Case::with_one();
        case.made.driver_stays.set(true);
        assert_eq!(case.remove(), Outcome::KeptDriver);
        let is = Is {
            service: false,
            ..ALL
        };
        assert_eq!((case.made.is(), case.files()), (is, program("old")));
        case.made.driver_stays.set(false);
        assert_eq!(case.remove(), Outcome::Done);
        assert!(case.is_all_gone());
    }

    /// The same when it came with what then failed: there is still a program that can be asked to take it away.
    #[test]
    fn a_driver_that_came_for_nothing_and_stays_is_listed() {
        for step in ["stop", "create", "list"] {
            let case = Case::new();
            case.install();
            let n = case.made.steps.borrow().iter().position(|s| *s == step);
            let case = Case::new();
            case.made.driver_stays.set(true);
            case.made.fails.set(n.unwrap() + 1);
            assert!(!case.install().is_good());
            let is = case.made.is();
            assert!(
                is.driver && is.listed && is.brought && !is.service,
                "{step}"
            );
            assert!(case.folder().join(PROGRAM).exists(), "{step}");
        }
    }

    #[test]
    fn nothing_is_done_while_it_is_not_known_what_is_there() {
        for with_one in [false, true] {
            let case = if with_one {
                Case::with_one()
            } else {
                Case::new()
            };
            let (is, files) = (case.made.is(), case.files());
            case.made.is_unsure.set(true);
            assert_eq!(case.install(), Outcome::Unsure);
            assert_eq!(case.remove(), Outcome::Unsure);
            assert!(case.made.steps.borrow().is_empty());
            assert_eq!((case.made.is(), case.files()), (is, files));
        }
    }

    #[test]
    fn only_one_is_at_it() {
        let case = Case::with_one();
        let other = Alone::at(&case.folder()).ok().unwrap();
        assert_eq!(case.install(), Outcome::Busy);
        assert_eq!(case.remove(), Outcome::Busy);
        assert!(case.made.steps.borrow().is_empty());
        drop(other);
        assert_eq!(case.remove(), Outcome::Done);
        assert!(case.is_all_gone());
    }

    #[test]
    fn a_restart_is_told() {
        let case = Case::new();
        case.made.reboots.set(true);
        assert_eq!(case.install(), Outcome::NeedsRestart);
        assert_eq!(case.remove(), Outcome::NeedsRestart);
        assert!(case.is_all_gone());
    }

    /// From the list of programs it is the one in the folder that runs. Windows is never told to delete what has the name that
    /// the next one will have.
    #[test]
    fn it_cannot_delete_itself_but_gives_its_name_back() {
        let case = Case::with_one();
        let (folder, own) = (case.folder(), case.folder().join(PROGRAM));
        // It can be renamed while it runs, and not when somebody else holds it.
        let held = File::options().read(true).share_mode(1).open(&own).unwrap();
        assert_eq!(remove(&case.made, &folder, &own), Outcome::Files);
        assert!(case.made.later.borrow().iter().all(|f| *f != own));
        assert!(case.made.is().listed, "it can be tried again");
        drop(held);
        assert_eq!(remove(&case.made, &folder, &own), Outcome::Done);
        assert!(!own.exists());
        assert!(case.made.later.borrow().iter().all(|f| *f != own));
        assert_eq!(case.made.is(), Is::default());
    }
}
