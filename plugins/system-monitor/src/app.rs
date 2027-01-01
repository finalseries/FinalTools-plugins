//! From the start of a process to what it is for. There are two of them, of the same program: the one FinalTools starts
//! ([`crate::resident`]), and the one that has the window ([`window`]).

mod window;

use std::panic::Location;
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use ft_plugin_guest::core::protocol::ToPlugin;
use ft_plugin_guest::{Host, Plugin, Remote};
use gpui::{App, Application, KeyBinding, QuitMode};

use crate::between::WINDOW;
use crate::diagnostics::{self, note, short, Event};
use crate::disk::Folder;
use crate::heat::ask::{self, Verb};
use crate::mail::Mail;
use crate::resident::{self, life, Way};
use crate::settings::store;
use crate::shell::{self, farewell};
use crate::startup::{left, records};
use crate::stop::guard;
use crate::system::{self, Instance, Look};
use crate::words;

pub use window::LEAST;

/// What this folder has when it is this program's: `make_private` sets no rights on one it did not make.
const OWN: [&str; 6] = [
    "settings.json",
    "settings.previous.json",
    "window.json",
    "startup.json",
    "history",
    "log",
];

/// The least that Windows has to be: 24H2 (SM-EDGE-101).
const BUILD: u32 = 26100;

/// How long FinalTools may take to say that the plug-in is opened. After that it was started to stay in the background.
const OPENS: Duration = Duration::from_secs(1);
/// Of the two seconds FinalTools gives for the end.
const ENDS: Duration = Duration::from_millis(1700);

/// What the SDK's thread has to say before there is anybody it is for.
enum First {
    Started(Remote),
    Open,
    /// The person is about to remove the plug-in, and this is the way to answer.
    Removal(Remote),
}

struct Said {
    first: Sender<First>,
    way: Way,
    /// Nothing comes through it: it is closed when this process is done.
    ended: Mutex<Receiver<()>>,
}

static SAID: OnceLock<Said> = OnceLock::new();

#[derive(Default)]
struct Guest {
    opened: bool,
}

impl Guest {
    fn first(&self, what: First) {
        if let Some(said) = SAID.get() {
            let _ = said.first.send(what);
        }
    }

    fn says(&self, what: life::Event) {
        if let Some(said) = SAID.get() {
            said.way.send(what);
        }
    }
}

impl Plugin for Guest {
    fn handle(&mut self, message: ToPlugin, _: &[u8], _: &mut Host) {
        if !matches!(message, ToPlugin::Open { .. }) {
            return;
        }
        // The one that is there comes forward when it is opened again (SM-REQ-104).
        if !std::mem::replace(&mut self.opened, true) {
            self.first(First::Open);
        }
        self.says(life::Event::Open);
    }

    fn started(&mut self, host: &mut Host) {
        note_panics();
        lang::told(&host.language());
        self.first(First::Started(host.remote()));
    }

    fn removing(&mut self, host: &mut Host) {
        self.first(First::Removal(host.remote()));
    }

    fn stays(&mut self, on: bool, _: &mut Host) {
        self.says(life::Event::Stays(on));
    }

    fn language(&mut self, language: &str, _: &mut Host) {
        lang::told(language);
        self.says(life::Event::Language);
    }

    /// The process ends when this returns.
    fn quit(&mut self, _: &mut Host) {
        self.says(life::Event::Quit);
        if let Some(said) = SAID.get() {
            let _ = said.ended.lock().map(|e| e.recv_timeout(ENDS));
        }
    }
}

