//! From the start of a process to what it is for. There are two of them, of the same program: the one FinalTools starts
//! ([`crate::resident`]), and the one that has the window ([`window`]).

pub mod window;

use std::panic::Location;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use ft_plugin_guest::core::protocol::ToPlugin;
use ft_plugin_guest::{Host, Plugin, Remote};
use gpui::{App, Application, KeyBinding, QuitMode, SharedString};

use crate::between::WINDOW;
use crate::diagnostics::{self, note, source, Event};
use crate::disk::Folder;
use crate::mail::Mail;
use crate::resident::{self, life, Way};
use crate::shell::{self, farewell};
use crate::stats::place;
use crate::store::{in_time, Kept};
use crate::system::{self, Instance, Look, Rights};
use crate::{frame, store, words};

pub use window::LEAST;

/// What this folder has when it is this program's: `make_private` sets no rights on one it did not make.
const OWN: [&str; 7] = [
    store::STATE,
    store::SETTINGS,
    store::RUN,
    frame::FILE,
    diagnostics::FOLDER,
    place::STATS,
    place::COPIES,
];

/// What [`system::claim`] knows the person's own one by.
pub const INSTANCE: &str = "FinalTools-ActivityStats";

/// The least that Windows has to be: 24H2 (AS-EDGE-101).
const BUILD: u32 = 26100;

/// How long FinalTools may take to say that the plug-in is opened. After that it was started to stay in the background.
const OPENS: Duration = Duration::from_secs(1);
/// Of the two seconds FinalTools gives for the end.
const ENDS: Duration = Duration::from_millis(1700);
/// How long the disk may take to say what was kept. After that it is as if that could not be read.
const READS: Duration = Duration::from_secs(5);

