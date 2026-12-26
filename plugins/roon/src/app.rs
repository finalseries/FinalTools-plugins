//! The program: what FinalTools asks of it, and its window. The process stays for the hotkeys; the window, and all that
//! draws it, is there from when the person opens it until they close it.

use std::cell::Cell;
use std::collections::VecDeque;
use std::future::poll_fn;
use std::rc::Rc;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex};
use std::task::{Poll, Waker};
use std::time::{Duration, Instant};

use ft_plugin_guest::Remote;
use gpui::prelude::*;
use gpui::{
    px, size, App, Application, AsyncApp, Bounds, Pixels, QuitMode, TitlebarOptions, WindowBounds,
    WindowHandle, WindowOptions, WindowingRequest,
};

use crate::window::{self, theme, Board};
use crate::{lock, win, Begin, Bell, Engine, Roon};

/// GPUI's thread for the screen's rhythm lets go of the graphics card after the window did, and nothing tells when. A
/// process that ends just then hangs in the driver, where Windows cannot end it either.
const LET_GO: Duration = Duration::from_millis(300);

/// What another thread asks of the one with the window.
pub enum Ask {
    /// The plug-in was chosen.
    Show(Arc<Mutex<Engine>>, Box<Begin>, bool),
    /// And this was typed after its keyword.
    Search(String),
    Theme(bool),
    /// There is something else to show.
    Changed,
    Closed,
    /// The process is about to end. The other end is dropped once nothing draws any more.
    End(Sender<()>),
}

/// The way from the other threads to that one.
#[derive(Default)]
struct Mail {
    letters: Mutex<(VecDeque<Ask>, Option<Waker>)>,
    came: Condvar,
}

static MAIL: Mail = Mail {
    letters: Mutex::new((VecDeque::new(), None)),
    came: Condvar::new(),
};

pub fn ask(letter: Ask) {
    let mut own = lock(&MAIL.letters);
    // The window looks at all there is each time.
    if matches!(letter, Ask::Changed) && own.0.iter().any(|l| matches!(l, Ask::Changed)) {
        return;
    }
    own.0.push_back(letter);
    if let Some(waker) = own.1.take() {
        waker.wake();
    }
    drop(own);
    MAIL.came.notify_one();
}

impl Mail {
    async fn next(&self) -> Ask {
        poll_fn(|cx| {
            let mut own = lock(&self.letters);
            match own.0.pop_front() {
                Some(letter) => Poll::Ready(letter),
                None => {
                    own.1 = Some(cx.waker().clone());
                    Poll::Pending
                }
            }
        })
        .await
    }

    /// The same before there is anything that could go on meanwhile.
    fn wait(&self) -> Ask {
        let mut own = lock(&self.letters);
        loop {
            match own.0.pop_front() {
                Some(letter) => return letter,
                None => {
                    let woken = self.came.wait(own);
                    own = woken.unwrap_or_else(std::sync::PoisonError::into_inner);
                }
            }
        }
    }
}

/// Runs the plug-in for FinalTools.
pub fn run() {
    std::thread::spawn(|| ft_plugin_guest::run::<Roon>());
    // What draws windows takes memory, also without one. Most days begin without.
    let first = loop {
        match MAIL.wait() {
            show @ Ask::Show(..) => break show,
            Ask::Theme(dark) => theme::set_dark(dark),
            _ => {}
        }
    };
    start(first, true);
}

/// Runs the window without FinalTools, for work on it, until it is closed.
pub fn run_alone(engine: Engine, begin: Begin, dark: bool, search: Option<String>) {
    if let Some(search) = search {
        ask(Ask::Search(search));
    }
    start(
        Ask::Show(Arc::new(Mutex::new(engine)), Box::new(begin), dark),
        false,
    );
}

fn start(first: Ask, stays: bool) {
    let platform = gpui_platform_windows::WindowsPlatform::new(false).expect("a screen");
    Application::with_platform(Rc::new(platform))
        .with_assets(window::icons::Icons)
        .with_quit_mode(match stays {
            true => QuitMode::Explicit,
            false => QuitMode::LastWindowClosed,
        })
        .run(move |cx| {
            cx.on_window_closed(|_, _| ask(Ask::Closed)).detach();
            cx.spawn(async move |cx| {
                let mut desk = Desk {
                    quiet: !stays,
                    ..Desk::default()
                };
                desk.answer(first, cx).await;
                loop {
                    let next = MAIL.next().await;
                    desk.answer(next, cx).await;
                }
            })
            .detach();
        });
}

