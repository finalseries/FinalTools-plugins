//! The window: the same as the panel in a process of its own, with more room, that stays until it is closed.

mod board;
mod field;
mod line;
#[cfg(test)]
mod tests;
mod theme;

use std::future::poll_fn;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Poll, Waker};

use gpui::prelude::*;
use gpui::{
    px, size, App, Application, Bounds, QuitMode, TitlebarOptions, WindowBounds, WindowOptions,
};

use crate::beside;
use crate::desktop::{self, Windows};
use crate::kept::Folder;
use crate::net;
use crate::panel::Desktop;
use board::{Board, Tools};

/// From the thread that hears of the panel to the one with the window.
#[derive(Clone, Default)]
struct Bell(Arc<Mutex<(bool, Option<Waker>)>>);

impl Bell {
    fn ring(&self) {
        let mut own = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        own.0 = true;
        if let Some(waker) = own.1.take() {
            waker.wake();
        }
    }

    async fn rung(&self) {
        poll_fn(|cx| {
            let mut own = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            if std::mem::take(&mut own.0) {
                return Poll::Ready(());
            }
            own.1 = Some(cx.waker().clone());
            Poll::Pending
        })
        .await
    }
}

/// Runs the window until it is closed. `folder` is the plug-in's and `host` FinalTools' program. When there is a window for
/// this folder that one comes to the front, and this one is over.
pub fn run(folder: PathBuf, host: PathBuf) {
    let folder = Folder::new(&folder);
    if beside::tell(&folder) {
        return;
    }
    let platform = gpui_platform_windows::WindowsPlatform::new(false).expect("a screen");
    Application::with_platform(Rc::new(platform))
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx| open(folder, host, cx));
}

/// The program's file: when it was written, and how long it is.
fn program() -> Option<(std::time::SystemTime, u64)> {
    let known = std::fs::metadata(std::env::current_exe().ok()?).ok()?;
    Some((known.modified().ok()?, known.len()))
}

fn open(folder: Folder, host: PathBuf, cx: &mut App) {
    // The theme is in what the panel left, and the first picture is to have it.
    let ask = folder.take_ask();
    if let Some((text, dark)) = &ask {
        theme::set_dark(*dark);
        folder.put_ask(text, *dark);
    }
    let (at, was) = (folder.clone(), program());
    let tools = Tools {
        get: Arc::new(net::get),
        now: Rc::new(|| Windows.now()),
        clock: Rc::new(|at| Windows.clock(at)),
        summon: Rc::new(move || beside::summon(&host, &at)),
        stale: Rc::new(move || program() != was),
    };
    let bounds = Bounds::centered(None, size(px(940.), px(620.)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(800.), px(460.))),
        titlebar: Some(TitlebarOptions {
            title: Some("汇率换算".into()),
            ..Default::default()
        }),
        ..Default::default()
    };
    let own = Windows.currency();
    let of = folder.clone();
    let window = cx.open_window(options, move |window, cx| {
        desktop::dress(window, theme::dark());
        let board = cx.new(|cx| Board::new(of, own.as_deref(), tools, window, cx));
        let closed = board.clone();
        window.on_window_should_close(cx, move |_, cx| {
            closed.update(cx, |board, _| board.put_away());
            true
        });
        board
    });
    cx.spawn(async move |cx| {
        let Ok(window) = window.await else {
            // The panel says that there is none.
            std::process::exit(1);
        };
        let bell = Bell::default();
        let rings = bell.clone();
        let listening = beside::listen(&folder, move || rings.ring());
        let first = window.update(cx, |board, window, cx| {
            if listening.is_none() {
                // There is another one, which was told of the question.
                window.remove_window();
                return false;
            }
            board.listening = listening;
            board.take_ask(window, cx);
            window.activate_window();
            true
        });
        if !matches!(first, Ok(true)) {
            return;
        }
        loop {
            bell.rung().await;
            let told = window.update(cx, |board, window, cx| {
                board.take_ask(window, cx);
                desktop::dress(window, theme::dark());
                window.activate_window();
            });
            if told.is_err() {
                return;
            }
        }
    })
    .detach();
}