/// What the SDK's thread has to say before there is anybody it is for.
enum First {
    /// With the folder FinalTools has for the plug-in, which goes when that is removed.
    Started(Remote, PathBuf),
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
        // The one that is there comes forward when it is opened again (AS-REQ-105).
        if !std::mem::replace(&mut self.opened, true) {
            self.first(First::Open);
        }
        self.says(life::Event::Open);
    }

    fn started(&mut self, host: &mut Host) {
        note_panics();
        lang::told(&host.language());
        let own = host.data_dir().to_owned();
        self.first(First::Started(host.remote(), own));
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
/// (AS-REQ-127): so only the place is noted, and nothing runs before this is said.
fn note_panics() {
    std::panic::set_hook(Box::new(|info| {
        let at = info
            .location()
            .map(|l: &Location<'static>| (source(l.file()), l.line()));
        let (file, line) = at.unwrap_or_default();
        note(Event::Panic(file, line));
    }));
}

/// The whole program, once `main` has said where libraries may come from.
pub fn run() {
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
    std::thread::spawn(|| ft_plugin_guest::run::<Guest>());
    let Ok(First::Started(remote, own)) = said.recv() else {
        return;
    };
    // One that never stays is only started to be opened.
    let what = match remote.stays() {
        Some(true) => said.recv_timeout(OPENS),
        _ => said.recv().map_err(|_| RecvTimeoutError::Disconnected),
    };
    let mut is_installed = false;
    let mut is_kept = match what {
        Ok(First::Removal(way)) => return say_farewell(way),
        Ok(_) => false,
        Err(RecvTimeoutError::Timeout) => true,
        Err(RecvTimeoutError::Disconnected) => return,
    };
    let explain = |why: &str| system::explain(&words::NAME.text(), why);
    // Before anything of the person's is so much as read (AS-EDGE-104).
    if let Some(why) = why_not() {
        return explain(&why);
    }
    let login = login();
    let mark = own.join(store::INSTALLED);
    #[cfg(feature = "trial")]
    let mark = crate::trial::mark().unwrap_or(mark);
    let place = folder();
    // Nobody waits for one that comes by itself: where the person did not want that it goes again, and says nothing (C2).
    if is_kept {
        let read = place
            .as_ref()
            .and_then(|(folder, _)| kept(folder.clone(), mark.clone()));
        is_installed = read.as_ref().is_some_and(|kept| kept.installed);
        if !read.is_some_and(|kept| kept.starts_with_host(login.as_deref())) {
            // Unless it is opened just now.
            match said.recv_timeout(OPENS) {
                Ok(First::Open) => is_kept = false,
                Ok(First::Removal(way)) => return say_farewell(way),
                _ => return,
            }
        }
    }
    let Some((folder, shown_as)) = place else {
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

    // Only now: the one that was there before this one may have written until a moment ago.
    let kept = kept(folder.clone(), mark.clone()).unwrap_or_else(|| Kept::unread(is_installed));
    // Nothing is written where others may read it (C11). A folder that cannot be made is told of when something is to be kept
    // in it, and is made then, as this one is here.
    if system::make_private(folder.path(), &OWN).is_err() && is_there(folder.path()) {
        return explain(&words::NOT_OWN.with(&[&shown_as]));
    }
    folder.sweep(|name| store::is_own(name) || name == frame::FILE);
    diagnostics::start(folder.inner(diagnostics::FOLDER));
    resident::run(resident::Start {
        remote,
        folder,
        mark,
        kept,
        login,
        way,
        events,
        is_kept,
    });
}

/// Also where nobody can say.
fn is_there(path: &std::path::Path) -> bool {
    !matches!(std::fs::symlink_metadata(path), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
}

/// Why this is no place for it.
fn why_not() -> Option<SharedString> {
    match rights() {
        Rights::Usual => {}
        Rights::Other => return Some(words::ELEVATED.text()),
        Rights::Unknown => return Some(words::RIGHTS_UNKNOWN.text()),
    }
    let build = system::build();
    #[cfg(feature = "trial")]
    let build = match crate::trial::wants("old-windows") {
        true => 22631,
        false => build,
    };
    if build < BUILD {
        return Some(words::TOO_OLD.with(&[&build.to_string()]));
    }
    (!system::is_x64()).then(|| words::NOT_X64.text())
}

fn rights() -> Rights {
    #[cfg(feature = "trial")]
    if crate::trial::wants("administrator") {
        return Rights::Other;
    } else if crate::trial::wants("rights-unknown") {
        return Rights::Unknown;
    }
    system::rights()
}

fn login() -> Option<String> {
    #[cfg(feature = "trial")]
    if let Some(login) = crate::trial::text("login") {
        return Some(login);
    }
    system::login()
}

/// None when the disk does not say it in time.
fn kept(folder: Folder, mark: PathBuf) -> Option<Kept> {
    in_time(READS, move || Kept::read(&folder, &mark))
}

/// Asks what is to become of the data. Nothing of what a start does otherwise is done here: whoever thinks better of it finds
/// all as it was. When there is no window, there is no answer either, and FinalTools asks in its own words. So it is with other
/// rights than the usual ones, with which nothing of the person's is touched (C5): then it has been said that all of it stays.
fn say_farewell(way: Remote) {
    let Some((folder, shown_as)) = folder() else {
        return;
    };
    if rights() != Rights::Usual {
        let why = words::REMOVE_KEEPS.with(&[&shown_as]);
        return system::explain(&words::REMOVE_TITLE.text(), &why);
    }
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
    let Ok(platform) = gpui_platform_windows::WindowsPlatform::new(false) else {
        return;
    };
    let start = farewell::Start {
        folder,
        shown_as,
        look: Look::now(),
        mail,
        answer: Box::new(move |go| way.removal(go)),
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
    let path = system::local_data()?.join("ActivityStats");
    Some((
        Folder::new(path),
        r"%LOCALAPPDATA%\ActivityStats".to_owned(),
    ))
}

fn instance() -> String {
    #[cfg(feature = "trial")]
    if let Some(name) = crate::trial::instance() {
        return name;
    }
    INSTANCE.to_owned()
}

pub fn bind(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("tab", shell::Next, None),
        KeyBinding::new("shift-tab", shell::Previous, None),
        KeyBinding::new("escape", shell::Dismiss, None),
        KeyBinding::new("pagedown", shell::PageDown, None),
        KeyBinding::new("pageup", shell::PageUp, None),
        KeyBinding::new("down", shell::Down, None),
        KeyBinding::new("up", shell::Up, None),
        KeyBinding::new("home", shell::Home, None),
        KeyBinding::new("end", shell::End, None),
    ]);
}
