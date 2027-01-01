//! What is seen: where things are sent from ([`board`]), and the cards of what comes ([`card`]). In FinalTools' panel it is in
//! the plug-in's own process (see [`crate::app`]). Here is the process with the windows beside it: the cards at the corner of the
//! screen, and the board as a window like any other. It shows what comes in on its input and says on its output what the
//! person did; it knows nothing else, and ends with its input.

pub(crate) mod board;
mod card;
#[path = "../../../../shared/text_field.rs"]
mod field;
mod parts;
mod pictures;
#[cfg(test)]
mod tests;
mod theme;

use std::cell::Cell;
use std::collections::VecDeque;
use std::future::poll_fn;
use std::io::{BufRead, Write};
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Poll, Waker};

use gpui::prelude::*;
use gpui::{
    px, size, App, Application, AsyncApp, Bounds, QuitMode, TitlebarOptions, WindowAppearance,
    WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowKind, WindowOptions,
};
use lang::Text;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use crate::scene::{Act, Answer, Face, Pick, Scene, Show};
use crate::win;
use board::BoardView;
use card::Cards;

const TITLE: Text = Text::new("互传", "LocalSend Transfer");

/// Tells the other process.
pub(crate) type Say = Rc<dyn Fn(Act)>;

/// From a thread to the one with the windows.
struct Queue<T>(Arc<Mutex<Waiting<T>>>);

/// What has come, whether that is all there will be, and who waits for more.
type Waiting<T> = (VecDeque<T>, bool, Option<Waker>);

impl<T> Clone for Queue<T> {
    fn clone(&self) -> Self {
        Queue(self.0.clone())
    }
}

impl<T> Queue<T> {
    fn new() -> Queue<T> {
        Queue(Arc::new(Mutex::new((VecDeque::new(), false, None))))
    }

    /// None is the last.
    fn put(&self, one: Option<T>) {
        let mut own = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        match one {
            Some(one) => own.0.push_back(one),
            None => own.1 = true,
        }
        if let Some(waker) = own.2.take() {
            waker.wake();
        }
    }

    async fn next(&self) -> Option<T> {
        poll_fn(|cx| {
            let mut own = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(one) = own.0.pop_front() {
                return Poll::Ready(Some(one));
            }
            if own.1 {
                return Poll::Ready(None);
            }
            own.2 = Some(cx.waker().clone());
            Poll::Pending
        })
        .await
    }
}

/// Windows' own name of a window.
pub(crate) fn native(window: &gpui::Window) -> Option<isize> {
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
        _ => None,
    }
}

/// The colours from now on: FinalTools', or the system's as long as that is not known. Whether they are others now.
pub(crate) fn set_dark(dark: Option<bool>, cx: &mut AsyncApp) -> bool {
    let own = cx.update(|cx| cx.window_appearance());
    let own = matches!(own, WindowAppearance::Dark | WindowAppearance::VibrantDark);
    let (was, dark) = (theme::dark(), dark.unwrap_or(own));
    theme::set_dark(dark);
    was != dark
}

/// Runs until the input ends.
pub fn run() {
    let shows = Queue::new();
    let to = shows.clone();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            if let Ok(show) = serde_json::from_str::<Show>(&line) {
                to.put(Some(show));
            }
        }
        to.put(None);
    });
    let say: Say = Rc::new(|act| {
        if let Ok(mut line) = serde_json::to_vec(&act) {
            line.push(b'\n');
            let mut out = std::io::stdout().lock();
            // Without the other process the input ends as well.
            let _ = out.write_all(&line).and_then(|()| out.flush());
        }
    });
    let platform = gpui_platform_windows::WindowsPlatform::new(false).expect("a screen");
    Application::with_platform(Rc::new(platform))
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx: &mut App| {
            cx.spawn(async move |cx| {
                let mut windows = Windows::new(say);
                while let Some(show) = shows.next().await {
                    windows.show(show, cx).await;
                }
                win::end();
            })
            .detach();
        });
}

struct Windows {
    say: Say,
    picks: Arc<Vec<Pick>>,
    board: Option<WindowHandle<BoardView>>,
    raised: u64,
    /// The one the person closed: what is still said of it is late.
    closed: Rc<Cell<u64>>,
    cards: Option<WindowHandle<Cards>>,
}

impl Windows {
    fn new(say: Say) -> Windows {
        Windows {
            say,
            picks: Arc::default(),
            board: None,
            raised: 0,
            closed: Rc::new(Cell::new(u64::MAX)),
            cards: None,
        }
    }

