//! From the start of the process to its window.

use std::panic::Location;
use std::rc::Rc;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use ft_plugin_guest::core::protocol::ToPlugin;
use ft_plugin_guest::{Host, Plugin, Remote};
use gpui::{
    point, px, size, App, AppContext as _, Application, Bounds, DisplayId, KeyBinding, QuitMode,
    TitlebarOptions, WindowBounds, WindowOptions,
};

use crate::diagnostics::{self, note, short, End, Event};
use crate::disk::Folder;
use crate::ending::Ending;
use crate::frame::{middle, place, Frame};
use crate::mail::Mail;
use crate::running::{self, Before};
use crate::settings::keeper::{Answer, Keeper};
use crate::settings::store::{self, State, Store};
use crate::settings::{Settings, ITEMS};
use crate::shell::{self, farewell, Letter, Shell, Start};
use crate::startup::{left, records};
use crate::stop::guard::{self, Ours};
use crate::system::{self, Instance, Look};
use crate::words;

/// What this folder has when it is this program's: `make_private` sets no rights on one it did not make.
const OWN: [&str; 5] = [
    "settings.json",
    "settings.previous.json",
    "window.json",
    "startup.json",
    "log",
];

/// The least that Windows has to be: 24H2 (SM-EDGE-101).
const BUILD: u32 = 26100;

/// The size of the window on the first start, and the least it may have (SM-EDGE-114).
const USUAL: (f32, f32) = (1040., 720.);
pub const LEAST: (f32, f32) = (640., 480.);

/// What the process was started for.
enum For {
    Window,
    /// The person is about to remove the plug-in, and this is the way to answer.
    Removal(Remote),
}

/// Said once by the SDK's thread.
static STARTED: OnceLock<Mutex<Sender<For>>> = OnceLock::new();
/// FinalTools has the plug-in opened again.
static SHOWN: OnceLock<Mail<Letter>> = OnceLock::new();
static ENDING: OnceLock<Arc<Ending>> = OnceLock::new();

#[derive(Default)]
struct Guest {
    opened: bool,
}

impl Plugin for Guest {
    fn handle(&mut self, message: ToPlugin, _: &[u8], _: &mut Host) {
        if !matches!(message, ToPlugin::Open { .. }) {
            return;
        }
        // Opened again it is to come forward (SM-REQ-104).
        match std::mem::replace(&mut self.opened, true) {
            false => begin(For::Window),
            true => {
                if let Some(mail) = SHOWN.get() {
                    mail.send(Letter::Show);
                }
            }
        }
    }

    fn started(&mut self, _: &mut Host) {
        // The SDK's own hook writes the words of a panic to a file, and those may hold what no file of this program may
        // (SM-SAFE-11): so only the place is noted, and nothing runs before this is said.
        std::panic::set_hook(Box::new(|info| {
            let at = info
                .location()
                .map(|l: &Location<'static>| (short(l.file()), l.line()));
            let (file, line) = at.unwrap_or(("", 0));
            note(Event::Panic(file, line));
        }));
    }

    fn removing(&mut self, host: &mut Host) {
        begin(For::Removal(host.remote()));
    }

    fn quit(&mut self, _: &mut Host) {
        if let Some(ending) = ENDING.get() {
            ending.finish(End::Host);
        }
    }
}

fn begin(what: For) {
    if let Some(started) = STARTED.get() {
        let _ = started.lock().map(|s| s.send(what));
    }
}

/// The whole program, once `main` has said where libraries may come from.
pub fn run() {
    let (tx, rx) = channel();
    let _ = STARTED.set(Mutex::new(tx));
    // Before the SDK takes it.
    let host = guard::hear_host();
    std::thread::spawn(|| ft_plugin_guest::run::<Guest>());
    match rx.recv() {
        Ok(For::Window) => {}
        Ok(For::Removal(way)) => return say_farewell(way),
        Err(_) => return,
    }

    let build = system::build();
    if build < BUILD {
        return system::explain(
            &words::NAME.text(),
            &words::TOO_OLD.with(&[&build.to_string()]),
        );
    }
    if !system::is_x64() {
        return system::explain(&words::NAME.text(), &words::NOT_X64.text());
    }

    let Some((folder, shown_as)) = folder() else {
        return system::explain(&words::NAME.text(), &words::NO_PLACE.text());
    };
    let shown = match system::claim(&instance()) {
        Instance::First(shown) => shown,
        Instance::Told => return,
        Instance::NotTold => {
            return system::explain(&words::NAME.text(), &words::OPEN_ALREADY.text());
        }
    };
    let mail = Mail::default();
    let _ = SHOWN.set(mail.clone());
    let to = mail.clone();
    std::thread::spawn(move || shown.iter().for_each(|()| to.send(Letter::Show)));
    system::hear_of_the_end_first();

    // A folder that cannot be made is told of when something is to be kept in it.
    let _ = system::make_private(folder.path(), &OWN);
    let private = system::is_private(folder.path());
    store::sweep(&folder);
    records::originals(&folder).sweep();
    diagnostics::start(folder.inner(diagnostics::FOLDER));
    note(Event::Started);
    let before = running::look(&folder, system::runs);
    if before != Before::Well {
        note(Event::EndedBadlyBefore);
    }

    // The window waits a moment for the settings, so that it does not first come up in other colours, and no longer.
    let to = mail.clone();
    let of = folder.clone();
    let (tell, first) = first_apart(move |answer| to.send(Letter::Keeper(answer)));
    let keeper = Keeper::start(move || Store::open(of, &ITEMS, false), tell);
    let state = match first(Duration::from_secs(1)) {
        Some(Answer::State(state)) => state,
        _ => State::Busy,
    };
    if !matches!(state, State::Ready(_)) {
        let code = i32::from(matches!(state, State::Broken(_)));
        note(Event::SettingsNotRead(code));
    }

    let ending = Ending::new(
        folder.clone(),
        keeper,
        system::own_process(),
        system::host_process(),
    );
    let ending = Arc::new(ending);
    ending.mark();
    let _ = ENDING.set(ending.clone());
    let start = Start {
        settings: Settings::new(&ITEMS, state),
        ending,
        mail,
        before,
        look: Look::now(),
        elevated: is_elevated(),
        build,
        shown_as,
        private,
        ours: Arc::new(Ours::new(host)),
        frame: Frame::read(&folder),
    };
    let platform = gpui_platform_windows::WindowsPlatform::new(false);
    let platform = match platform {
        Ok(platform) => platform,
        Err(_) => {
            start.ending.finish(End::Window);
            return system::explain(&words::NAME.text(), &words::NO_WINDOW.text());
        }
    };
    Application::with_platform(Rc::new(platform))
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx| {
            bind(cx);
            open(start, cx);
        });
    // Windows ends the process itself as the person signs out, and by then this was done.
    if let Some(ending) = ENDING.get() {
        ending.finish(End::Window);
    }
}

