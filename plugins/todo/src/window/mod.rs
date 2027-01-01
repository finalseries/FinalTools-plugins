//! The process with the cards: it shows what comes in on its input and says on its output what the person did. It knows nothing else,
//! and ends with its input.

mod card;
#[cfg(test)]
mod tests;
mod theme;

use std::collections::VecDeque;
use std::future::poll_fn;
use std::io::{BufRead, Write};
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Poll, Waker};

use gpui::prelude::*;
use gpui::{
    px, size, App, Application, AsyncApp, Bounds, QuitMode, WindowBackgroundAppearance,
    WindowBounds, WindowHandle, WindowKind, WindowOptions,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use crate::scene::{Act, Scene};
use crate::win;
use card::Cards;

/// Tells the other process.
type Say = Rc<dyn Fn(Act)>;

/// From the thread that reads to the one with the window.
#[derive(Clone, Default)]
struct Queue(Arc<Mutex<Came>>);

#[derive(Default)]
struct Came {
    scenes: VecDeque<Scene>,
    /// Whether that is all there will be.
    ended: bool,
    /// Who waits for more.
    waker: Option<Waker>,
}

impl Queue {
    /// None is the last.
    fn put(&self, one: Option<Scene>) {
        let mut own = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        match one {
            Some(one) => own.scenes.push_back(one),
            None => own.ended = true,
        }
        if let Some(waker) = own.waker.take() {
            waker.wake();
        }
    }

    async fn next(&self) -> Option<Scene> {
        poll_fn(|cx| {
            let mut own = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(one) = own.scenes.pop_front() {
                return Poll::Ready(Some(one));
            }
            if own.ended {
                return Poll::Ready(None);
            }
            own.waker = Some(cx.waker().clone());
            Poll::Pending
        })
        .await
    }
}

/// Windows' own name of a window.
fn native(window: &gpui::Window) -> Option<isize> {
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
        _ => None,
    }
}

/// Runs until the input ends.
pub fn run() {
    let scenes = Queue::default();
    let to = scenes.clone();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            if let Ok(scene) = serde_json::from_str(&line) {
                to.put(Some(scene));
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
                let mut window = None;
                while let Some(scene) = scenes.next().await {
                    show(&mut window, scene, &say, cx).await;
                }
                win::end();
            })
            .detach();
        });
}

async fn show(
    window: &mut Option<WindowHandle<Cards>>,
    scene: Scene,
    say: &Say,
    cx: &mut AsyncApp,
) {
    theme::set_dark(scene.dark);
    if let Some(there) = window {
        let told = there.update(cx, |cards, _, cx| cards.told(scene.clone(), cx));
        if told.is_ok() {
            return;
        }
    }
    let (say, sound) = (say.clone(), scene.sound);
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
            if let Some(window) = native(window) {
                win::dress(window, theme::dark());
            }
            cx.new(|_| Cards::new(scene, say))
        })
    });
    *window = opening.await.ok();
    match window {
        Some(_) if sound => win::ring(),
        Some(_) => {}
        // Nobody sees them: the other process is told by the end of this one.
        None => win::end(),
    }
}
