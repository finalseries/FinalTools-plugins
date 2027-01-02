//! The process that has the window, for as long as there is one. What it is started with comes from the other process, and
//! when that is gone this one ends as well. It writes where the window was, and nothing else of the person's.

use std::io::BufReader;
use std::path::Path;
use std::rc::Rc;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use gpui::{
    point, px, size, App, AppContext as _, Application, Bounds, DisplayId, QuitMode,
    TitlebarOptions, WindowBounds, WindowOptions,
};
use windows::Win32::System::Console::{STD_INPUT_HANDLE, STD_OUTPUT_HANDLE};

use super::{bind, folder, is_there, note_panics, why_not};
use crate::between::{read, write, ToWindow, Way};
use crate::diagnostics::{self, note, Event};
use crate::disk::Folder;
use crate::frame::{middle, place, Frame};
use crate::mail::Mail;
use crate::shell::{self, Letter, Shell, Start};
use crate::system::{self, Look};
use crate::words;

/// The size of the window on the first start, and the least it may have.
const USUAL: (f32, f32) = (960., 680.);
pub const LEAST: (f32, f32) = (640., 480.);

/// What is done once before the process ends, whoever ends it.
pub struct Leaving {
    folder: Folder,
    /// Where the window is, until that was kept.
    frame: Mutex<(Option<Frame>, bool)>,
}

impl Leaving {
    pub fn new(folder: Folder) -> Leaving {
        Leaving {
            folder,
            frame: Mutex::default(),
        }
    }

    pub fn is_at(&self, frame: Frame) {
        self.frame.lock().unwrap_or_else(PoisonError::into_inner).0 = Some(frame);
    }

    pub fn finish(&self) {
        let mut frame = self.frame.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(Err(e)) = frame.0.take().map(|f| f.write(&self.folder)) {
            note(Event::FrameNotSaved(e.raw_os_error().unwrap_or(-1)));
        }
        if !std::mem::replace(&mut frame.1, true) {
            note(Event::WindowEnded);
            diagnostics::finish(Duration::from_millis(200));
        }
    }
}

static LEAVING: OnceLock<Arc<Leaving>> = OnceLock::new();

fn leave() {
    if let Some(leaving) = LEAVING.get() {
        leaving.finish();
    }
}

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
                Some(what) => to.send(Letter::Resident(Box::new(what))),
            }
        }
        // The program ends, or the other process is gone: then nothing here is true any more.
        leave();
        std::process::exit(0);
    });
    let output = Mutex::new(output);
    let way = Way::new(move |what| {
        let mut to = output.lock().unwrap_or_else(PoisonError::into_inner);
        // When nobody hears it this process is ending, too.
        let _ = write(&mut *to, &what);
    });

    // Whoever starts it: before anything of the person's is so much as read (AS-EDGE-104).
    if let Some(why) = why_not() {
        return system::explain(&words::NAME.text(), &why);
    }
    let Some((folder, shown_as)) = folder() else {
        return;
    };
    // The other process has looked at it, but nobody knows here which one that is. Where there is none yet, it is made for this
    // account alone.
    let is_open_to_others = |path: &Path| is_there(path) && !system::is_private(path);
    if is_open_to_others(folder.path()) {
        return system::explain(&words::NAME.text(), &words::NOT_OWN.with(&[&shown_as]));
    }
    system::hear_of_the_end_first();
    let log = folder.inner(diagnostics::FOLDER);
    let private = !is_open_to_others(log.path());
    diagnostics::start(log);
    note(Event::WindowStarted);
    let leaving = Arc::new(Leaving::new(folder.clone()));
    let _ = LEAVING.set(leaving.clone());
    let start = Start {
        leaving,
        mail,
        look: Look::now(),
        build: system::build(),
        private,
        shown_as,
        frame: Frame::read(&folder),
        way,
        hello,
    };
    let platform = match gpui_platform_windows::WindowsPlatform::new(false) {
        Ok(platform) => platform,
        Err(_) => {
            leave();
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
    leave();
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
    let focus = !start.hello.behind;
    #[cfg(feature = "trial")]
    let focus = !start.hello.behind && !crate::trial::wants("behind");
    let options = WindowOptions {
        focus,
        window_bounds: Some(match maximized {
            true => WindowBounds::Maximized(bounds),
            false => WindowBounds::Windowed(bounds),
        }),
        display_id: display,
        titlebar: Some(TitlebarOptions {
            title: Some(words::NAME.text()),
            // The window has its own, with the pages in it.
            appears_transparent: true,
            ..Default::default()
        }),
        window_min_size: Some(size(px(LEAST.0), px(LEAST.1))),
        ..Default::default()
    };
    let opening = cx.open_window(options, move |window, cx| {
        cx.new(|cx| Shell::new(start, window, cx))
    });
    cx.spawn(async move |cx| {
        if opening.await.is_err() {
            leave();
            system::explain(&words::NAME.text(), &words::NO_WINDOW.text());
            cx.update(|cx| cx.quit());
        }
    })
    .detach();
}
