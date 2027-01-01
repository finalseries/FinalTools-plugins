//! The process that has the window, for as long as there is one. What it is started with comes from the other process, and
//! when that is gone this one ends as well.

use std::io::BufReader;
use std::rc::Rc;
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use gpui::{
    point, px, size, App, AppContext as _, Application, Bounds, DisplayId, QuitMode,
    TitlebarOptions, WindowBounds, WindowOptions,
};
use windows::Win32::System::Console::{STD_INPUT_HANDLE, STD_OUTPUT_HANDLE};

use super::{bind, folder, is_elevated, note_panics};
use crate::between::{read, write, ToWindow, Way};
use crate::diagnostics::{self, note, End, Event};
use crate::ending::Ending;
use crate::frame::{middle, place, Frame};
use crate::history::shelf;
use crate::mail::Mail;
use crate::running::{self, Before};
use crate::settings::keeper::{Answer, Keeper};
use crate::settings::store::{State, Store};
use crate::settings::{Settings, ITEMS};
use crate::shell::{self, Letter, Shell, Start};
use crate::stop::guard::Ours;
use crate::system::{self, Look};
use crate::words;

/// The size of the window on the first start, and the least it may have (SM-EDGE-114).
const USUAL: (f32, f32) = (1040., 720.);
pub const LEAST: (f32, f32) = (640., 480.);

static ENDING: OnceLock<Arc<Ending>> = OnceLock::new();

pub fn run() {
    note_panics();
    let (Some(input), Some(output)) = (
        system::take_pipe(STD_INPUT_HANDLE),
        system::take_pipe(STD_OUTPUT_HANDLE),
    ) else {
        return;
    };
    let mut input = BufReader::new(input);
    let Some(ToWindow::Hello(hello)) = read(&mut input) else {
        return;
    };
    let mail: Mail<Letter> = Mail::default();
    let to = mail.clone();
    std::thread::spawn(move || {
        loop {
            match read(&mut input) {
                Some(ToWindow::Quit) | None => break,
                Some(what) => to.send(Letter::Resident(what)),
            }
        }
        // FinalTools ends it, or the other process is gone: nobody could open the window again.
        if let Some(ending) = ENDING.get() {
            ending.finish(End::Host);
        }
        std::process::exit(0);
    });
    let output = Mutex::new(output);
    let way = Way::new(move |what| {
        let mut to = output.lock().unwrap_or_else(PoisonError::into_inner);
        // When nobody hears it this process is ending, too.
        let _ = write(&mut *to, &what);
    });

    let Some((folder, shown_as)) = folder() else {
        return;
    };
    system::hear_of_the_end_first();
    let private = system::is_private(folder.path());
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
    let keeper = Keeper::start(
        move || {
            let has_history = shelf::is_there(&of);
            Store::open(of, &ITEMS, has_history)
        },
        tell,
    );
    let state = match first(Duration::from_secs(1)) {
        Some(Answer::State(state)) => state,
        _ => State::Busy,
    };
    if !matches!(state, State::Ready(_)) {
        let code = i32::from(matches!(state, State::Broken(_)));
        note(Event::SettingsNotRead(code));
    }

    let resident = system::host_process().map(|p| p.id);
    let ending = Ending::new(
        folder.clone(),
        keeper,
        system::own_process(),
        hello.host.or(hello.parent).and_then(system::process_of),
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
        build: system::build(),
        shown_as,
        private,
        ours: Arc::new(Ours::new(hello.host, hello.parent, resident)),
        frame: Frame::read(&folder),
        way,
        hello,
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
        .with_assets(shell::icons::Icons)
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
    let focus = !start.hello.minimized;
    #[cfg(feature = "trial")]
    let focus = !start.hello.minimized && !crate::trial::wants("behind");
    let options = WindowOptions {
        focus,
        window_bounds: Some(match maximized {
            true => WindowBounds::Maximized(bounds),
            false => WindowBounds::Windowed(bounds),
        }),
        display_id: display,
        titlebar: Some(TitlebarOptions {
            title: Some(shell::title(start.elevated)),
            // The window has its own, with the pages in it.
            appears_transparent: true,
            ..Default::default()
        }),
        window_min_size: Some(size(px(LEAST.0), px(LEAST.1))),
        ..Default::default()
    };
    let ending = start.ending.clone();
    let minimized = start.hello.minimized;
    let opening = cx.open_window(options, move |window, cx| {
        // GPUI has no way to open one like that. It goes there before anything is drawn in it.
        if let Some(own) = system::handle(window).filter(|_| minimized) {
            system::show_minimized(own);
        }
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
