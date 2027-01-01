//! One of what Windows starts, as it was read: what it is, how its switch is, and what stands in the way of using it here.

use std::collections::HashMap;
use std::sync::Arc;

use super::digest::Digest;
use super::link::{self, Link};
use super::switch::{Saved, Switch, Task};
use super::sys::{Names, Roots, Value, TEXT, TEXT_WITH_NAMES};
use super::{command, sys, Key, Origin, What};
use crate::metrics::outside::{Outside, LONG};
use crate::metrics::sys::device::Power;
use crate::metrics::sys::file::{self, NotRead, Place, Stamp, Unread};
use crate::metrics::sys::plug;
use crate::source::Lack;

/// The most of a file in the folder whose content is compared. What is longer cannot be switched here.
const MOST: u64 = 1 << 30;
/// Longer ones are above what Windows' documentation allows (SM-EDGE-703).
pub const DOCUMENTED: usize = 260;

/// How it is (SM-REQ-703).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum State {
    On,
    Off,
    Managed,
    Unsure,
    Unavailable(i32),
}

/// What is no command (SM-EDGE-704).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bad {
    NotText,
    Empty,
    NoName,
}

/// The file it starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Program {
    Known {
        /// As people write it.
        path: Outside,
        /// By the name of its device: None when there is no such drive.
        native: Option<Vec<u16>>,
    },
    /// It may be one of several, or only Windows could say.
    Unsure,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub key: Key,
    pub name: Outside,
    pub what: What,
    pub saved: Result<Saved, i32>,
    pub state: State,
    /// As it is written. None when it is no text, or the file itself was not read.
    pub command: Option<Outside>,
    pub bad: Option<Bad>,
    /// The shortcut says nothing that can be made out.
    pub is_damaged: bool,
    pub program: Program,
    /// It is passed over by a rule of an organization, whatever its switch says.
    pub is_passed: bool,
}

/// Why it cannot be switched here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Locked {
    /// It is there for every account (C9).
    Machine,
    /// Only Windows' settings do that (SM-REQ-727).
    Package,
    Bad,
    /// Nobody can say for sure which one would be switched.
    Name,
    /// Its switch cannot be made out.
    Unsure,
    Unavailable,
    /// Its content cannot be compared.
    NotRead(Option<Unread>),
}

impl Item {
    pub fn locked(&self) -> Option<Locked> {
        if self.key.origin.is_machine() {
            return Some(Locked::Machine);
        }
        self.locked_for_all()
    }

    /// The same for an administrator, who may also switch those that are there for every account.
    pub fn locked_for_all(&self) -> Option<Locked> {
        if self.key.origin == Origin::Tasks {
            return Some(Locked::Package);
        }
        if self.bad.is_some() {
            return Some(Locked::Bad);
        }
        // Windows looks for the switch up to the 0 only, or not at all.
        if self.key.name.contains(&0) {
            return Some(Locked::Name);
        }
        match self.state {
            State::On | State::Off => {}
            State::Unavailable(_) => return Some(Locked::Unavailable),
            State::Managed | State::Unsure => return Some(Locked::Unsure),
        }
        match &self.what {
            What::Value(..) | What::File(Ok(_)) => None,
            What::File(Err(NotRead::Left(why))) => Some(Locked::NotRead(Some(*why))),
            What::File(Err(NotRead::Lack(_))) | What::Unknown => Some(Locked::NotRead(None)),
        }
    }

    /// All of the command can be seen (SM-REQ-716).
    pub fn is_whole(&self) -> bool {
        self.command.as_ref().is_some_and(|c| !c.is_cut())
    }

    pub fn is_long(&self) -> bool {
        let long = self.command.as_ref().map_or(0, |c| c.kept().len());
        !self.key.origin.is_folder() && long > DOCUMENTED
    }
}

