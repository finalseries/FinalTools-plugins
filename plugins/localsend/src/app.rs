//! The program as FinalTools runs it: the plug-in on a thread, and on the first one the window that stands in FinalTools'
//! panel. What draws it is there from when the panel is opened until a while after it was closed; most days begin without.

use std::cell::Cell;
use std::collections::VecDeque;
use std::future::poll_fn;
use std::rc::Rc;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::task::{Poll, Waker};
use std::time::{Duration, Instant};

use ft_plugin_guest::core::ui::Event;
use ft_plugin_guest::Remote;
use gpui::prelude::*;
use gpui::{Application, AsyncApp, QuitMode, WindowHandle, WindowingRequest};
use own_window::hosted;

use crate::desktop::Picks;
use crate::hub::Hub;
use crate::scene::{Act, Scene};
use crate::win;
use crate::window::board::panel::Place;
use crate::window::board::BoardView;
use crate::window::{native, set_dark, Say};
use crate::{desk, LocalSend};

/// GPUI's thread for the screen's rhythm lets go of the graphics card after the window did, and nothing tells when. A
/// process that ends just then hangs in the driver, where Windows cannot end it either.
const LET_GO: Duration = Duration::from_millis(300);
/// The window is kept this long, hidden, so that it is there at once for whoever comes back.
const RESTS: Duration = Duration::from_secs(30);

/// What another thread asks of the one with the window.
pub enum Ask {
    /// FinalTools opened the panel.
    Open(Arc<Hub>, Remote),
    /// This is to be seen from now on.
    Show(Box<Scene>, Picks),
    /// This is in FinalTools' box now.
    Typed(String),
    /// A key pressed there that the box has no use for.
    Key(Event),
    /// The panel was closed: by FinalTools, or by the plug-in while it had this number.
    Leave(Option<u64>),
    /// It was closed for so many times, and not opened since.
    Rest(u64),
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
    let mut own = MAIL.letters();
    // What is to be seen comes whole each time.
    let newer = matches!(letter, Ask::Show(..)) && matches!(own.0.back(), Some(Ask::Show(..)));
    if newer {
        own.0.pop_back();
    }
    own.0.push_back(letter);
    if let Some(waker) = own.1.take() {
        waker.wake();
    }
    drop(own);
    MAIL.came.notify_one();
}

impl Mail {
    fn letters(&self) -> MutexGuard<'_, (VecDeque<Ask>, Option<Waker>)> {
        self.letters.lock().unwrap_or_else(PoisonError::into_inner)
    }

    async fn next(&self) -> Ask {
        poll_fn(|cx| {
            let mut own = self.letters();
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
        let mut own = self.letters();
        loop {
            match own.0.pop_front() {
                Some(letter) => return letter,
                None => {
                    let woken = self.came.wait(own);
                    own = woken.unwrap_or_else(PoisonError::into_inner);
                }
            }
        }
    }
}

/// Runs the plug-in for FinalTools.
pub fn run() {
    std::thread::spawn(|| ft_plugin_guest::run::<LocalSend>());
    let first = loop {
        if let open @ Ask::Open(..) = MAIL.wait() {
            break open;
        }
    };
    let platform = gpui_platform_windows::WindowsPlatform::new(false).expect("a screen");
    Application::with_platform(Rc::new(platform))
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            cx.spawn(async move |cx| {
                let mut desk = Desk::default();
                desk.answer(first, cx).await;
                loop {
                    let next = MAIL.next().await;
                    desk.answer(next, cx).await;
                }
            })
            .detach();
        });
}

/// What the person does goes to the hub in turn, on a thread of its own: it may write a file or wait for a socket.
fn acts(hub: Arc<Hub>) -> Sender<Act> {
    let (say, said) = channel();
    std::thread::spawn(move || said.into_iter().for_each(|act| hub.act(act)));
    say
}

struct Stand {
    window: WindowHandle<BoardView>,
    /// FinalTools has it open. Closed, it stays for a while, since the person may be back in a moment.
    open: bool,
    /// Which of the hub's windows it is: what was said of one before comes late.
    raised: u64,
    /// How often it was closed.
    closed: u64,
}

#[derive(Default)]
struct Desk {
    say: Option<Sender<Act>>,
    panel: Option<Stand>,
    /// Which choice of files the window was told of.
    picks: u64,
    /// Nothing that draws is there, since then.
    bare: Option<Instant>,
}

