//! The program: FinalTools is listened to on a thread of its own, and the first one has the window that stands in FinalTools'
//! panel. A FinalTools that has no place for one gets the panel of its own components, and the first thread waits for the end.

use std::rc::Rc;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use ft_plugin_guest::core::protocol::{HttpOutcome, Level, RequestId};
use ft_plugin_guest::core::ui::Event;
use ft_plugin_guest::Remote;
use gpui::prelude::*;
use gpui::{App, Application, AsyncApp, QuitMode, WindowHandle};
use lang::tr;
use own_window::hosted::{self, LARGE};

use crate::desktop::Windows;
use crate::kept::Folder;
use crate::mail::Mail;
use crate::window::{theme, Begin, Board};
use crate::Currency;

/// GPUI's thread for the screen's rhythm lets go of the graphics card after the window did, and nothing tells when. A
/// process that ends just then hangs in the driver, where Windows cannot end it either.
const LET_GO: Duration = Duration::from_millis(300);
/// How long the end waits for that; FinalTools gives two seconds.
const LAST: Duration = Duration::from_millis(1200);

/// What the thread with FinalTools asks of the one with the window.
pub enum Ask {
    /// The panel was opened. With what a version that did not have a folder gave FinalTools to keep.
    Show(Remote, Option<Vec<u8>>),
    Typed(String),
    Event(Event),
    Answered(RequestId, HttpOutcome, Vec<u8>),
    Theme(bool),
    /// The texts are in another language now.
    Language,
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
}

static WAY: OnceLock<Way> = OnceLock::new();

fn way() -> &'static Way {
    WAY.get_or_init(Way::default)
}

pub fn ask(ask: Ask) {
    if matches!(ask, Ask::Show(..)) {
        if let Some(begin) = way().begin.get() {
            let begin = begin.lock().unwrap_or_else(PoisonError::into_inner);
            let _ = begin.send(());
        }
    }
    way().mail.send(ask);
}

/// Asks for the end, and waits until nothing draws any more.
pub fn end() {
    let (done, bare) = channel();
    ask(Ask::End(done));
    let _ = bare.recv_timeout(LAST);
}

/// Runs the plug-in for FinalTools, which ends the process.
pub fn run() {
    let (tx, begins) = channel();
    let _ = way().begin.set(Mutex::new(tx));
    std::thread::spawn(|| ft_plugin_guest::run::<Currency>());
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
    let platform = gpui_platform_windows::WindowsPlatform::new(false).expect("a screen");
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

#[derive(Default)]
struct Desk {
    window: Option<WindowHandle<Board>>,
    /// When the last window went.
    bare: Option<Instant>,
}

impl Desk {
    async fn answer(&mut self, ask: Ask, cx: &mut AsyncApp) {
        match ask {
            Ask::Show(remote, record) => {
                // Without a word of the end of the last one.
                self.leave(cx);
                self.show(remote, record, cx).await;
            }
            Ask::Typed(text) => self.tell(cx, |board, cx| board.typed(&text, cx)),
            Ask::Event(event) => self.tell(cx, |board, cx| board.event(&event, cx)),
            Ask::Answered(request, outcome, body) => {
                self.tell(cx, |board, cx| board.answered(request, &outcome, &body, cx));
            }
            Ask::Theme(dark) => {
                theme::set_dark(dark);
                self.tell(cx, |_, cx| cx.notify());
            }
            Ask::Language => self.tell(cx, |_, cx| cx.notify()),
            Ask::Leave => self.leave(cx),
            Ask::End(_done) => {
                self.leave(cx);
                if let Some(at) = self.bare {
                    let rest = LET_GO.saturating_sub(at.elapsed());
                    cx.background_executor().timer(rest).await;
                }
            }
        }
    }

    fn tell(&self, cx: &mut AsyncApp, what: impl FnOnce(&mut Board, &mut gpui::Context<Board>)) {
        if let Some(window) = &self.window {
            let _ = window.update(cx, |board, _, cx| what(board, cx));
        }
    }

    async fn show(&mut self, remote: Remote, record: Option<Vec<u8>>, cx: &mut AsyncApp) {
        theme::set_dark(remote.dark());
        let begin = Begin {
            folder: Folder::new(remote.data_dir()),
            desktop: Box::new(Windows),
            remote: remote.clone(),
            record,
        };
        let window = cx.update(|cx| {
            cx.set_reduce_motion(!hosted::moves());
            cx.open_window(hosted::options(LARGE, cx), |window, cx| {
                let stand = hosted::stand(window, cx);
                cx.new(|cx| Board::new(begin, stand, cx))
            })
        });
        self.window = window.await.ok();
        let stands = self.window.as_ref().is_some_and(|window| {
            let stands = window.update(cx, |board, _, _| board.stand());
            stands.unwrap_or(false)
        });
        if !stands {
            self.leave(cx);
            let text = tr!(
                "没能打开汇率换算，请再试一次",
                "Couldn’t open Currency. Try again"
            );
            remote.notify(text, Level::Warning);
            remote.close();
        }
    }

    /// The window goes, and with it all that it had fetched and shown.
    fn leave(&mut self, cx: &mut AsyncApp) {
        if let Some(window) = self.window.take() {
            let _ = window.update(cx, |board, window, _| {
                board.close();
                window.remove_window();
            });
            self.bare = Some(Instant::now());
        }
    }
}
