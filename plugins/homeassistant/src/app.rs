//! The program: FinalTools is listened to on a thread of its own, and the first one has the window, which stands in
//! FinalTools' panel. Without a FinalTools that has a place for it the first one waits for the end.

use std::future::Future;
use std::pin::pin;
use std::rc::Rc;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

use ft_plugin_guest::core::protocol::Level;
use ft_plugin_guest::core::ui::Event;
use ft_plugin_guest::Remote;
use gpui::prelude::*;
use gpui::{App, Application, AsyncApp, QuitMode, WindowHandle};
use lang::tr;
use own_window::hosted::{self, LARGE};

use crate::link::Link;
use crate::mail::Mail;
use crate::plugin::HomeAssistant;
use crate::window::{theme, Begin, Board, Place};

/// How long the end waits for what the person pressed last; FinalTools gives two seconds.
const LAST: Duration = Duration::from_millis(500);
/// GPUI's thread for the screen's rhythm lets go of the graphics card after the window did, and nothing tells when. A
/// process that ends just then hangs in the driver, where Windows cannot end it either.
const LET_GO: Duration = Duration::from_millis(300);
/// For both, and the way there.
const ALL: Duration = Duration::from_millis(1200);

/// What the thread with FinalTools asks of the one with the window.
pub enum Ask {
    /// The panel was opened.
    Show(Box<Begin>),
    Typed(String),
    Event(Event),
    Theme(bool),
    /// The person chose another language.
    Language,
    /// Nobody is signed in any more: that was done in the settings.
    SignedOut,
    /// The panel was closed.
    Leave,
    /// The process is about to end. The other end is dropped once nothing draws any more.
    End(Sender<()>),
}

#[derive(Default)]
struct Way {
    mail: Mail<Ask>,
    /// Told that there is to be a window.
    begin: OnceLock<Mutex<Sender<()>>>,
    /// There cannot be one. Held while something is asked, so that nothing is left behind in the box.
    fails: Mutex<bool>,
}

static WAY: OnceLock<Way> = OnceLock::new();

fn way() -> &'static Way {
    WAY.get_or_init(Way::default)
}

impl Way {
    fn fails(&self) -> MutexGuard<'_, bool> {
        self.fails.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// FinalTools has a place for the window: what draws it is made ready.
pub fn begin() {
    if let Some(begin) = way().begin.get() {
        let _ = begin
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .send(());
    }
}

pub fn ask(ask: Ask) {
    let fails = way().fails();
    if !*fails {
        return way().mail.send(ask);
    }
    drop(fails);
    if let Ask::Show(begin) = ask {
        failed(&begin.remote);
    }
}

/// Asks for the end, and waits until nothing draws any more.
pub fn end() {
    let (done, bare) = channel();
    ask(Ask::End(done));
    let _ = bare.recv_timeout(ALL);
}

/// Runs the plug-in for FinalTools, which ends the process.
pub fn run() {
    let (tx, begins) = channel();
    let _ = way().begin.set(Mutex::new(tx));
    std::thread::spawn(|| ft_plugin_guest::run::<HomeAssistant>());
    // What draws windows takes memory, which the panel of an older FinalTools has no use for.
    let begun = begins.recv();
    // It begins once.
    drop(begins);
    if begun.is_ok() {
        start();
    }
    loop {
        std::thread::park();
    }
}

fn start() {
    let Ok(platform) = gpui_platform_windows::WindowsPlatform::new(false) else {
        *way().fails() = true;
        // What was asked for until now is not answered by anybody else.
        let mut waits = Context::from_waker(Waker::noop());
        while let Poll::Ready(waited) = pin!(way().mail.next()).poll(&mut waits) {
            ask(waited);
        }
        return;
    };
    Application::with_platform(Rc::new(platform))
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx: &mut App| {
            cx.spawn(async |cx: &mut AsyncApp| {
                let mut desk = Desk::default();
                loop {
                    let next = way().mail.next().await;
                    desk.answer(next, cx).await;
                }
            })
            .detach();
        });
}

fn failed(remote: &Remote) {
    remote.notify(
        tr!(
            "没能打开 Home Assistant，请再试一次",
            "Couldn’t open Home Assistant. Try again"
        ),
        Level::Warning,
    );
    remote.close();
}

#[derive(Default)]
struct Desk {
    window: Option<WindowHandle<Board>>,
    /// When the last window went.
    bare: Option<Instant>,
}

impl Desk {
    async fn answer(&mut self, ask: Ask, cx: &mut AsyncApp) {
        match ask {
            Ask::Show(begin) => {
                // The last one may not have been told to go.
                self.leave(cx).await;
                self.show(*begin, cx).await;
            }
            Ask::Typed(text) => self.tell(cx, |board, cx| board.typed(&text, cx)),
            Ask::Event(event) => self.tell(cx, |board, cx| board.event(event, cx)),
            Ask::Theme(dark) => {
                theme::set_dark(dark);
                self.tell(cx, |_, cx| cx.notify());
            }
            // The page for a token is told again with it.
            Ask::Language => self.tell(cx, |_, cx| cx.notify()),
            Ask::SignedOut => self.tell(cx, |board, cx| board.signed_off(cx)),
            Ask::Leave => self.leave(cx).await,
            Ask::End(_done) => {
                self.leave(cx).await;
                if let Some(at) = self.bare {
                    let rest = LET_GO.saturating_sub(at.elapsed());
                    cx.background_executor().timer(rest).await;
                }
            }
        }
    }

    fn tell(&self, cx: &mut AsyncApp, what: impl FnOnce(&mut Board, &mut gpui::Context<Board>)) {
        if let Some(window) = &self.window {
            let _ = window.update(cx, |board, _, cx| {
                what(board, cx);
                board.tell();
            });
        }
    }

    async fn show(&mut self, begin: Begin, cx: &mut AsyncApp) {
        let remote = begin.remote.clone();
        theme::set_dark(remote.dark());
        let window = cx.update(|cx| {
            cx.set_reduce_motion(!hosted::moves());
            cx.open_window(hosted::options(LARGE, cx), |window, cx| {
                let stand = hosted::stand(window, cx);
                let place = Place {
                    window: stand.as_ref().map(|s| s.handle()),
                    stand,
                };
                cx.new(|cx| Board::new(begin, place, cx))
            })
        });
        self.window = window.await.ok();
        let stands = self.window.as_ref().is_some_and(|window| {
            let stands = window.update(cx, |board, _, _| {
                board.tell();
                board.stands()
            });
            stands.unwrap_or(false)
        });
        if !stands {
            self.leave(cx).await;
            failed(&remote);
        }
    }

    /// The window goes, and what was pressed last is done before the connection does.
    async fn leave(&mut self, cx: &mut AsyncApp) {
        let Some(window) = self.window.take() else {
            return;
        };
        let link = window.update(cx, |board, window, _| {
            window.remove_window();
            board.close()
        });
        self.bare = Some(Instant::now());
        let Ok(Some(link)) = link else { return };
        let end = Instant::now() + LAST;
        while is_busy(&link) && Instant::now() < end {
            let moment = Duration::from_millis(5);
            cx.background_executor().timer(moment).await;
        }
    }
}

fn is_busy(link: &Arc<Link>) -> bool {
    !link.view().busy.is_empty()
}
