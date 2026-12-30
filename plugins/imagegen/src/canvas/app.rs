//! The program: what FinalTools asks of it, and its window. There is one, however often it is chosen.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{mpsc, Arc, Mutex, PoisonError};
use std::time::Duration;

use ft_plugin_guest::core::protocol::{RecordOutcome, RequestId, ToPlugin};
use ft_plugin_guest::{Host, Plugin};
use gpui::prelude::*;
use gpui::{
    px, size, App, Application, AsyncApp, Bounds, QuitMode, TitlebarOptions, Window, WindowBounds,
    WindowHandle, WindowOptions,
};

use super::book::{self, Book};
use super::desk::Desk;
use super::graph::Draw;
use super::mail::Mail;
use super::work::Ways;
use super::{net, theme};
use crate::before::Before;
use crate::codex::Codex;
use crate::wallet::Safe;

/// What another thread asks of the one with the window.
enum Ask {
    /// The plug-in was chosen. Its folder comes with it, and whether FinalTools is dark.
    Show(PathBuf, bool),
    /// What was typed behind the plug-in's name.
    Typed(String),
    Theme(bool),
    /// True only if the canvas is saved.
    Keep(mpsc::Sender<bool>),
}

static MAIL: Mutex<Option<Mail<Ask>>> = Mutex::new(None);

/// What FinalTools talks to, on a thread of its own.
#[derive(Default)]
struct Guest;

impl Guest {
    fn send(ask: Ask) {
        if let Some(mail) = &*MAIL.lock().unwrap_or_else(PoisonError::into_inner) {
            mail.send(ask);
        }
    }
}

impl Plugin for Guest {
    fn handle(&mut self, message: ToPlugin, payload: &[u8], host: &mut Host) {
        match message {
            // A `close` comes before another `open`: the window stays.
            ToPlugin::Open { record, .. } => {
                let old = matches!(record, Some(RecordOutcome::Data { .. }));
                if old && take_over(payload, host.data_dir()) {
                    // Who signs out here is not to be signed in there.
                    host.save(RequestId(0), &[]);
                }
                Guest::send(Ask::Show(host.data_dir().into(), host.dark()));
            }
            ToPlugin::Input { text } => Guest::send(Ask::Typed(text)),
            _ => {}
        }
    }

    fn theme(&mut self, dark: bool, _: &mut Host) {
        Guest::send(Ask::Theme(dark));
    }

    fn quit(&mut self, _: &mut Host) {
        let (tx, rx) = mpsc::channel();
        Guest::send(Ask::Keep(tx));
        // FinalTools waits two seconds.
        if rx.recv_timeout(Duration::from_millis(1700)) != Ok(true) {
            eprintln!("the canvas was not saved at the end");
        }
    }
}

/// Moves what a version with a panel left with FinalTools into the plug-in's own folder. Whether it is there now.
fn take_over(record: &[u8], folder: &Path) -> bool {
    let Some(before) = Before::read(record) else {
        return false;
    };
    let old = before.wallet;
    let took = Safe::new(folder).change(|new| {
        if new.session.is_none() {
            new.session = old.session;
        }
        for (new, old) in [
            (&mut new.key, old.key),
            (&mut new.gemini_key, old.gemini_key),
        ] {
            if new.is_empty() {
                *new = old;
            }
        }
    });
    let book = Book::new(folder);
    let mut kept = book.kept();
    if kept.draw.is_none() {
        let params = before.settings.params(before.lane);
        let mut draw = Draw {
            quality: params.quality,
            shape: before.settings.shape,
            ..Draw::default()
        };
        draw.take_model(before.lane, &params.model);
        kept.draw = Some(draw);
        let _ = book.keep(&kept);
    }
    took.is_ok()
}

/// Runs the plug-in for FinalTools.
pub fn run() {
    let mail = Mail::default();
    *MAIL.lock().unwrap_or_else(PoisonError::into_inner) = Some(mail.clone());
    std::thread::spawn(|| ft_plugin_guest::run::<Guest>());
    start(mail);
}

/// Runs it without FinalTools, for work on it.
pub fn run_alone(folder: PathBuf, dark: bool) {
    let mail = Mail::default();
    mail.send(Ask::Show(folder, dark));
    start(mail);
}