    async fn show(&mut self, show: Show, cx: &mut AsyncApp) {
        let scene = match show {
            Show::Picks(picks) => {
                self.picks = Arc::new(picks);
                if let Some(board) = &self.board {
                    let picks = self.picks.clone();
                    let _ = board.update(cx, |b, window, cx| b.chosen(picks, window, cx));
                }
                return;
            }
            Show::Scene(scene) => *scene,
        };
        let was = lang::current();
        lang::told(&scene.language);
        let changed = set_dark(scene.dark, cx) || lang::current() != was;
        let Scene { board, cards, .. } = scene;
        self.show_board(board, changed, cx).await;
        self.show_cards(cards, cx).await;
    }

    async fn show_board(
        &mut self,
        board: Option<crate::scene::Board>,
        changed: bool,
        cx: &mut AsyncApp,
    ) {
        let Some(board) = board else {
            if let Some(old) = self.board.take() {
                let _ = old.update(cx, |_, window, _| window.remove_window());
            }
            return;
        };
        let raised = board.raised;
        if raised == self.closed.get() {
            self.board = None;
            return;
        }
        if let Some(there) = &self.board {
            let raise = raised != self.raised;
            let done = there.update(cx, |b, window, cx| {
                b.told(board.clone(), window, cx);
                if changed {
                    dress(window, true);
                    window.set_window_title(&TITLE);
                }
                if raise {
                    window.activate_window();
                }
            });
            if done.is_ok() {
                self.raised = raised;
                return;
            }
        }
        self.raised = raised;
        let (say, picks, closed) = (self.say.clone(), self.picks.clone(), self.closed.clone());
        let opening = cx.update(|cx| {
            let bounds = Bounds::centered(None, size(px(board::WIDE), px(board::HIGH)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some(TITLE.s().into()),
                    appears_transparent: true,
                    ..Default::default()
                }),
                is_resizable: false,
                focus: raised > 0,
                ..Default::default()
            };
            cx.open_window(options, move |window, cx| {
                dress(window, true);
                cx.new(|cx| {
                    let mut view =
                        BoardView::new(board, picks, say.clone(), closed, None, window, cx);
                    view.begin(window, cx);
                    let view_of = cx.entity().downgrade();
                    window.on_window_should_close(cx, move |_, cx| {
                        let _ = view_of.update(cx, |view, cx| view.leave(cx));
                        true
                    });
                    view
                })
            })
        });
        self.board = opening.await.ok();
        match &self.board {
            // Not for a picture of it.
            Some(board) if raised > 0 => {
                let _ = board.update(cx, |_, window, _| window.activate_window());
            }
            Some(_) => {}
            None => (self.say)(Act::Closed(raised)),
        }
    }

    async fn show_cards(&mut self, cards: Vec<crate::scene::Card>, cx: &mut AsyncApp) {
        if cards.is_empty() {
            if let Some(old) = self.cards.take() {
                let _ = old.update(cx, |_, window, _| window.remove_window());
            }
            return;
        }
        if let Some(there) = &self.cards {
            let done = there.update(cx, |view, _, cx| view.told(cards.clone(), cx));
            if done.is_ok() {
                return;
            }
        }
        let ask = |c: &crate::scene::Card| matches!(c.face, Face::Ask { .. }).then_some(c.id);
        let asked: Vec<u64> = cards.iter().filter_map(ask).collect();
        let say = self.say.clone();
        let opening = cx.update(|cx| {
            let first = size(px(card::WIDE), px(card::HIGH));
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, first, cx))),
                titlebar: None,
                // The person may be typing somewhere else.
                focus: false,
                kind: WindowKind::PopUp,
                is_movable: false,
                is_resizable: false,
                window_background: WindowBackgroundAppearance::Transparent,
                ..Default::default()
            };
            cx.open_window(options, move |window, cx| {
                dress(window, false);
                cx.new(|_| Cards::new(cards, say, false))
            })
        });
        self.cards = opening.await.ok();
        if self.cards.is_some() {
            return;
        }
        // Nobody sees them. Without a window that would be lost with it the end of this process says so; or else what is
        // asked is answered here.
        if self.board.is_none() {
            win::end();
        }
        asked.into_iter().for_each(|id| {
            (self.say)(Act::Answer(id, Answer::No));
        });
    }
}

fn dress(window: &gpui::Window, round: bool) {
    if let Some(window) = native(window) {
        win::dress(window, theme::dark(), round);
    }
}
