//! The window: the whole house to look at and to use, in a process of its own that stays until it is closed. The person
//! signs in here, too: the browser they do it in would take the panel's place.

mod board;
mod card;
mod sign_in;
#[cfg(test)]
mod tests;

use std::future::poll_fn;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Poll, Waker};

use gpui::prelude::*;
use gpui::{
    px, size, App, Application, Bounds, QuitMode, TitlebarOptions, WindowBounds, WindowOptions,
};
use own_window::{beside, dress, theme};

use crate::kept::Folder;
use crate::link::Patience;
use crate::plugin::place;
use crate::{login, win};
use board::{Board, Tools};

const ICON: &[u8] = include_bytes!("../../icon.png");

/// From other threads to the one with the window.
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
    if beside::tell(&place(&folder)) {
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
    if let Some(dark) = folder.ask_theme() {
        theme::set_dark(dark);
    }
    let (at, was) = (place(&folder), program());
    let tools = Tools {
        find: Arc::new(login::find),
        browse: Rc::new(win::browse),
        summon: Rc::new(move || beside::summon(&host, &at)),
        stale: Rc::new(move || program() != was),
        patience: Patience::default(),
    };
    let bounds = Bounds::centered(None, size(px(1000.), px(680.)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(720.), px(460.))),
        titlebar: Some(TitlebarOptions {
            title: Some("Home Assistant".into()),
            ..Default::default()
        }),
        ..Default::default()
    };
    let of = folder.clone();
    let window = cx.open_window(options, move |window, cx| {
        dress(window, theme::dark(), ICON);
        cx.new(|cx| Board::new(of, tools, window, cx))
    });
    cx.spawn(async move |cx| {
        let Ok(window) = window.await else {
            // The panel says that there is none.
            std::process::exit(1);
        };
        let bell = Bell::default();
        let rings = bell.clone();
        let listening = beside::listen(&place(&folder), move || rings.ring());
        let first = window.update(cx, |board, window, cx| {
            if listening.is_none() {
                // There is another one, which was told of the question.
                window.remove_window();
                return false;
            }
            board.listening = listening;
            board.take_ask(window, cx);
            dress(window, theme::dark(), ICON);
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
                dress(window, theme::dark(), ICON);
                window.activate_window();
            });
            if told.is_err() {
                return;
            }
        }
    })
    .detach();
}