/// Until the window is closed.
fn start(mail: Mail<Ask>) {
    let platform = gpui_platform_windows::WindowsPlatform::new(false).expect("a screen");
    Application::with_platform(Rc::new(platform))
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx| {
            cx.spawn(async move |cx| {
                let mut own: Option<WindowHandle<Desk>> = None;
                loop {
                    let ask = mail.next().await;
                    answer(ask, &mut own, cx).await;
                }
            })
            .detach();
        });
}

async fn answer(ask: Ask, own: &mut Option<WindowHandle<Desk>>, cx: &mut AsyncApp) {
    let there = *own;
    match ask {
        Ask::Show(folder, dark) => {
            theme::set_dark(dark);
            let front = |desk: &mut Desk, window: &mut Window, cx: &mut Context<Desk>| {
                desk.front(window, cx);
            };
            if there.is_some_and(|w| w.update(cx, front).is_ok()) {
                return;
            }
            let window = cx.update(|cx| {
                cx.set_reduce_motion(!own_window::hosted::moves());
                let (ways, options) = (ways(&folder), options(cx));
                cx.open_window(options, |window, cx| {
                    cx.new(|cx| Desk::new(ways, window, cx))
                })
            });
            match window.await {
                Ok(window) => {
                    let _ = window.update(cx, front);
                    *own = Some(window);
                }
                // Chosen again it is another process, which may have more luck.
                Err(why) => {
                    eprintln!("no window: {why}");
                    cx.update(|cx| cx.quit());
                }
            }
        }
        Ask::Typed(text) => {
            let _ = there.map(|w| w.update(cx, |desk, _, cx| desk.write(&text, cx)));
        }
        Ask::Theme(dark) => {
            theme::set_dark(dark);
            let _ = there.map(|w| {
                w.update(cx, |_, window, cx| {
                    dress(window);
                    cx.notify();
                })
            });
        }
        Ask::Keep(done) => {
            // Without a window there is nothing to save.
            let kept = there.and_then(|w| w.update(cx, |desk, _, cx| desk.keep_latest(cx)).ok());
            let _ = done.send(kept.unwrap_or(true));
        }
    }
}

fn ways(folder: &Path) -> Ways {
    Ways {
        post: Arc::new(net::post),
        safe: Safe::new(folder).with(Codex::here(folder)),
        book: Book::new(folder),
        downloads: book::downloads(),
        second: Duration::from_secs(1),
    }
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
            title: Some("AI 生图".into()),
            ..Default::default()
        }),
        ..Default::default()
    }
}

/// The icon, and a title bar as dark as the rest.
pub fn dress(window: &Window) {
    own_window::dress(window, theme::dark(), include_bytes!("window.png"));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::Lane;
    use crate::before::tests::record;
    use crate::wallet::tests::{session, Folder};

    #[test]
    fn what_the_panel_kept_is_taken_over_and_nothing_newer_is_lost() {
        let folder = Folder::new();
        let old = r#"{"v":2,"lane":"gemini","session":{"access":"a","refresh":"r","account":"acc"},"key":"sk-old","model":"","size":"3:4","quality":"","gemini_key":"AIza-old","gemini_model":"gemini-3-pro-image","resolution":"4K","entries":[]}"#;
        assert!(take_over(&record(old), &folder.0));
        let (safe, book) = (Safe::new(&folder.0), Book::new(&folder.0));
        let wallet = safe.load();
        assert_eq!((&*wallet.key, &*wallet.gemini_key), ("sk-old", "AIza-old"));
        assert_eq!(wallet.session.unwrap().access, "a");
        let draw = book.kept().draw.unwrap();
        assert_eq!(
            (draw.lane, &*draw.model),
            (Lane::Gemini, "gemini-3-pro-image")
        );
        assert_eq!((&*draw.quality, &*draw.shape), ("4K", "3:4"));

        safe.change(|w| (w.session, w.key) = (Some(session(1)), String::new()))
            .unwrap();
        assert!(take_over(&record(old), &folder.0));
        let wallet = safe.load();
        assert_eq!((wallet.session, &*wallet.key), (Some(session(1)), "sk-old"));
        // It stays with FinalTools then.
        assert!(!take_over(b"of a later version", &folder.0));
        std::fs::remove_dir_all(&folder.0).unwrap();
        assert!(!take_over(&record(old), &folder.0));
    }
}
