//! The release program run by FinalTools' own host (`ft-plugin-run`): what is in it, what it loads, and one window from
//! its opening to the host's `quit`. It keeps its data where a person's is, in `%LOCALAPPDATA%\ActivityStats`; a test may
//! not say otherwise to the program that is shipped. When there is such a folder it is a person's, and nothing is started. What
//! goes afterwards is only what this test made, and only while no other one of the program is there.
//!
//! An administrator's programs, such as those of the computers of GitHub, are refused (AS-EDGE-104): there it is that which is
//! looked at, and the window only by tests/trial.rs on a person's computer.
#![cfg(windows)]

mod person;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::time::Duration;

use activity_stats::app::INSTANCE;
use activity_stats::disk::Folder;
use activity_stats::own_data;
use activity_stats::status::State;
use activity_stats::system::{self, Instance, Rights};
use activity_stats::words::{self, Word};
use ft_plugin_run::host::Action;
use ft_plugin_run::{build, Run};
use person::unseen::{answers, is_gone_in, kills, quits};
use person::{
    is_message_of, message_of, modules, new_folder, pause, until, window_processes, windows,
    Person, LONG, NETWORK,
};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};

/// Its folder of data, which goes with the test if that made it.
struct Data {
    folder: PathBuf,
    /// The one this test made. As long as it is held nothing else can come to be in its place.
    own: RefCell<Option<Folder>>,
}

impl Data {
    fn new() -> Data {
        let folder = system::local_data().unwrap().join("ActivityStats");
        let data = Data {
            folder,
            own: RefCell::default(),
        };
        assert!(
            !data.is_there(),
            "{} is there: this test is for an account that has not used it",
            data.folder.display()
        );
        data
    }

    fn is_there(&self) -> bool {
        self.folder.try_exists().unwrap()
    }

    /// Makes it, which only one can. From here on it is this test's.
    fn makes(&self) {
        std::fs::create_dir(&self.folder).unwrap();
        let held = Folder::new(&self.folder).held().unwrap();
        self.own.replace(Some(held.expect("it was just made")));
    }
}

impl Drop for Data {
    fn drop(&mut self) {
        let Some(own) = self.own.take() else {
            return;
        };
        // One that is there now may be the person's, started meanwhile. From here on no other starts: this process is the one
        // until it ends, and has what it was given for that as long as anything is removed.
        let claimed = (0..50).find_map(|n| {
            if n > 0 {
                pause(100);
            }
            match system::claim(INSTANCE, false) {
                Instance::First(shown) => Some(shown),
                _ => None,
            }
        });
        if claimed.is_some() {
            // All but the folder itself, as that is held. It goes then, if nothing is in it.
            let _ = own_data::delete(&own);
            drop(own);
            let gone = Folder::new(&self.folder).remove_empty();
            println!("the folder is gone: {gone:?}");
        } else {
            println!("{} stays: the program is there", self.folder.display());
        }
        drop(claimed);
    }
}

/// One test: there is one of it on a computer.
#[test]
fn the_program_that_is_shipped() {
    let data = Data::new();
    // Where nothing can be built, as in a virtual machine, `AS_EXE` is the one that was.
    let exe = std::env::var_os("AS_EXE").map_or_else(|| build("activity-stats"), PathBuf::from);
    has_nothing_it_should_not(&exe);
    let is_usual = system::rights() == Rights::Usual;
    asks_before_it_goes(&exe, &data, is_usual);
    let names = if is_usual {
        data.makes();
        is_one_window(&exe, &data)
    } else {
        is_refused(&exe, &data)
    };
    loads_nothing_from_beside_it(&exe, &names);
}

fn has_nothing_it_should_not(exe: &Path) {
    let program = std::fs::read(exe).unwrap();
    // As the program was written, and as Windows writes texts: with a zero behind each letter.
    let lower = |bytes: &[u8]| String::from_utf8_lossy(bytes).to_ascii_lowercase();
    let without_zeros: Vec<u8> = program.iter().copied().filter(|b| *b != 0).collect();
    let all = [lower(&program), lower(&without_zeros)];
    let has = |text: &str| {
        let text = text.to_ascii_lowercase();
        all.iter().any(|a| a.contains(&text))
    };
    assert!(has("TaskbarCreated"), "a text as Windows writes it");
    for name in NETWORK {
        assert!(!has(name), "{name}");
    }
    // What only a build for tests has (src/trial.rs).
    if std::env::var_os("FT_QUICK_HOST").is_none() {
        for wish in [
            "ACTIVITY_STATS_TRIAL",
            "ACTIVITY_STATS_DATA",
            "save-fails",
            "delete-fails",
            "page-fails",
            "rights-unknown",
            "old-windows",
            "text-200",
            "icon-fails",
            "icon-there",
            "copied.txt",
        ] {
            assert!(!has(wish), "{wish}");
        }
    }
    // Never more rights than the one that starts it.
    assert!(has("level=\"asInvoker\""));
    assert!(!has("requireAdministrator") && !has("highestAvailable"));
}

/// AS-REQ-134: whoever closes the question does not have it removed, and it has left nothing. An administrator is told that the
/// data stays, and FinalTools asks (C5).
fn asks_before_it_goes(exe: &Path, data: &Data, is_usual: bool) {
    let mut run = Run::start(exe, |_| ());
    run.tell(|h| h.removing());
    if !is_usual {
        is_told(&run, words::REMOVE_KEEPS);
        return assert!(!data.is_there());
    }
    let mut person = Person::at(run);
    person.waits_for(r"%LOCALAPPDATA%\ActivityStats", LONG);
    person.post(WM_CLOSE, 0, 0);
    let is_answer = |a: &Action| matches!(a, Action::Removal { .. });
    let answer = person.run().wait(LONG, is_answer);
    assert_eq!(answer, Action::Removal { go: false });
    until("its end", LONG, || (!person.is_there()).then_some(()));
    assert!(!data.is_there());
}

