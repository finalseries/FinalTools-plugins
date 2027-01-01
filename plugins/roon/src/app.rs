//! The program: what FinalTools asks of it, and its window. The process stays for the hotkeys; the window, and all that
//! draws it, is there from when the person opens it until they close it. It is the panel in a FinalTools that has a place for it
//! there, and in one from before that, or when the person makes it small, a window like any other.

use std::cell::Cell;
use std::collections::VecDeque;
use std::future::poll_fn;
use std::rc::Rc;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex};
use std::task::{Poll, Waker};
use std::time::{Duration, Instant};

use ft_plugin_guest::core::ui::Event;
use ft_plugin_guest::Remote;
use gpui::prelude::*;
use gpui::{
    px, size, App, Application, AsyncApp, Bounds, Pixels, QuitMode, TitlebarOptions, WindowBounds,
    WindowHandle, WindowId, WindowOptions, WindowingRequest,
};
use lang::tr;
use own_window::hosted;

use crate::kept::Look;
use crate::player::Player;
use crate::rest::Rest;
use crate::window::{self, theme, Alone, Board, Place};
use crate::{lock, win, Begin, Bell, Engine, Roon, Running};

/// GPUI's thread for the screen's rhythm lets go of the graphics card after the window did, and nothing tells when. A
/// process that ends just then hangs in the driver, where Windows cannot end it either.
const LET_GO: Duration = Duration::from_millis(300);
/// The window that was in the panel is kept this long, hidden, so that it is there at once for whoever comes back.
const RESTS: Duration = Duration::from_secs(30);

/// What another thread asks of the one with the window.
pub enum Ask {
    /// The plug-in was chosen.
    Show(Arc<Mutex<Engine>>, Box<Begin>, bool),
    /// And this was typed after its keyword.
    Search(String),
    /// A key pressed in FinalTools over the panel.
    Key(Event),
    /// The panel was closed, by FinalTools or by the plug-in.
    Leave,
    /// It was closed for so many times, and not opened since.
    Rest(u64),
    /// Out of the panel into a small window.
    Small,
    Theme(bool),
    /// The interface is in another language.
    Language,
    /// There is something else to show.
    Changed,
    Closed(WindowId),
    /// The process is about to end. The other end is dropped once nothing draws any more.
    End(Sender<()>),
}

/// The way from the other threads to that one.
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
        if let show @ Ask::Show(..) = MAIL.wait() {
            break show;
        }
    };
    start(first, true);
}