/// Says what stays behind, and asks what is to become of the data. Nothing of what a start does otherwise is done here:
/// whoever thinks better of it finds all as it was. When there is no window, there is no answer either, and FinalTools
/// asks in its own words.
fn say_farewell(way: Remote) {
    let Some((folder, shown_as)) = folder() else {
        return;
    };
    let shown = match system::claim(&instance()) {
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
        to.send(farewell::Letter::Found(all));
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
    };
    Application::with_platform(Rc::new(platform))
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx| {
            bind(cx);
            farewell::open(start, cx);
        });
}

/// The way for the answers of another thread, and one to wait for the first of them. If that takes too long it goes to
/// `rest` like all others: each comes to the one or the other.
fn first_apart<T: Send + 'static>(
    rest: impl Fn(T) + Send + 'static,
) -> (
    impl Fn(T) + Send + 'static,
    impl FnOnce(Duration) -> Option<T>,
) {
    let (tx, rx) = channel();
    let way = Arc::new(Mutex::new(Some(tx)));
    let own = way.clone();
    let tell = move |answer| {
        // Held until it is sent, so that whoever takes the way from here finds what was sent on it.
        let mut way = own.lock().unwrap_or_else(PoisonError::into_inner);
        match way.take() {
            Some(first) => drop(first.send(answer)),
            None => {
                drop(way);
                rest(answer);
            }
        }
    };
    let wait = move |limit| {
        rx.recv_timeout(limit).ok().or_else(|| {
            way.lock().unwrap_or_else(PoisonError::into_inner).take();
            rx.try_recv().ok()
        })
    };
    (tell, wait)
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
        KeyBinding::new("ctrl-f", shell::Find, None),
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

fn open(start: Start, cx: &mut App) {
    let screens = system::screens();
    let only: Vec<_> = screens.iter().map(|(_, s)| *s).collect();
    let before = start.frame.as_ref();
    let placed = before.and_then(|f| place(f.area, LEAST, &only));
    let usual = size(px(USUAL.0), px(USUAL.1));
    let (bounds, display) = match placed.or_else(|| middle(USUAL, LEAST, &only)) {
        Some((at, a)) => {
            let bounds = Bounds::new(point(px(a.x), px(a.y)), size(px(a.width), px(a.height)));
            (bounds, Some(DisplayId::new(screens[at].0)))
        }
        None => (Bounds::centered(None, usual, cx), None),
    };
    let maximized = placed.is_some() && before.is_some_and(|f| f.maximized);
    #[cfg(not(feature = "trial"))]
    let focus = true;
    #[cfg(feature = "trial")]
    let focus = !crate::trial::wants("behind");
    let options = WindowOptions {
        focus,
        window_bounds: Some(match maximized {
            true => WindowBounds::Maximized(bounds),
            false => WindowBounds::Windowed(bounds),
        }),
        display_id: display,
        titlebar: Some(TitlebarOptions {
            title: Some(shell::title(start.elevated)),
            ..Default::default()
        }),
        window_min_size: Some(size(px(LEAST.0), px(LEAST.1))),
        ..Default::default()
    };
    let ending = start.ending.clone();
    let opening = cx.open_window(options, |window, cx| {
        cx.new(|cx| Shell::new(start, window, cx))
    });
    cx.spawn(async move |cx| {
        if opening.await.is_err() {
            ending.finish(End::Window);
            system::explain(&words::NAME.text(), &words::NO_WINDOW.text());
            cx.update(|cx| cx.quit());
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_answer_is_never_lost_however_late_it_is() {
        for n in 0..2000 {
            let (to, rest) = channel();
            let (tell, first) = first_apart(move |n| to.send(n).unwrap());
            let answers = std::thread::spawn(move || {
                tell(n);
                tell(n + 1);
            });
            let first = first(Duration::from_micros(n % 50));
            answers.join().unwrap();
            let all: Vec<_> = first.into_iter().chain(rest.try_iter()).collect();
            assert_eq!(all, [n, n + 1]);
        }
    }
}
