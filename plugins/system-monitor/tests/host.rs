//! The release program run by FinalTools' own host (`ft-plugin-run`): what is in it, what it loads, and one window from
//! its opening to the host's `quit`. It keeps its data where a person's is, in `%LOCALAPPDATA%\SystemMonitor`; a test may
//! not say otherwise to the program that is shipped. When there is such a folder it is a person's, and nothing is started.
#![cfg(windows)]

mod person;

use std::path::{Path, PathBuf};
use std::time::Duration;

use ft_plugin_run::host::{Action, Record};
use ft_plugin_run::{build, Run};
use person::{modules, pause, until, windows, Person, LONG, NETWORK};
use system_monitor::heat::client;
use system_monitor::{system, words};
use windows::Win32::UI::WindowsAndMessaging::WM_CLOSE;

fn open(exe: &Path) -> Person {
    Person::at(Run::open(exe, Record::Empty).0)
}

/// As the program was written, or as Windows writes texts.
fn has(program: &[u8], text: &str) -> bool {
    let wide: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    [text.as_bytes(), &wide]
        .iter()
        .any(|t| program.windows(t.len()).any(|w| w.eq_ignore_ascii_case(t)))
}

/// Its folder of data, which goes with the test.
struct Data(PathBuf);

impl Data {
    fn new() -> Data {
        let folder = system::local_data().unwrap().join("SystemMonitor");
        // Its first start would take away what tells the person that the last one ended badly.
        assert!(
            !folder.exists(),
            "{} is there: this test is for an account that has not used it",
            folder.display()
        );
        Data(folder)
    }

    fn marks(&self) -> usize {
        let all = std::fs::read_dir(&self.0).unwrap().flatten();
        all.filter(|f| f.file_name().to_string_lossy().starts_with("running-"))
            .count()
    }
}

impl Drop for Data {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// One test: there is one window of it on a computer.
#[test]
fn the_program_that_is_shipped() {
    let data = Data::new();
    // Where nothing can be built, as in a virtual machine, `SM_EXE` is the one that was.
    let exe = std::env::var_os("SM_EXE").map_or_else(|| build("system-monitor"), PathBuf::from);
    has_nothing_it_should_not(&exe);
    asks_before_it_goes(&exe, &data);
    let names = is_one_window(&exe, &data);
    loads_nothing_from_beside_it(&exe, &names);
}

fn has_nothing_it_should_not(exe: &Path) {
    let program = std::fs::read(exe).unwrap();
    for name in NETWORK {
        assert!(!has(&program, name), "{name}");
    }
    // What only a build for tests has (src/trial.rs).
    if std::env::var_os("FT_QUICK_HOST").is_none() {
        for wish in [
            "SYSTEM_MONITOR_TRIAL",
            "SYSTEM_MONITOR_DATA",
            "SYSTEM_MONITOR_STARTUP",
            "startup-refused",
            "page-fails",
            "text-200",
            "guard-critical",
            "end-ignored",
            "rights.txt",
            "icon-fails",
        ] {
            assert!(!has(&program, wish), "{wish}");
        }
    }
    // Never more rights than the one that starts it.
    assert!(has(&program, "level=\"asInvoker\""));
    assert!(!has(&program, "requireAdministrator") && !has(&program, "highestAvailable"));
}

/// SM-REQ-133: whoever closes the question does not have it removed, and it has left nothing.
fn asks_before_it_goes(exe: &Path, data: &Data) {
    let mut run = Run::start(exe, |_| ());
    run.tell(|h| h.removing());
    let mut person = Person::at(run);
    person.waits_for(&words::REMOVE_DATA.text(), LONG);
    person.waits_for(r"%LOCALAPPDATA%\SystemMonitor", LONG);
    person.post(WM_CLOSE, 0, 0);
    let is_answer = |a: &Action| matches!(a, Action::Removal { .. });
    let answer = person.run().wait(LONG, is_answer);
    assert_eq!(answer, Action::Removal { go: false });
    until("its end", LONG, || (!person.is_there()).then_some(()));
    assert!(!data.0.exists());
}

/// The names of the libraries it loads.
fn is_one_window(exe: &Path, data: &Data) -> Vec<String> {
    let person = open(exe);
    let (pid, resident) = (person.pid, person.resident);
    let old = data.marks();
    assert!(old >= 2, "one of each process");
    // Nobody has answered yet on this account. It is never agreed to here: that would change this computer.
    if client::is_possible() && !client::is_in_place() {
        person.answers(words::READER_ASK, words::READER_LATER);
    }
    // All it reads of this computer's network and of what guards it, it reads without a library for the network.
    person.presses(&words::OVERVIEW.text());
    // The first of that name is the window's own menu.
    person.presses_last(&words::SYS_SYSTEM.text());
    person.waits_for(&words::SYS_ANTIVIRUS.text(), LONG);
    person.presses(&words::SYS_PRIVATE.text());
    person.waits_for(&words::SYS_USER.text(), LONG);
    person.presses(&words::ABOUT.text());
    let rights = if system::is_elevated() {
        words::ADMINISTRATOR_WHY
    } else {
        words::RIGHTS_NORMAL
    };
    person.waits_for(&rights.text(), Duration::from_secs(5));

    // Opened again, by a host that knows nothing of the first: that one's window, and no other.
    let other = Run::open(exe, Record::Empty).0;
    pause(1000);
    assert!(windows(other.pid()).is_empty());
    assert_eq!(windows(pid), [person.window]);
    drop(other);

    let mut loaded = modules(pid);
    loaded.extend(modules(resident));
    let names: Vec<String> = loaded
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().to_lowercase())
        .collect();
    for name in NETWORK {
        assert!(!names.contains(&format!("{name}.dll")), "{name}: {names:?}");
    }
    let beside = exe.parent().unwrap();
    let own: Vec<_> = loaded.iter().filter(|p| p.starts_with(beside)).collect();
    assert_eq!(own.len(), 2, "the program itself, twice: {own:?}");