/// The SDK's own hook writes the words of a panic to a file, and those may hold what no file of this program may
/// (SM-SAFE-11): so only the place is noted, and nothing runs before this is said.
fn note_panics() {
    std::panic::set_hook(Box::new(|info| {
        let at = info
            .location()
            .map(|l: &Location<'static>| (short(l.file()), l.line()));
        let (file, line) = at.unwrap_or(("", 0));
        note(Event::Panic(file, line));
    }));
}

/// The whole program, once `main` has said where libraries may come from.
pub fn run() {
    #[cfg(feature = "trial")]
    while crate::trial::wants("waits") {
        std::thread::sleep(Duration::from_millis(10));
    }
    if std::env::args_os().nth(1).is_some_and(|a| a == WINDOW) {
        lang::inherit();
        return window::run();
    }
    let (first, said) = channel();
    let (way, events) = Way::new();
    // Closed when this function returns, however it does.
    let (_ends, ended) = channel();
    let _ = SAID.set(Said {
        first,
        way: way.clone(),
        ended: Mutex::new(ended),
    });
    // Before the SDK takes it.
    let host = guard::hear_host();
    std::thread::spawn(|| ft_plugin_guest::run::<Guest>());
    let Ok(First::Started(remote)) = said.recv() else {
        return;
    };
    // One that never stays is only started to be opened.
    let what = match remote.stays() {
        Some(true) => said.recv_timeout(OPENS),
        _ => said.recv().map_err(|_| RecvTimeoutError::Disconnected),
    };
    let mut is_kept = match what {
        Ok(First::Removal(way)) => return say_farewell(way),
        Ok(_) => false,
        Err(RecvTimeoutError::Timeout) => true,
        Err(RecvTimeoutError::Disconnected) => return,
    };
    let elevated = is_elevated();
    let place = folder();
    // Nobody waits for one that comes by itself, so it says nothing, and where it cannot stay it is not there (C6).
    let mut settings = life::Kept::default();
    if is_kept {
        let own = place.as_ref().filter(|_| !elevated && can_run());
        let read = own.and_then(|(folder, _)| kept(folder.clone()));
        match read {
            Some(read) => settings = read,
            // Unless it is opened just now.
            None => match said.recv_timeout(OPENS) {
                Ok(First::Open) => is_kept = false,
                Ok(First::Removal(way)) => return say_farewell(way),
                _ => return,
            },
        }
    }
    let explain = |why: &str| {
        if !is_kept {
            system::explain(&words::NAME.text(), why);
        }
    };
    if let Some(why) = why_not() {
        return explain(&why);
    }
    let Some((folder, _)) = place else {
        return explain(&words::NO_PLACE.text());
    };
    let shown = match system::claim(&instance(), !is_kept) {
        Instance::First(shown) => shown,
        Instance::Told => return,
        Instance::NotTold => return explain(&words::OPEN_ALREADY.text()),
    };
    let to = way.clone();
    std::thread::spawn(move || shown.iter().for_each(|()| to.send(life::Event::Again)));
    system::hear_of_the_end_first();

    // A folder that cannot be made is told of when something is to be kept in it.
    let _ = system::make_private(folder.path(), &OWN);
    store::sweep(&folder);
    records::originals(&folder).sweep();
    diagnostics::start(folder.inner(diagnostics::FOLDER));
    resident::run(resident::Start {
        remote,
        folder,
        elevated,
        host,
        way,
        events,
        stays: is_kept.then_some(settings),
    });
}

/// Why this computer is none for it.
fn why_not() -> Option<gpui::SharedString> {
    let build = system::build();
    if build < BUILD {
        return Some(words::TOO_OLD.with(&[&build.to_string()]));
    }
    (!system::is_x64()).then(|| words::NOT_X64.text())
}

fn can_run() -> bool {
    why_not().is_none()
}

/// What the settings say. None when they cannot be read, or not in time.
fn kept(folder: Folder) -> Option<life::Kept> {
    let (to, read) = channel();
    std::thread::spawn(move || to.send(resident::kept(folder)));
    read.recv_timeout(Duration::from_secs(5)).ok()?
}

/// Says what stays behind, and asks what is to become of the data. Nothing of what a start does otherwise is done here:
/// whoever thinks better of it finds all as it was. When there is no window, there is no answer either, and FinalTools
/// asks in its own words.
fn say_farewell(way: Remote) {
    let Some((folder, shown_as)) = folder() else {
        return;
    };
    let shown = match system::claim(&instance(), true) {
        Instance::First(shown) => shown,
        // FinalTools has it closed first; this is one of another FinalTools, or was opened a moment ago.
        Instance::Told | Instance::NotTold => {
            system::explain(&words::REMOVE_TITLE.text(), &words::REMOVE_OPEN.text());
            return way.removal(false);
        }
    };
    let mail: Mail<farewell::Letter> = Mail::default();
    let to = mail.clone();
    std::thread::spawn(move || shown.iter().for_each(|()| to.send(farewell::Letter::Show)));
    let (to, of) = (mail.clone(), folder.clone());
    std::thread::spawn(move || {
        #[cfg(not(feature = "trial"))]
        let roots = crate::startup::sys::Roots::of_windows();
        #[cfg(feature = "trial")]
        let roots = crate::trial::startup::roots(of.path());
        let all = left::read(&roots, &of, &left::awake_beside(&of));
        to.send(farewell::Letter::Found(
            all,
            crate::heat::client::is_in_place(),
        ));
    });
    let Ok(platform) = gpui_platform_windows::WindowsPlatform::new(false) else {
        return;
    };
    let start = farewell::Start {
        folder,
        shown_as,
        look: Look::now(),
        mail,
        answer: Box::new(move |go| way.removal(go)),
        cools: |owner| ask::have(Verb::Remove, owner),
    };
    Application::with_platform(Rc::new(platform))
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx| {
            bind(cx);
            farewell::open(start, cx);
        });
}

/// The folder of the program's data, and as people are told of it: without the account's name in it.
fn folder() -> Option<(Folder, String)> {
    #[cfg(feature = "trial")]
    if let Some(folder) = crate::trial::folder() {
        let shown_as = folder.path().display().to_string();
        return Some((folder, shown_as));
    }
    let path = system::local_data()?.join("SystemMonitor");
    Some((
        Folder::new(path),
        r"%LOCALAPPDATA%\SystemMonitor".to_owned(),
    ))
}

fn is_elevated() -> bool {
    #[cfg(feature = "trial")]
    if crate::trial::wants("administrator") {
        return true;
    }
    system::is_elevated()
}

fn instance() -> String {
    #[cfg(feature = "trial")]
    if let Some(name) = crate::trial::instance() {
        return name;
    }
    "FinalTools-SystemMonitor".to_owned()
}

pub fn bind(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("tab", shell::Next, None),
        KeyBinding::new("shift-tab", shell::Previous, None),
        KeyBinding::new("escape", shell::Dismiss, None),
        // Where a combination is chosen, that is one like any other.
        KeyBinding::new("ctrl-f", shell::Find, Some("!Choosing")),
        KeyBinding::new("pagedown", shell::PageDown, None),
        KeyBinding::new("pageup", shell::PageUp, None),
        // A field has its own of these.
        KeyBinding::new("down", shell::Down, Some("!Typing")),
        KeyBinding::new("up", shell::Up, Some("!Typing")),
        KeyBinding::new("home", shell::Home, Some("!Typing")),
        KeyBinding::new("end", shell::End, Some("!Typing")),
        KeyBinding::new("ctrl-c", shell::CopyThis, Some("!Typing")),
    ]);
}
