//! The program: what FinalTools asks of it, and its window. There is one, however often it is chosen.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, PoisonError};
use std::time::Duration;

use ft_plugin_guest::core::protocol::{RecordOutcome, RequestId, ToPlugin};
use ft_plugin_guest::core::settings::{Page, Value};
use ft_plugin_guest::{Host, Plugin};
use gpui::prelude::*;
use gpui::{
    px, size, App, Application, AsyncApp, Bounds, ClipboardItem, QuitMode, TitlebarOptions, Window,
    WindowBounds, WindowHandle, WindowOptions,
};

use super::book::{self, Book};
use super::desk::Desk;
use super::graph::Draw;
use super::mail::Mail;
use super::page::Settings;
use super::work::Ways;
use super::{net, theme};
use crate::api::Lane;
use crate::before::Before;
use crate::codex::Codex;
use crate::wallet::Safe;

/// What another thread asks of the one with the window.
pub enum Ask {
    /// The plug-in was chosen.
    Show {
        ways: Ways,
        dark: bool,
        /// FinalTools has a page for who pays ([`super::page`]).
        apart: bool,
    },
    /// What was typed behind the plug-in's name.
    Typed(String),
    Theme(bool),
    /// FinalTools is in another language now.
    Language,
    /// True only if the canvas is saved.
    Keep(mpsc::Sender<bool>),
    /// What there is to pay with was changed.
    Wallet,
    /// This one can pay from now on.
    Pays(Ways, Lane),
    /// The person wants this page, and this in the clipboard for it.
    Browse(&'static str, Option<String>),
    /// Nobody looks at the settings any more.
    Unlooked,
}

static MAIL: Mutex<Option<Mail<Ask>>> = Mutex::new(None);
/// The person looks at the settings, which are gone with the program: it goes on for them when its window is closed.
static LOOKED_AT: AtomicBool = AtomicBool::new(false);

/// What FinalTools talks to, on a thread of its own.
#[derive(Default)]
struct Guest(Option<Arc<Settings>>);

impl Guest {
    fn send(ask: Ask) {
        if let Some(mail) = &*MAIL.lock().unwrap_or_else(PoisonError::into_inner) {
            mail.send(ask);
        }
    }

    fn own(&mut self, host: &Host) -> Arc<Settings> {
        let new = || Settings::new(ways(host.data_dir()), Guest::send);
        self.0.get_or_insert_with(new).clone()
    }

    /// What a version with a panel left with FinalTools is taken over, whatever is opened first.
    fn begin(&mut self, record: Option<RecordOutcome>, bytes: &[u8], host: &Host) -> Arc<Settings> {
        let own = self.own(host);
        let old = matches!(record, Some(RecordOutcome::Data { .. }));
        if old && take_over(bytes, own.ways()) {
            // Who signs out here is not to be signed in there.
            host.save(RequestId(0), &[]);
        }
        own
    }
}

impl Plugin for Guest {
    fn started(&mut self, host: &mut Host) {
        lang::told(&host.language());
    }

    fn language(&mut self, language: &str, _: &mut Host) {
        lang::told(language);
        if let Some(own) = &self.0 {
            own.show();
        }
        Guest::send(Ask::Language);
    }

    fn handle(&mut self, message: ToPlugin, payload: &[u8], host: &mut Host) {
        match message {
            // A `close` comes before another `open`: the window stays.
            ToPlugin::Open { record, .. } => {
                let own = self.begin(record, payload, host);
                Guest::send(Ask::Show {
                    ways: own.ways().clone(),
                    dark: host.dark(),
                    apart: host.takes_settings(),
                });
            }
            ToPlugin::Input { text } => Guest::send(Ask::Typed(text)),
            _ => {}
        }
    }

    fn settings_open(&mut self, record: Option<RecordOutcome>, bytes: &[u8], host: &mut Host) {
        LOOKED_AT.store(true, Ordering::SeqCst);
        self.begin(record, bytes, host)
            .looked_at(Some(host.remote()));
    }

    fn settings(&mut self, host: &mut Host) -> Page {
        self.own(host).page()
    }

    fn changed(&mut self, id: &str, value: Value, host: &mut Host) -> Result<(), String> {
        self.own(host).set(id, &value)
    }