    person.quits();
    assert!(windows(pid).is_empty() && windows(resident).is_empty());
    // One that another process left stays for that one's next start.
    assert_eq!(data.marks(), old - 2);
    names
}

/// SM-EDGE-108: libraries of the system's names, where programs of the person's could put them.
fn loads_nothing_from_beside_it(exe: &Path, names: &[String]) {
    let built = Path::new(env!("CARGO_BIN_EXE_system-monitor-plugin"));
    let library = built.with_file_name("examples").join("planted.dll");
    assert!(
        library.exists(),
        "cargo build -p system-monitor --example planted"
    );
    let place = std::env::temp_dir().join(format!("system-monitor-planted-{}", std::process::id()));
    let app = place.join("app");
    let folders = [
        app.clone(),
        app.join("system-monitor.exe.local"),
        place.join("current"),
    ];
    for folder in &folders {
        std::fs::create_dir_all(folder).unwrap();
        for name in names
            .iter()
            .filter(|n| n.ends_with(".dll"))
            .map(String::as_str)
            .chain([
                "dbghelp.dll",
                "dnsapi.dll",
                "iphlpapi.dll",
                "propsys.dll",
                "version.dll",
                "winhttp.dll",
                "ws2_32.dll",
            ])
        {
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
    let exe_there = app.join("system-monitor.exe");
    std::fs::copy(exe, &exe_there).unwrap();
    let was = std::env::current_dir().unwrap();
    std::env::set_current_dir(&folders[2]).unwrap();
    let person = open(&exe_there);
    pause(1000);
    let found = marks();
    // It was answered the first time, and is not asked again.
    assert!(!person.finds(&words::READER_ASK.text()));
    person.quits();
    std::env::set_current_dir(was).unwrap();
    assert!(found.is_empty(), "{found:?}");

    // One that is loaded does leave its mark.
    person::load(&folders[2].join("version.dll"));
    until("a mark", Duration::from_secs(5), || {
        (marks().len() == 1).then_some(())
    });
    let _ = std::fs::remove_dir_all(&place);
}