/// Runs the window without FinalTools, for work on it, until it is closed.
pub fn run_alone(engine: Arc<Mutex<Engine>>, begin: Begin, dark: bool, search: Option<String>) {
    if let Some(search) = search {
        ask(Ask::Search(search));
    }
    start(Ask::Show(engine, Box::new(begin), dark), false);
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
            cx.on_window_closed(|_, id| ask(Ask::Closed(id))).detach();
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

/// The window in FinalTools' panel.
struct Stand {
    window: WindowHandle<Board>,
    player: Arc<Mutex<Player>>,
    /// FinalTools has it open. Closed, it stays for a while, since the person may be back in a moment.
    open: bool,
    /// How often it was closed.
    closed: u64,
}

#[derive(Default)]
struct Desk {
    /// Without a FinalTools, for work on the window: leaves the foreground to whoever has it.
    quiet: bool,
    /// The window of its own.
    window: Option<WindowHandle<Board>>,
    panel: Option<Stand>,
    engine: Option<(Arc<Mutex<Engine>>, Remote, bool)>,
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
                let hosted = begin.hosted;
                self.engine = Some((engine.clone(), begin.remote.clone(), hosted));
                match &self.window {
                    _ if hosted => self.stand(engine, *begin, cx).await,
                    Some(window) => {
                        let _ = window.update(cx, |_, window, cx| {
                            dress(window);
                            window.activate_window();
                            cx.notify();
                        });
                    }
                    None => {
                        let running = lock(&engine).open(*begin, bell());
                        self.show(running, cx).await;
                    }
                }
            }
            Ask::Search(text) => match &self.panel {
                Some(panel) if panel.open => {
                    let _ = panel.window.update(cx, |b, _, cx| b.typed(&text, cx));
                }
                _ => {
                    if let Some(window) = &self.window {
                        let _ = window.update(cx, |b, window, cx| b.enter(&text, window, cx));
                    }
                }
            },
            Ask::Key(key) => {
                if let Some(panel) = self.panel.as_ref().filter(|p| p.open) {
                    let _ = panel
                        .window
                        .update(cx, |b, window, cx| b.pressed(&key, window, cx));
                }
            }
            Ask::Theme(dark) => {
                theme::set_dark(dark);
                if let Some(window) = &self.window {
                    let _ = window.update(cx, |_, window, _| dress(window));
                }
                self.tell(cx, |_, _, cx| cx.notify());
            }
            Ask::Language => {
                if let Some(window) = &self.window {
                    let _ = window.update(cx, |_, window, _| window.set_window_title(title()));
                }
                self.tell(cx, |board, _, cx| board.relabel(cx));
            }
            Ask::Changed => self.changed(cx),
            Ask::Small => self.shrink(cx).await,
            Ask::Leave => self.leave(cx),
            Ask::Rest(closed) => {
                let rests = |p: &mut Stand| !p.open && p.closed == closed;
                if let Some(panel) = self.panel.take_if(rests) {
                    let _ = panel.window.update(cx, |_, w, _| w.remove_window());
                    self.strip(cx).await;
                }
            }
            Ask::Closed(id) => {
                if self.window.is_none_or(|w| w.window_id() != id) {
                    return;
                }
                self.window = None;
                let Some((engine, remote, hosted)) = &self.engine else {
                    return;
                };
                if self.panel.as_ref().is_none_or(|p| !p.open) {
                    lock(engine).window_closed();
                }
                if !hosted {
                    // Until then FinalTools does not take a newer version of itself or of this.
                    remote.close();
                }
                self.strip(cx).await;
            }
            Ask::End(_done) => {
                let panel = self.panel.take().map(|p| p.window);
                let all = self.window.take().into_iter().chain(panel);
                let mut any = false;
                for window in all {
                    any = true;
                    let _ = window.update(cx, |_, window, _| window.remove_window());
                }
                if any {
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
        if self.window.is_some() || self.panel.is_some() {
            return;
        }
        let bare = cx.update(|cx| cx.request_windowing(WindowingRequest::Headless));
        self.bare = bare.await.is_ok().then(Instant::now);
    }

    /// The reverse.
    async fn dressed(&mut self, cx: &mut AsyncApp) {
        if self.bare.take().is_some() {
            let all = WindowingRequest::Windowed(gpui::GraphicalEnvironment::detect());
            // Without it there is no window, which is told then.
            let _ = cx.update(|cx| cx.request_windowing(all)).await;
        }
    }

    /// To each window there is.
    fn tell(
        &self,
        cx: &mut AsyncApp,
        what: impl Fn(&mut Board, &mut gpui::Window, &mut gpui::Context<Board>),
    ) {
        let panel = self.panel.as_ref().map(|p| &p.window);
        for window in self.window.iter().chain(panel) {
            let _ = window.update(cx, &what);
        }
    }

    /// The player has something else to show. What it hands out once is for both windows.
    fn changed(&self, cx: &mut AsyncApp) {
        let open = self.panel.as_ref().filter(|p| p.open);
        if self.window.is_none() && open.is_none() {
            return;
        }
        let Some((engine, ..)) = &self.engine else {
            return;
        };
        let Some(player) = lock(engine).player() else {
            return;
        };
        let news = {
            let mut player = lock(&player);
            (player.take_pictures(), player.take_told())
        };
        self.tell(cx, |board, window, cx| {
            board.heard(news.clone(), window, cx);
        });
    }

    /// FinalTools opened the panel.
    async fn stand(&mut self, engine: Arc<Mutex<Engine>>, begin: Begin, cx: &mut AsyncApp) {
        self.dressed(cx).await;
        let remote = begin.remote.clone();
        let running = lock(&engine).open(begin, bell());
        if let Some(panel) = &mut self.panel {
            if Arc::ptr_eq(&panel.player, &running.player) {
                panel.open = true;
                let _ = panel.window.update(cx, |board, window, cx| {
                    board.again_open(remote, cx);
                    board.changed(window, cx);
                });
                return;
            }
        }
        // It was for a connection that has ended.
        let old = self.panel.take();
        let (player, place) = (running.player.clone(), self.place.clone());
        let (quiet, of) = (self.quiet, remote.clone());
        let window = cx.update(|cx| {
            cx.set_reduce_motion(!hosted::moves());
            let options = if quiet {
                let (wide, high) = hosted::LARGE;
                let bounds = Bounds::centered(None, size(px(wide), px(high)), cx);
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    focus: false,
                    ..Default::default()
                }
            } else {
                hosted::options(hosted::LARGE, cx)
            };
            cx.open_window(options, move |window, cx| {
                let stand = (!quiet).then(|| hosted::stand(window, cx)).flatten();
                let panel = Place {
                    remote: of,
                    window: match &stand {
                        Some(stand) => Some(stand.handle()),
                        None => crate::win::handle_of(window).map(|h| h.0 as usize as u64),
                    },
                    stand,
                };
                cx.new(|cx| Board::new(running, bell(), place, Some(panel), window, cx))
            })
        });
        if let Some(old) = old {
            let _ = old.window.update(cx, |_, w, _| w.remove_window());
        }
        match window.await {
            Ok(window) => {
                let _ = window.update(cx, |board, window, cx| {
                    board.stand();
                    board.changed(window, cx);
                });
                self.panel = Some(Stand {
                    window,
                    player,
                    open: true,
                    closed: 0,
                });
            }
            Err(_) => self.failed(cx).await,
        }
    }

    /// The panel was closed. FinalTools hides the window.
    fn leave(&mut self, cx: &mut AsyncApp) {
        let Some(panel) = self.panel.as_mut().filter(|p| p.open) else {
            return;
        };
        panel.open = false;
        panel.closed += 1;
        let closed = panel.closed;
        let _ = panel.window.update(cx, |board, _, cx| board.closed(cx));
        if let Some((engine, ..)) = &self.engine {
            match self.window {
                Some(_) => lock(engine).panel_closed(),
                None => lock(engine).window_closed(),
            }
        }
        cx.spawn(async move |cx| {
            cx.background_executor().timer(RESTS).await;
            self::ask(Ask::Rest(closed));
        })
        .detach();
    }

    /// Out of the panel into the small window.
    async fn shrink(&mut self, cx: &mut AsyncApp) {
        let Some((engine, remote, _)) = self.engine.clone() else {
            return;
        };
        let Some(running) = lock(&engine).running() else {
            return;
        };
        {
            let mut player = lock(&running.player);
            let look = player.look();
            player.set_look(Look {
                small: true,
                ..look
            });
        }
        match &self.window {
            Some(window) => {
                let _ = window.update(cx, |board, window, cx| {
                    board.begin_rest(window, cx);
                    window.activate_window();
                });
            }
            None => self.show(running, cx).await,
        }
        if self.window.is_some() && self.panel.as_ref().is_some_and(|p| p.open) {
            remote.close();
            self.leave(cx);
        }
    }

    /// The window of its own.
    async fn show(&mut self, running: Running, cx: &mut AsyncApp) {
        self.dressed(cx).await;
        let look = lock(&running.player).look();
        let (place, quiet) = (self.place.clone(), self.quiet);
        // Beside the panel it is for what plays. Without one it is all there is, and stays.
        let hosted = self.engine.as_ref().is_some_and(|e| e.2);
        let window = cx.update(|cx| {
            cx.set_reduce_motion(!hosted::moves());
            let options = WindowOptions {
                focus: !quiet,
                ..options(look.small, place.get(), cx)
            };
            cx.open_window(options, move |window, cx| {
                dress(window);
                if look.front {
                    win::front(window, true);
                }
                let alone = Alone {
                    frame: win::Frame::of(window),
                    rest: hosted.then(Rest::begun),
                };
                cx.new(|cx| {
                    let mut board = Board::new(running, bell(), place, None, window, cx);
                    board.stands_alone(alone, window, cx);
                    board
                })
            })
        });
        match window.await {
            Ok(window) => {
                if !quiet {
                    let _ = window.update(cx, |_, window, _| window.activate_window());
                }
                self.window = Some(window);
            }
            Err(_) => self.failed(cx).await,
        }
    }

    /// There is no window, which the person is told.
    async fn failed(&mut self, cx: &mut AsyncApp) {
        if let Some((engine, remote, _)) = &self.engine {
            remote.notify(
                tr!(
                    "没能打开窗口，请再试一次",
                    "Couldn’t open the window. Try again"
                ),
                ft_plugin_guest::core::protocol::Level::Warning,
            );
            if self.window.is_none() && self.panel.as_ref().is_none_or(|p| !p.open) {
                lock(engine).window_closed();
                remote.close();
            }
        }
        self.strip(cx).await;
    }
}

fn title() -> &'static str {
    tr!("音乐", "Music")
}

fn bell() -> Bell {
    Arc::new(|| ask(Ask::Changed))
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
            title: Some(title().into()),
            appears_transparent: true,
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn dress(window: &gpui::Window) {
    win::dress(window, theme::dark());
}