    fn settings_closed(&mut self, host: &mut Host) {
        self.own(host).looked_at(None);
        LOOKED_AT.store(false, Ordering::SeqCst);
        Guest::send(Ask::Unlooked);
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
fn take_over(record: &[u8], ways: &Ways) -> bool {
    let Some(before) = Before::read(record) else {
        return false;
    };
    let old = before.wallet;
    let took = ways.safe.change(|new| {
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
    let book = &ways.book;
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
    let ways = ways(&folder);
    mail.send(Ask::Show {
        ways,
        dark,
        apart: false,
    });
    start(mail);
}

/// Until the window is closed, and nobody looks at the settings either.
fn start(mail: Mail<Ask>) {
    let platform = gpui_platform_windows::WindowsPlatform::new(false).expect("a screen");
    Application::with_platform(Rc::new(platform))
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            cx.on_window_closed(|cx, _| leave(cx)).detach();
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

fn leave(cx: &mut App) {
    if cx.windows().is_empty() && !LOOKED_AT.load(Ordering::SeqCst) {
        cx.quit();
    }
}

async fn answer(ask: Ask, own: &mut Option<WindowHandle<Desk>>, cx: &mut AsyncApp) {
    let there = *own;
    match ask {
        Ask::Show { ways, dark, apart } => {
            theme::set_dark(dark);
            let front = |desk: &mut Desk, window: &mut Window, cx: &mut Context<Desk>| {
                desk.front(window, cx);
            };
            if there.is_some_and(|w| w.update(cx, front).is_ok()) {
                return;
            }
            let window = cx.update(|cx| {
                cx.set_reduce_motion(!own_window::hosted::moves());
                let options = options(cx);
                cx.open_window(options, move |window, cx| {
                    cx.new(|cx| Desk::new(ways, apart, window, cx))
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
        Ask::Language => {
            let _ = there.map(|w| w.update(cx, |desk, window, cx| desk.say_again(window, cx)));
        }
        Ask::Keep(done) => {
            // Without a window there is nothing to save.
            let kept = there.and_then(|w| w.update(cx, |desk, _, cx| desk.keep_latest(cx)).ok());
            let _ = done.send(kept.unwrap_or(true));
        }
        Ask::Wallet => {
            let _ = there.map(|w| w.update(cx, |desk, _, cx| desk.wallet_changed(cx)));
        }
        Ask::Pays(ways, lane) => {
            let told = there.map(|w| w.update(cx, |desk, _, cx| desk.can_pay_now(lane, cx)));
            if !matches!(told, Some(Ok(()))) {
                settle(&ways, lane);
            }
        }
        Ask::Browse(page, copied) => cx.update(|cx| {
            if let Some(copied) = copied {
                cx.write_to_clipboard(ClipboardItem::new_string(copied));
            }
            cx.open_url(page);
        }),
        // Without a window yet FinalTools ends it, or opens one.
        Ask::Unlooked => {
            if there.is_some() {
                cx.update(leave);
            }
        }
    }
}

/// The next drawing is `lane`'s, unless who pays for it can: the window sees to that while there is one.
fn settle(ways: &Ways, lane: Lane) {
    let mut kept = ways.book.kept();
    let mut draw = kept.draw.take().unwrap_or_default();
    if ways.safe.load().auth(draw.lane).is_err() {
        draw.pay_with(lane);
        kept.draw = Some(draw);
        let _ = ways.book.keep(&kept);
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

/// The name of the window.
pub fn title() -> &'static str {
    lang::tr!("AI 生图", "AI Images")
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
            title: Some(title().into()),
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
    use crate::before::tests::record;
    use crate::wallet::tests::{session, Folder};

    #[test]
    fn what_the_panel_kept_is_taken_over_and_nothing_newer_is_lost() {
        let folder = Folder::new();
        let old = r#"{"v":2,"lane":"gemini","session":{"access":"a","refresh":"r","account":"acc"},"key":"sk-old","model":"","size":"3:4","quality":"","gemini_key":"AIza-old","gemini_model":"gemini-3-pro-image","resolution":"4K","entries":[]}"#;
        let ways = ways(&folder.0);
        assert!(take_over(&record(old), &ways));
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
        assert!(take_over(&record(old), &ways));
        let wallet = safe.load();
        assert_eq!((wallet.session, &*wallet.key), (Some(session(1)), "sk-old"));
        // It stays with FinalTools then.
        assert!(!take_over(b"of a later version", &ways));
        std::fs::remove_dir_all(&folder.0).unwrap();
        assert!(!take_over(&record(old), &ways));
    }

    #[test]
    fn who_can_pay_first_draws_next_and_changes_nothing_later() {
        let folder = Folder::new();
        let ways = Ways {
            safe: Safe::new(&folder.0),
            ..ways(&folder.0)
        };
        let next = || ways.book.kept().draw.map(|d| d.lane);
        ways.safe
            .change(|w| w.gemini_key = "AIza12345678".into())
            .unwrap();
        settle(&ways, Lane::Gemini);
        assert_eq!(next(), Some(Lane::Gemini));
        ways.safe.change(|w| w.key = "sk-12345678".into()).unwrap();
        settle(&ways, Lane::Key);
        assert_eq!(next(), Some(Lane::Gemini));
    }
}