/// How the switch is, for one of that name.
fn state(name: &[u16], saved: &Result<Saved, i32>) -> State {
    match saved {
        Err(code) => State::Unavailable(*code),
        Ok(_) if name.contains(&0) => State::Unsure,
        Ok(saved) => match saved.switch() {
            Switch::On => State::On,
            Switch::Off => State::Off,
            Switch::Unsure => State::Unsure,
        },
    }
}

/// The units of a text, without the 0 at its end that Windows' own always have.
fn text(bytes: &[u8]) -> Vec<u16> {
    let units = bytes.as_chunks::<2>().0.iter();
    let mut out: Vec<u16> = units.map(|u| u16::from_le_bytes(*u)).collect();
    if out.last() == Some(&0) {
        out.pop();
    }
    out
}

/// What Windows reads of a command: what comes before the first 0.
fn until_end(written: &[u16]) -> &[u16] {
    written.split(|u| *u == 0).next().unwrap_or_default()
}

/// The program at that path.
pub fn known(path: Vec<u16>) -> Program {
    Program::Known {
        native: plug::native(&path),
        path: Outside::new(&path, LONG),
    }
}

/// Windows starts these with another program, for which some names and folders stand for others.
fn is_doubtful(of: Origin, written: &[u16], path: &[u16], names: &Names) -> bool {
    let units = |text: &str| -> Vec<u16> { text.encode_utf16().collect() };
    let small = |text: &[u16]| String::from_utf16_lossy(&sys::caseless(text)).to_lowercase();
    let system = small(
        &names
            .put_into(&units(r"%SystemRoot%\System32\"))
            .unwrap_or_default(),
    );
    let written = small(written);
    let is_named = ["%programfiles%", "%commonprogramfiles%"]
        .iter()
        .any(|n| written.contains(n));
    of == Origin::MachineRun32 && (is_named || small(path).starts_with(&system))
}

fn of_value(of: Origin, value: Value, saved: Result<Saved, i32>, names: &Names) -> Item {
    let is_text = matches!(value.kind, TEXT | TEXT_WITH_NAMES);
    let written = value.bytes.as_deref().filter(|_| is_text).map(text);
    let is_empty = written
        .as_ref()
        .is_some_and(|w| until_end(w).iter().all(|u| matches!(u, 9 | 32)));
    let bad = if value.name.is_empty() {
        Some(Bad::NoName)
    } else if !is_text {
        Some(Bad::NotText)
    } else {
        is_empty.then_some(Bad::Empty)
    };
    let program = written
        .as_ref()
        .filter(|_| bad.is_none())
        .and_then(|written| {
            let path = command::program(&names.put_into(until_end(written))?)?;
            (!is_doubtful(of, written, &path, names)).then(|| known(path))
        });
    Item {
        name: Outside::new(&value.name, LONG),
        state: state(&value.name, &saved),
        what: value
            .bytes
            .map_or(What::Unknown, |b| What::Value(value.kind, b.into())),
        key: Key::new(of, &value.name),
        saved,
        command: written.map(|w| Outside::new(&w, LONG)),
        bad,
        is_damaged: false,
        program: program.unwrap_or(Program::Unsure),
        is_passed: false,
    }
}

/// What was read of one file in the folder.
#[derive(Clone, Debug)]
struct Seen {
    what: Result<[u8; 32], NotRead>,
    link: Option<Result<Link, link::Damaged>>,
}

/// Says whether a file on the volume of that device may be read now.
pub type Awake = Arc<dyn Fn(&str) -> Power + Send + Sync>;

/// The volume is one of this computer whose disk is at work, or why nothing there is read.
pub fn may_read(path: &[u16], awake: &Awake) -> Result<(), Unread> {
    match file::place(path) {
        Place::Network => Err(Unread::Network),
        Place::Other => Err(Unread::SleepUnknown),
        Place::Volume(volume) => match awake(&volume) {
            Power::On => Ok(()),
            Power::Asleep => Err(Unread::Asleep),
            Power::Unknown => Err(Unread::SleepUnknown),
        },
    }
}

/// `path` is in a folder that may be read.
fn see(path: &[u16], is_link: bool, seen: Option<&(Stamp, Seen)>) -> (Option<Stamp>, Seen) {
    let lacking = |why| Seen {
        what: Err(why),
        link: None,
    };
    let unknown = NotRead::Lack(Lack::Unknown);
    let file = match file::open(path) {
        Ok(file) => file,
        Err(why) => return (None, lacking(why)),
    };
    let stamp = file.stamp();
    if let Some((_, seen)) = seen.filter(|(of, _)| Some(*of) == stamp) {
        return (stamp, seen.clone());
    }
    let mut content = Vec::new();
    let read = Digest::new().and_then(|mut digest| {
        let most = if is_link { link::MOST } else { MOST };
        file.all(most, |part| {
            if is_link {
                content.extend_from_slice(part);
            }
            digest.add(part)
        })?;
        digest.end()
    });
    let seen = Seen {
        link: is_link.then(|| match read {
            Some(_) => link::read(&content, sys::letters),
            None => Err(link::Damaged),
        }),
        what: read.ok_or(unknown),
    };
    // It is read again the next time if that did not work, or somebody wrote to it meanwhile.
    let is_read = seen.what.is_ok();
    (stamp.filter(|s| is_read && file.stamp() == Some(*s)), seen)
}

fn is_link(name: &[u16]) -> bool {
    command::kind(name) == "lnk"
}

fn of_file(
    of: Origin,
    folder: &[u16],
    name: &[u16],
    seen: Seen,
    saved: Result<Saved, i32>,
    names: &Names,
) -> Item {
    let mut own = folder.to_vec();
    if own.last() != Some(&u16::from(b'\\')) {
        own.push(b'\\'.into());
    }
    own.extend(name);
    let (command, program) = match &seen.link {
        Some(Ok(link)) => {
            let target = link.target.as_ref().and_then(|t| names.put_into(t));
            let target = target.filter(|t| plug::is_whole(t));
            // Without a target the arguments alone are no command.
            let command = link.target.clone().map(|mut command| {
                if !link.arguments.is_empty() {
                    command.push(b' '.into());
                    command.extend(&link.arguments);
                }
                command
            });
            (command, target.map_or(Program::Unsure, known))
        }
        Some(Err(_)) => (None, Program::Unsure),
        // It could not be read, and is not what is started.
        None if is_link(name) => (None, Program::Unsure),
        // It leads to a page, and nobody says here with what that is shown.
        None if command::kind(name) == "url" => (Some(own), Program::Unsure),
        None => (Some(own.clone()), known(own)),
    };
    Item {
        key: Key::new(of, name),
        name: Outside::new(name, LONG),
        what: What::File(seen.what),
        state: state(name, &saved),
        saved,
        command: command.map(|c| Outside::new(&c, LONG)),
        bad: None,
        is_damaged: matches!(seen.link, Some(Err(_))) && seen.what.is_ok(),
        program,
        is_passed: false,
    }
}

/// Reads one place, and keeps what it knows of files that nobody has written to since.
pub struct Reader {
    pub of: Origin,
    seen: HashMap<Vec<u16>, (Stamp, Seen)>,
}

/// What is in one place, or why that was not read (SM-EDGE-709).
pub type Found = Result<Vec<Item>, Unread>;

impl Reader {
    pub fn new(of: Origin) -> Reader {
        Reader {
            of,
            seen: HashMap::new(),
        }
    }

    pub fn read(&mut self, roots: &Roots, awake: &Awake) -> Result<Found, Lack> {
        let names = Names::now();
        // None that is switched off is ever said to be on because its switch could not be read.
        let switches = roots.all_saved(self.of);
        let saved = |name: &[u16]| match &switches {
            Ok(all) => all.of(name),
            Err(code) => Err(*code),
        };
        if self.of.is_folder() {
            return self.files(roots, awake, &names, saved);
        }
        let passed = roots.passed();
        let is_passed = match self.of {
            Origin::UserRun => passed.user_run,
            _ => passed.machine_run,
        };
        let all = roots.values(self.of)?.into_iter().map(|value| Item {
            is_passed,
            ..{
                let saved = saved(&value.name);
                of_value(self.of, value, saved, &names)
            }
        });
        Ok(Ok(all.collect()))
    }

    fn files(
        &mut self,
        roots: &Roots,
        awake: &Awake,
        names: &Names,
        saved: impl Fn(&[u16]) -> Result<Saved, i32>,
    ) -> Result<Found, Lack> {
        let folder = roots.folder(self.of).ok_or(Lack::Unknown)?;
        let native = plug::native(folder).ok_or(Lack::Unknown)?;
        if let Err(why) = may_read(&native, awake) {
            return Ok(Err(why));
        }
        let own: Vec<u16> = "DESKTOP.INI".encode_utf16().collect();
        let mut all = match file::list(&native) {
            Ok(all) => all.unwrap_or_default(),
            Err(NotRead::Left(why)) => return Ok(Err(why)),
            Err(NotRead::Lack(lack)) => return Err(lack),
        };
        all.retain(|name| *sys::caseless(name) != *own);
        let mut before = std::mem::take(&mut self.seen);
        let mut out = Vec::new();
        for name in all {
            let path = inside(&native, &name);
            let (stamp, seen) = see(&path, is_link(&name), before.remove(&name).as_ref());
            // One that has gone since the list was made.
            if seen.what == Err(NotRead::Lack(Lack::NotProvided)) {
                continue;
            }
            if let Some(stamp) = stamp {
                self.seen.insert(name.clone(), (stamp, seen.clone()));
            }
            out.push(of_file(self.of, folder, &name, seen, saved(&name), names));
        }
        Ok(Ok(out))
    }
}

pub fn inside(folder: &[u16], name: &[u16]) -> Vec<u16> {
    [folder, &[b'\\'.into()], name].concat()
}

/// What it is at this moment, whatever was known before. None when it is not there; the reason when that cannot be told.
pub fn now(roots: &Roots, awake: &Awake, key: &Key) -> Result<Option<What>, NotRead> {
    if !key.origin.is_folder() {
        let of = roots
            .value(key)
            .map_err(|c| NotRead::Lack(sys::lack_by(c)))?;
        return Ok(of.map(|v| match v.bytes {
            Some(bytes) => What::Value(v.kind, bytes.into()),
            None => What::Unknown,
        }));
    }
    let unknown = NotRead::Lack(Lack::Unknown);
    let folder = roots
        .folder(key.origin)
        .and_then(plug::native)
        .ok_or(unknown)?;
    may_read(&folder, awake).map_err(NotRead::Left)?;
    match see(&inside(&folder, &key.name), is_link(&key.name), None)
        .1
        .what
    {
        Err(NotRead::Lack(Lack::NotProvided)) => Ok(None),
        what => Ok(Some(What::File(what))),
    }
}

/// How a task of a package is, which is told by other numbers.
pub fn of_task(
    key: Key,
    name: Outside,
    state: Task,
    program: Option<Vec<u16>>,
    is_passed: bool,
) -> Item {
    Item {
        name,
        what: What::Unknown,
        saved: Ok(Saved::None),
        state: match state {
            Task::On => State::On,
            Task::Off => State::Off,
            Task::Managed => State::Managed,
            Task::Unsure => State::Unsure,
        },
        command: None,
        bad: None,
        is_damaged: false,
        program: program.map_or(Program::Unsure, known),
        is_passed,
        key,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::super::switch::{off, ON};
    use super::*;
    use crate::disk::tests::Temp;

    fn units(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    fn bytes(text: &str) -> Vec<u8> {
        let units = units(text);
        units
            .iter()
            .chain([&0])
            .flat_map(|u| u.to_le_bytes())
            .collect()
    }

    pub fn awake() -> Awake {
        Arc::new(|_| Power::On)
    }

    fn read(of: Origin, roots: &Roots) -> Vec<Item> {
        let mut all = Reader::new(of).read(roots, &awake()).unwrap().unwrap();
        all.sort_by(|a, b| a.key.cmp(&b.key));
        all
    }

    fn shown(program: &Program) -> Option<String> {
        match program {
            Program::Known { path, .. } => Some(path.shown()),
            Program::Unsure => None,
        }
    }

    #[test]
    fn the_registry_is_listed_with_all_that_is_odd_in_it() {
        let temp = Temp::new();
        let roots = Roots::apart(&temp.0);
        let run = |name: &str| Key::new(Origin::UserRun, &units(name));
        let command = bytes(r#""%SystemRoot%\explorer.exe" /x"#);
        roots.plant(&run("a"), Some((TEXT, &command)));
        roots.plant(&run("b"), Some((4, &[1, 0, 0, 0])));
        roots.plant(&run("c"), Some((TEXT, &[0, 0])));
        roots.plant(&run("f"), Some((TEXT, &bytes("\0C:\\a.exe"))));
        let more = format!("C:\\b.exe\0{}", "x".repeat(40_000));
        roots.plant(&run("g"), Some((TEXT, &bytes(&more))));
        roots.plant(&run(""), Some((TEXT, &command)));
        roots.plant(&run("d\0e"), Some((TEXT, &command)));
        roots.plant(&run("e"), Some((TEXT, &bytes(r"C:\My App\a.exe"))));
        roots.turn(&run("a"), Some((3, &off(7))));
        roots.turn(&run("e"), Some((3, &[9])));
        let all = read(Origin::UserRun, &roots);
        let of = |name: &str| all.iter().find(|i| i.key == run(name)).unwrap();
        assert_eq!(all.len(), 8);
        assert_eq!(shown(&of("g").program).as_deref(), Some(r"C:\b.exe"));
        assert_eq!((of("a").state, of("a").locked()), (State::Off, None));
        let written = r#""%SystemRoot%\explorer.exe" /x"#;
        assert_eq!(of("a").command.as_ref().unwrap().shown(), written);
        let path = shown(&of("a").program).unwrap().to_lowercase();
        assert!(path.ends_with(r":\windows\explorer.exe"), "{path}");
        for (name, bad) in [
            ("b", Bad::NotText),
            ("c", Bad::Empty),
            ("f", Bad::Empty),
            ("", Bad::NoName),
        ] {
            assert_eq!(of(name).bad, Some(bad));
            assert_eq!(of(name).locked(), Some(Locked::Bad));
        }
        assert_eq!(of("d\0e").state, State::Unsure);
        assert_eq!(of("d\0e").locked(), Some(Locked::Name));
        assert_eq!(of("e").state, State::Unsure);
        assert_eq!(of("e").program, Program::Unsure);
    }

    #[test]
    fn a_folder_is_listed_and_each_file_is_the_one_it_was() {
        let temp = Temp::new();
        let roots = Roots::apart(&temp.0);
        let folder = temp.0.join("user");
        std::fs::write(folder.join("Desktop.ini"), "x").unwrap();
        std::fs::write(folder.join("run.cmd"), "one").unwrap();
        std::fs::write(folder.join("half.lnk"), "x").unwrap();
        let link = link::tests::to(r"\\server\share\a.exe", "--secret");
        std::fs::write(folder.join("a.lnk"), &link).unwrap();
        std::fs::create_dir(folder.join("more")).unwrap();
        let key = |name: &str| Key::new(Origin::UserFolder, &units(name));
        roots.turn(&key("run.cmd"), Some((3, &ON)));
        let mut reader = Reader::new(Origin::UserFolder);
        let mut read = || reader.read(&roots, &awake()).unwrap().unwrap();
        let all = read();
        assert_eq!(all.len(), 3);
        let of =
            |all: &[Item], name: &str| all.iter().find(|i| i.key == key(name)).unwrap().clone();
        let a = of(&all, "a.lnk");
        assert_eq!(shown(&a.program).as_deref(), Some(r"\\server\share\a.exe"));
        assert_eq!(a.command.unwrap().shown(), r"\\server\share\a.exe --secret");
        let half = of(&all, "half.lnk");
        assert!(half.is_damaged && half.locked().is_none());
        assert_eq!(half.program, Program::Unsure);
        let run = of(&all, "run.cmd");
        assert!(shown(&run.program).unwrap().ends_with(r"\user\run.cmd"));
        assert_eq!(now(&roots, &awake(), &run.key), Ok(Some(run.what.clone())));

        assert_eq!(of(&read(), "run.cmd"), run);
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(folder.join("run.cmd"), "two").unwrap();
        let other = of(&read(), "run.cmd");
        assert_ne!(other.what, run.what);
        assert_eq!(now(&roots, &awake(), &run.key), Ok(Some(other.what)));
        std::fs::remove_file(folder.join("run.cmd")).unwrap();
        assert_eq!(now(&roots, &awake(), &run.key), Ok(None));
        assert_eq!(read().len(), 2);
    }

    #[test]
    fn a_shortcut_that_does_not_say_what_it_starts_is_not_said_to_start_anything() {
        let folder = units(r"C:\Startup");
        let of = |link: Option<Link>, what| {
            let link = link.map(Ok);
            let seen = Seen { what, link };
            let names = Names::of(&[]);
            let item = of_file(
                Origin::UserFolder,
                &folder,
                &units("a.lnk"),
                seen,
                Ok(Saved::None),
                &names,
            );
            (item.command, item.program)
        };
        let without = Link {
            target: None,
            arguments: units("--secret"),
        };
        let nothing = (None, Program::Unsure);
        assert_eq!(of(Some(without), Ok([0; 32])), nothing);
        assert_eq!(of(None, Err(NotRead::Lack(Lack::Denied))), nothing);
    }

    #[test]
    fn what_could_not_be_read_is_read_again() {
        let temp = Temp::new();
        let path = temp.0.join("a.lnk");
        std::fs::write(&path, "x").unwrap();
        let of = std::fs::File::options().write(true).open(&path).unwrap();
        // More than is read of one.
        of.set_len(link::MOST + 1).unwrap();
        let native = plug::native(&units(path.to_str().unwrap())).unwrap();
        let (stamp, seen) = see(&native, true, None);
        assert!(stamp.is_none() && seen.what.is_err());
    }

    #[test]
    fn nothing_is_read_from_a_disk_that_sleeps() {
        let temp = Temp::new();
        let roots = Roots::apart(&temp.0);
        let asleep: Awake = Arc::new(|_| Power::Asleep);
        let mut reader = Reader::new(Origin::UserFolder);
        assert_eq!(reader.read(&roots, &asleep), Ok(Err(Unread::Asleep)));
        let key = Key::new(Origin::UserFolder, &units("a"));
        let left = Err(NotRead::Left(Unread::Asleep));
        assert_eq!(now(&roots, &asleep, &key), left);
    }

    #[test]
    fn what_a_program_of_32_bits_would_find_elsewhere_is_not_said() {
        let names = Names::of(&[
            ("SystemRoot", r"C:\Windows"),
            ("ProgramFiles", r"C:\Program Files"),
        ]);
        let of = |origin, command: &str| {
            let value = Value {
                name: units("a"),
                kind: TEXT_WITH_NAMES,
                bytes: Some(bytes(command)),
            };
            shown(&of_value(origin, value, Ok(Saved::None), &names).program)
        };
        for command in [r#""%ProgramFiles%\a.exe""#, r"c:\windows\system32\a.exe"] {
            assert!(of(Origin::MachineRun, command).is_some());
            assert_eq!(of(Origin::MachineRun32, command), None);
        }
        let other = r"C:\a\b.exe";
        assert_eq!(of(Origin::MachineRun32, other).as_deref(), Some(other));
    }
}
