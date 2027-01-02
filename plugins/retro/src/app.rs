//! The program: FinalTools is listened to on a thread of its own, and the first one has the window that stands in FinalTools'
//! panel. A FinalTools that has no place for one is told so, and the first thread waits for the end.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use ft_plugin_guest::core::protocol::Level;
use ft_plugin_guest::core::ui::Event;
use ft_plugin_guest::Remote;
use gpui::prelude::*;
use gpui::{App, Application, AsyncApp, QuitMode, WindowHandle};
use lang::tr;
use own_window::hosted::{self, LARGE};

use crate::esde;
use crate::find::EmuDeck;
use crate::kept::{Folder, Front};
use crate::mail::Mail;
use crate::setup::Setup;
use crate::share::{give_all, Others};
use crate::view::{front, parts::Icons, theme, Begin, Board};
use crate::Retro;

/// GPUI's thread for the screen's rhythm lets go of the graphics card after the window did, and nothing tells when. A
/// process that ends just then hangs in the driver, where Windows cannot end it either.
const LET_GO: Duration = Duration::from_millis(300);
/// How long the end waits for that; FinalTools gives two seconds.
const LAST: Duration = Duration::from_millis(1700);

/// What the thread with FinalTools asks of the one with the window.
pub enum Ask {
    /// The panel was opened.
    Show(Remote),
    /// What the panel was opened with again, after something else was in it.
    Back(Remote),
    /// The wall instead of what the panel shows, for this time.
    Wall(Remote),
    Typed(String),
    Event(Event),
    Theme(bool),
    /// The person changed it: all that is shown is drawn in it.
    Language,
    /// Which folders are read is another now. With what was given just then.
    Look(Vec<PathBuf>),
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
    if matches!(ask, Ask::Show(_)) {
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
    std::thread::spawn(|| ft_plugin_guest::run::<Retro>());
    // What draws windows takes memory, which an older FinalTools has no use for.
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
        .with_assets(Icons)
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

/// What the panel shows.
enum Shown {
    Wall(WindowHandle<Board>),
    EsDe(WindowHandle<front::Desk>),
}

#[derive(Default)]
struct Desk {
    window: Option<Shown>,
    /// What is in FinalTools' box. ES-DE has no use for it, and it is still there when the wall comes.
    typed: String,
    /// When the last window went.
    bare: Option<Instant>,
}

impl Desk {
    async fn answer(&mut self, ask: Ask, cx: &mut AsyncApp) {
        match ask {
            Ask::Show(remote) => {
                // Without a word of the end of the last one.
                self.leave(cx);
                self.typed.clear();
                self.show(remote, cx).await;
            }
            Ask::Back(remote) => {
                // Whoever presses twice, or closes the panel at once, asked for it when the wall was still there.
                if !matches!(self.window, Some(Shown::Wall(_))) {
                    return;
                }
                self.leave(cx);
                self.show(remote, cx).await;
            }
            Ask::Wall(remote) => {
                self.leave(cx);
                self.show_wall(remote, false, cx).await;
            }
            Ask::Event(Event::Acted { action, .. }) if action == front::FRIENDS => {
                let Some(Shown::EsDe(window)) = &self.window else {
                    return;
                };
                let Ok(remote) = window.update(cx, |desk, _, _| desk.hand_back()) else {
                    return;
                };
                self.leave(cx);
                self.show_wall(remote.clone(), true, cx).await;
                // ES-DE had the keyboard, and what is typed now is for the box.
                remote.front();
            }
            Ask::Typed(text) => {
                self.tell(cx, |board, cx| board.typed(&text, cx));
                self.typed = text;
            }
            Ask::Event(event) => self.tell(cx, |board, cx| board.event(&event, cx)),
            Ask::Theme(dark) => {
                theme::set_dark(dark);
                self.tell(cx, |_, cx| cx.notify());
            }
            Ask::Language => {
                let _ = match &self.window {
                    Some(Shown::Wall(w)) => w.update(cx, |_, _, cx| cx.notify()),
                    Some(Shown::EsDe(w)) => w.update(cx, |desk, _, cx| {
                        desk.stand();
                        cx.notify();
                    }),
                    None => Ok(()),
                };
            }
            Ask::Look(given) => self.tell(cx, |board, cx| board.other_places(given, cx)),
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
        if let Some(Shown::Wall(window)) = &self.window {
            let _ = window.update(cx, |board, _, cx| what(board, cx));
        }
    }

    async fn show(&mut self, remote: Remote, cx: &mut AsyncApp) {
        if Folder::new(remote.data_dir()).front() == Front::EsDe {
            // Whoever has it no more sees the wall.
            if let Some(program) = esde::program(EmuDeck::here().as_ref()) {
                return self.show_es_de(remote, program, cx).await;
            }
        }
        self.show_wall(remote, false, cx).await;
    }

    /// `friends`: only to play with one.
    async fn show_wall(&mut self, remote: Remote, friends: bool, cx: &mut AsyncApp) {
        theme::set_dark(remote.dark());
        let begin = Begin {
            folder: remote.data_dir().into(),
            remote: remote.clone(),
            setup: Setup::here(&Folder::new(remote.data_dir())),
            friends,
            test: false,
        };
        let window = cx.update(|cx| {
            cx.set_reduce_motion(!hosted::moves());
            cx.open_window(hosted::options(LARGE, cx), |window, cx| {
                let stand = hosted::stand(window, cx);
                cx.new(|cx| Board::new(begin, stand, cx))
            })
        });
        self.stand(window.await.ok().map(Shown::Wall), &remote, cx);
        self.tell(cx, |board, cx| board.typed(&self.typed, cx));
    }

    async fn show_es_de(&mut self, remote: Remote, program: PathBuf, cx: &mut AsyncApp) {
        theme::set_dark(remote.dark());
        // What was saved here is for the emulators that ES-DE opens as well.
        let folder = Folder::new(remote.data_dir());
        std::thread::spawn(move || give_all(&folder, &Others::of(Setup::here(&folder))));
        let own = remote.clone();
        let window = cx.update(|cx| {
            cx.set_reduce_motion(!hosted::moves());
            cx.open_window(hosted::options(LARGE, cx), |window, cx| {
                let stand = hosted::stand(window, cx);
                cx.new(|cx| front::Desk::new(own, stand, program, cx))
            })
        });
        self.stand(window.await.ok().map(Shown::EsDe), &remote, cx);
    }

    /// The window is the panel from here on, or there is none.
    fn stand(&mut self, window: Option<Shown>, remote: &Remote, cx: &mut AsyncApp) {
        let stands = match &window {
            Some(Shown::Wall(w)) => w.update(cx, |board, _, _| board.stand()).ok(),
            Some(Shown::EsDe(w)) => w.update(cx, |desk, _, _| desk.stand()).ok(),
            None => None,
        };
        self.window = window;
        if stands == Some(true) {
            return;
        }
        self.leave(cx);
        remote.notify(
            tr!(
                "没能打开复古游戏，请再试一次",
                "Couldn’t open Retro Games. Try again."
            ),
            Level::Warning,
        );
        remote.close();
    }

    /// The window goes, and the game that was played writes down where it is.
    fn leave(&mut self, cx: &mut AsyncApp) {
        if let Some(window) = self.window.take() {
            let _ = match window {
                Shown::Wall(w) => w.update(cx, |board, window, _| {
                    board.close();
                    window.remove_window();
                }),
                Shown::EsDe(w) => w.update(cx, |desk, window, _| {
                    desk.close();
                    window.remove_window();
                }),
            };
            self.bare = Some(Instant::now());
        }
    }
}
