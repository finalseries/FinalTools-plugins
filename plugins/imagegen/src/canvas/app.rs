//! The program as the canvas: one window, which the panel brings up and which stays when the panel goes.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    px, size, App, Application, Bounds, QuitMode, TitlebarOptions, Window, WindowBounds,
    WindowOptions,
};
use own_window::beside::{self, Place};

use super::book::{self, Book};
use super::desk::Desk;
use super::mail::Mail;
use super::work::Ways;
use super::{net, theme};
use crate::shared::Shared;

/// The panel's name for this window, with the folder of the plug-in.
pub fn place(folder: &Path) -> Place {
    Place {
        plugin: "imagegen",
        folder: folder.into(),
    }
}

/// Runs until the window is closed. `host` is FinalTools' program.
pub fn run(folder: PathBuf, host: PathBuf) {
    let Some(shared) = Shared::new(&folder).filter(|_| folder.is_dir()) else {
        return;
    };
    let mail = Mail::default();
    let told = mail.clone();
    // The one that is there already comes to the front instead.
    let Some(own) = beside::listen(&place(&folder), move || told.send(())) else {
        return;
    };
    let ways = Ways {
        post: Arc::new(net::post),
        shared,
        book: Book::new(&folder),
        downloads: book::downloads(),
        second: Duration::from_secs(1),
    };
    let platform = gpui_platform_windows::WindowsPlatform::new(false).expect("a screen");
    Application::with_platform(Rc::new(platform))
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx| {
            cx.set_reduce_motion(!own_window::hosted::moves());
            theme::set_dark(ways.shared.load().is_some_and(|h| h.dark));
            let options = options(cx);
            let window = cx.open_window(options, move |window, cx| {
                cx.new(|cx| Desk::new(ways, place(&folder), host, window, cx))
            });
            cx.spawn(async move |cx| {
                let Ok(window) = window.await else {
                    return cx.update(|cx| cx.quit());
                };
                let front = |desk: &mut Desk, window: &mut Window, cx: &mut Context<Desk>| {
                    desk.front(window, cx);
                };
                let _ = window.update(cx, front);
                loop {
                    mail.next().await;
                    if window.update(cx, front).is_err() {
                        return;
                    }
                }
            })
            .detach();
        });
    drop(own);
}

pub fn options(cx: &mut App) -> WindowOptions {
    let screen = cx.primary_display().map(|d| d.bounds().size);
    let within = |want: f32, has: Option<gpui::Pixels>| {
        px(has.map_or(want, |has| want.min(f32::from(has) * 0.9)))
    };
    let size_ = size(
        within(1360., screen.map(|s| s.width)),
        within(880., screen.map(|s| s.height)),
    );
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size_, cx))),
        window_min_size: Some(size(px(820.), px(560.))),
        titlebar: Some(TitlebarOptions {
            title: Some("AI 生图 · 节点画布".into()),
            ..Default::default()
        }),
        ..Default::default()
    }
}

/// The icon, and a title bar as dark as the rest.
pub fn dress(window: &Window) {
    own_window::dress(window, theme::dark(), include_bytes!("window.png"));
}