impl Desk {
    async fn answer(&mut self, ask: Ask, cx: &mut AsyncApp) {
        match ask {
            Ask::Open(hub, remote) => self.open(&hub, remote, cx).await,
            Ask::Show(scene, picks) => self.show(*scene, picks, cx),
            Ask::Typed(text) => {
                if let Some(panel) = self.panel.as_ref().filter(|p| p.open) {
                    let _ = panel.window.update(cx, |b, _, cx| b.typed(&text, cx));
                }
            }
            Ask::Key(key) => {
                if let Some(panel) = self.panel.as_ref().filter(|p| p.open) {
                    let _ = panel
                        .window
                        .update(cx, |b, window, cx| b.pressed(&key, window, cx));
                }
            }
            Ask::Leave(raised) => {
                let own = self.panel.as_ref().map(|p| p.raised);
                // It may have been opened again since.
                if raised.is_none() || raised >= own {
                    self.leave(cx);
                }
            }
            Ask::Rest(closed) => {
                let rests = |p: &mut Stand| !p.open && p.closed == closed;
                if let Some(panel) = self.panel.take_if(rests) {
                    let _ = panel.window.update(cx, |_, w, _| w.remove_window());
                    self.act(Act::Rested);
                    self.strip(cx).await;
                }
            }
            Ask::End(_done) => {
                if let Some(panel) = self.panel.take() {
                    let _ = panel.window.update(cx, |_, w, _| w.remove_window());
                    self.strip(cx).await;
                }
                // It may have gone just now.
                let rest = self.bare.map(|at| LET_GO.saturating_sub(at.elapsed()));
                cx.background_executor().timer(rest.unwrap_or(LET_GO)).await;
            }
        }
    }

    fn act(&self, act: Act) {
        if let Some(say) = &self.say {
            let _ = say.send(act);
        }
    }

    /// Lets go of all that draws, once there is no window.
    async fn strip(&mut self, cx: &mut AsyncApp) {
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

    /// FinalTools opened the panel.
    async fn open(&mut self, hub: &Arc<Hub>, remote: Remote, cx: &mut AsyncApp) {
        let (scene, picks) = {
            let state = hub.state();
            (desk::scene(&state), state.picks())
        };
        // It may be closed again already.
        let Some(board) = scene.board else { return };
        let own = self.say.get_or_insert_with(|| acts(hub.clone())).clone();
        set_dark(scene.dark, cx);
        let raised = board.raised;
        let chosen = picks.all.clone();
        self.picks = picks.count;
        if let Some(panel) = &mut self.panel {
            let again = panel.window.update(cx, |b, window, cx| {
                b.again_open(remote.clone(), board.clone(), chosen.clone(), window, cx);
            });
            if again.is_ok() {
                (panel.open, panel.raised) = (true, raised);
                return;
            }
        }
        self.dressed(cx).await;
        let seen = own.clone();
        let say: Say = Rc::new(move |act| _ = own.send(act));
        let of = remote.clone();
        let opening = cx.update(|cx| {
            let options = hosted::options(hosted::LARGE, cx);
            cx.open_window(options, move |window, cx| {
                let stand = hosted::stand(window, cx);
                if let Some(window) = native(window) {
                    win::watch(window, Box::new(move |on| _ = seen.send(Act::Seen(on))));
                }
                let place = Place {
                    remote: of,
                    window: stand.as_ref().map(|s| s.handle()),
                    stand,
                };
                let closed = Rc::new(Cell::new(u64::MAX));
                cx.new(|cx| {
                    let mut view =
                        BoardView::new(board, chosen, say, closed, Some(place), window, cx);
                    view.begin(window, cx);
                    view
                })
            })
        });
        let window = opening.await.ok().filter(|window| {
            let stands = window.update(cx, |b, window, _| {
                let stands = b.stands();
                if !stands {
                    window.remove_window();
                }
                stands
            });
            stands.unwrap_or(false)
        });
        let Some(window) = window else {
            self.panel = None;
            hub.change(|state| state.no_panel());
            self.act(Act::Closed(raised));
            return self.strip(cx).await;
        };
        self.panel = Some(Stand {
            window,
            open: true,
            raised,
            closed: 0,
        });
    }

    fn show(&mut self, scene: Scene, picks: Picks, cx: &mut AsyncApp) {
        let Some(panel) = self.panel.as_ref().filter(|p| p.open) else {
            return;
        };
        let Some(board) = scene.board.filter(|b| b.raised >= panel.raised) else {
            return;
        };
        set_dark(scene.dark, cx);
        let new = std::mem::replace(&mut self.picks, picks.count) != picks.count;
        let _ = panel.window.update(cx, |b, window, cx| {
            if new {
                b.chosen(picks.all, window, cx);
            }
            b.told(board, window, cx);
        });
    }

    /// The panel was closed. FinalTools hides the window.
    fn leave(&mut self, cx: &mut AsyncApp) {
        let Some(panel) = self.panel.as_mut().filter(|p| p.open) else {
            return;
        };
        panel.open = false;
        panel.closed += 1;
        let closed = panel.closed;
        let _ = panel
            .window
            .update(cx, |b, window, cx| b.closed(window, cx));
        cx.spawn(async move |cx| {
            cx.background_executor().timer(RESTS).await;
            self::ask(Ask::Rest(closed));
        })
        .detach();
    }
}