fn starts(exe: &Path) -> Run {
    let mut run = Run::start_with_stays(exe, false, |_| ());
    run.tell(|h| h.open(None));
    run
}

fn names_of(loaded: &[PathBuf]) -> Vec<String> {
    let name = |p: &PathBuf| p.file_name().unwrap().to_string_lossy().to_lowercase();
    let names: Vec<String> = loaded.iter().map(name).collect();
    for name in NETWORK {
        assert!(!names.contains(&format!("{name}.dll")), "{name}: {names:?}");
    }
    names
}

/// The names of the libraries it loads.
fn is_one_window(exe: &Path, data: &Data) -> Vec<String> {
    let mut person = Person::at(starts(exe));
    let (pid, resident) = (person.pid, person.resident);
    person.waits_for(&words::WELCOME.text(), LONG);
    person.presses(words::START);
    assert!(answers(person.run()), "FinalTools is asked to keep it");
    let state = words::of_state(State::Recording).text();
    person.waits_for(&words::STATE_IS.with(&[&state]), LONG);
    until("what was chosen", LONG, || {
        let kept = std::fs::read_to_string(data.folder.join("state.json")).ok()?;
        kept.contains("\"Recording\"").then_some(())
    });

    // Opened again, by a host that knows nothing of the first: that one's window, and no other.
    let mut other = Run::start_with_stays(exe, false, |_| ());
    let _ = other.offer(|h| h.open(None), LONG);
    is_gone_in(other.pid(), LONG);
    drop(other);
    assert_eq!(windows(resident), [person.window]);
    assert_eq!(window_processes(resident), [pid]);

    let mut loaded = modules(pid);
    loaded.extend(modules(resident));
    let names = names_of(&loaded);
    let beside = exe.parent().unwrap();
    let own: Vec<_> = loaded.iter().filter(|p| p.starts_with(beside)).collect();
    assert_eq!(own.len(), 2, "the program itself, twice: {own:?}");

    quits(person.run(), resident);
    is_gone_in(pid, Duration::from_secs(2));
    names
}

/// A message, which is closed. What was loaded meanwhile.
fn is_told(run: &Run, words: Word) -> Vec<PathBuf> {
    let pid = run.pid();
    let message = until("the message", LONG, || windows(pid).first().copied());
    let said = message_of(message);
    assert!(is_message_of(message, words), "{said}");
    let loaded = modules(pid);
    // SAFETY: a message without pointers.
    unsafe {
        PostMessageW(
            Some(message),
            WM_CLOSE,
            Default::default(),
            Default::default(),
        )
    }
    .unwrap();
    is_gone_in(pid, LONG);
    loaded
}

/// It says why, and has touched nothing when that is closed.
fn is_refused(exe: &Path, data: &Data) -> Vec<String> {
    let why = match system::rights() {
        Rights::Other => words::ELEVATED,
        _ => words::RIGHTS_UNKNOWN,
    };
    let loaded = is_told(&starts(exe), why);
    assert!(!data.is_there());
    names_of(&loaded)
}

/// Libraries of the system's names, where programs of the person's could put them.
fn loads_nothing_from_beside_it(exe: &Path, names: &[String]) {
    let built = Path::new(env!("CARGO_BIN_EXE_activity-stats-plugin"));
    let library = built.with_file_name("examples").join("planted.dll");
    assert!(
        library.exists(),
        "cargo build -p activity-stats --example planted"
    );
    let place = new_folder("planted");
    let app = place.join("app");
    let folders = [
        app.clone(),
        app.join("activity-stats.exe.local"),
        place.join("current"),
    ];
    for folder in &folders {
        std::fs::create_dir_all(folder).unwrap();
        let loaded = names.iter().filter(|n| n.ends_with(".dll"));
        for name in loaded.map(String::as_str).chain([
            "dbghelp.dll",
            "dnsapi.dll",
            "iphlpapi.dll",
            "propsys.dll",
            "version.dll",
            "winhttp.dll",
            "ws2_32.dll",
        ]) {
            std::fs::copy(&library, folder.join(name)).unwrap();
        }
    }
    let marks = || -> Vec<PathBuf> {
        let all = folders
            .iter()
            .flat_map(|f| std::fs::read_dir(f).unwrap().flatten());
        all.map(|f| f.path())
            .filter(|p| p.extension().is_some_and(|e| e == "mark"))
            .collect()
    };
    let exe_there = app.join("activity-stats.exe");
    std::fs::copy(exe, &exe_there).unwrap();
    let was = std::env::current_dir().unwrap();
    std::env::set_current_dir(&folders[2]).unwrap();
    let run = starts(&exe_there);
    let pid = run.pid();
    if system::rights() == Rights::Usual {
        let mut person = Person::at(run);
        pause(1000);
        quits(person.run(), pid);
    } else {
        until("the message", LONG, || windows(pid).first().copied());
        kills(pid);
    }
    is_gone_in(pid, LONG);
    std::env::set_current_dir(was).unwrap();
    let found = marks();
    assert!(found.is_empty(), "{found:?}");

    // One that is loaded does leave its mark.
    person::load(&folders[2].join("version.dll"));
    until("a mark", Duration::from_secs(5), || {
        (marks().len() == 1).then_some(())
    });
    let _ = std::fs::remove_dir_all(&place);
}