#[derive(Default)]
struct Desk {
    /// Leaves the foreground to whoever has it.
    quiet: bool,
    window: Option<(WindowHandle<Board>, Arc<Mutex<Engine>>, Remote)>,
    /// Nothing that draws is there, since then.
    bare: Option<Instant>,
    /// Where the window was last.
    place: Rc<Cell<Option<Bounds<Pixels>>>>,
}

impl Desk {
    async fn answer(&mut self, ask: Ask, cx: &mut AsyncApp) {
        match ask {
            Ask::Show(engine, begin, dark) => {
                theme::set_dark(dark);
                match &self.window {
                    Some((window, ..)) => {
                        let _ = window.update(cx, |_, window, cx| {
                            dress(window);
                            window.activate_window();
                            cx.notify();
                        });
                    }
                    None => self.show(engine, *begin, cx).await,
                }
            }
            Ask::Search(text) => self.tell(cx, |b, window, cx| b.enter(&text, window, cx)),
            Ask::Theme(dark) => {
                theme::set_dark(dark);
                self.tell(cx, |_, window, cx| {
                    dress(window);
                    cx.notify();
                });
            }
            Ask::Changed => self.tell(cx, Board::changed),
            Ask::Closed => {
                let Some((_, engine, remote)) = self.window.take() else {
                    return;
                };
                lock(&engine).window_closed();
                // Until then FinalTools does not take a newer version of itself or of this.
                remote.close();
                self.strip(cx).await;
            }
            Ask::End(_done) => {
                if let Some((window, ..)) = self.window.take() {
                    let _ = window.update(cx, |_, window, _| window.remove_window());
                    self.strip(cx).await;
                }
                // The person may have closed it just now.
                let rest = self.bare.map(|at| LET_GO.saturating_sub(at.elapsed()));
                cx.background_executor().timer(rest.unwrap_or(LET_GO)).await;
            }
        }
    }

    /// Lets go of all that draws, once there is no window.
    async fn strip(&mut self, cx: &mut AsyncApp) {
        let bare = cx.update(|cx| cx.request_windowing(WindowingRequest::Headless));
        self.bare = bare.await.is_ok().then(Instant::now);
    }

    fn tell(
        &self,
        cx: &mut AsyncApp,
        what: impl FnOnce(&mut Board, &mut gpui::Window, &mut gpui::Context<Board>),
    ) {
        if let Some((window, ..)) = &self.window {
            let _ = window.update(cx, what);
        }
    }

    async fn show(&mut self, engine: Arc<Mutex<Engine>>, begin: Begin, cx: &mut AsyncApp) {
        if self.bare.take().is_some() {
            let all = WindowingRequest::Windowed(gpui::GraphicalEnvironment::detect());
            // Without it there is no window, which is told below.
            let _ = cx.update(|cx| cx.request_windowing(all)).await;
        }
        let remote = begin.remote.clone();
        let bell: Bell = Arc::new(|| self::ask(Ask::Changed));
        let running = lock(&engine).open(begin, bell.clone());
        let look = lock(&running.player).look();
        let (place, quiet) = (self.place.clone(), self.quiet);
        let window = cx.update(|cx| {
            let options = WindowOptions {
                focus: !quiet,
                ..options(look.small, place.get(), cx)
            };
            cx.open_window(options, move |window, cx| {
                dress(window);
                if look.front {
                    win::front(window, true);
                }
                cx.new(|cx| Board::new(running, bell, place, window, cx))
            })
        });
        match window.await {
            Ok(window) => {
                if !quiet {
                    let _ = window.update(cx, |_, window, _| window.activate_window());
                }
                self.window = Some((window, engine, remote));
            }
            Err(_) => {
                remote.notify(
                    "没能打开窗口，请再试一次",
                    ft_plugin_guest::core::protocol::Level::Warning,
                );
                lock(&engine).window_closed();
                remote.close();
                self.strip(cx).await;
            }
        }
    }
}

fn options(small: bool, place: Option<Bounds<Pixels>>, cx: &App) -> WindowOptions {
    let wide = if small { window::SMALL } else { window::WIDE };
    let mut bounds = Bounds::centered(None, size(px(wide), px(window::HIGH)), cx);
    // Where it was, if that is still on a screen.
    let seen = |place: &Bounds<Pixels>| {
        let displays = cx.displays();
        displays
            .iter()
            .any(|d| d.bounds().contains(&place.center()))
    };
    if let Some(place) = place.filter(seen) {
        bounds = place;
    }
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(window::SMALL), px(window::HIGH))),
        titlebar: Some(TitlebarOptions {
            title: Some("Roon 播放器".into()),
            appears_transparent: true,
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn dress(window: &gpui::Window) {
    win::dress(window, theme::dark());
}
