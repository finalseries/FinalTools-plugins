//! The program: what FinalTools asks of it, and its window. There is one, however often it is chosen.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{mpsc, Mutex, PoisonError};
use std::time::Duration;

use ft_plugin_guest::core::protocol::ToPlugin;
use ft_plugin_guest::{Host, Plugin};
use gpui::prelude::*;
use gpui::{
    px, size, App, Application, AsyncApp, Bounds, Global, QuitMode, TitlebarOptions, Window,
    WindowBounds, WindowHandle, WindowOptions,
};
use lang::tr;

use crate::desk::Desk;
use crate::mail::Mail;
use crate::store::Store;
use crate::theme;

/// What another thread asks of the one with the window.
enum Ask {
    /// The plug-in was chosen. Its folder comes with it.
    Show(PathBuf, bool),
    Theme(bool),
    /// The language is another one now.
    Language,
    /// True only if all that was drawn is saved.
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
    fn started(&mut self, host: &mut Host) {
        lang::told(&host.language());
    }

    fn handle(&mut self, message: ToPlugin, _: &[u8], host: &mut Host) {
        // A `close` comes before another `open`: the window stays.
        if let ToPlugin::Open { .. } = message {
            Guest::send(Ask::Show(host.data_dir().into(), host.dark()));
        }
    }

    fn theme(&mut self, dark: bool, _: &mut Host) {
        Guest::send(Ask::Theme(dark));
    }

    fn language(&mut self, language: &str, _: &mut Host) {
        lang::told(language);
        Guest::send(Ask::Language);
    }

    fn quit(&mut self, _: &mut Host) {
        let (tx, rx) = mpsc::channel();
        Guest::send(Ask::Keep(tx));
        // FinalTools waits two seconds.
        match rx.recv_timeout(Duration::from_millis(1700)) {
            Ok(true) => {}
            Ok(false) => eprintln!(
                "{}",
                tr!(
                    "退出时分镜没有存下来",
                    "The board wasn’t saved before quitting"
                )
            ),
            Err(_) => eprintln!(
                "{}",
                tr!(
                    "退出时未能确认分镜是否存下来",
                    "Couldn’t confirm that the board was saved before quitting"
                )
            ),
        }
    }
}

#[derive(Default)]
struct Shown {
    desk: Option<WindowHandle<Desk>>,
    /// It will be there in a moment.
    comes: bool,
}

impl Global for Shown {}

/// Runs the plug-in for FinalTools.
pub fn run() {
    let mail = Mail::default();
    *MAIL.lock().unwrap_or_else(PoisonError::into_inner) = Some(mail.clone());
    std::thread::spawn(|| ft_plugin_guest::run::<Guest>());
    start(mail, |_| ());
}

/// Runs it without FinalTools, for work on it.
pub fn run_alone(folder: PathBuf, dark: bool) {
    start(Mail::default(), move |cx| {
        theme::set_dark(dark);
        open(&folder, false, cx);
    });
}

fn start(mail: Mail<Ask>, first: impl FnOnce(&mut App) + 'static) {
    let platform = gpui_platform_windows::WindowsPlatform::new(false).expect("a screen");
    Application::with_platform(Rc::new(platform))
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx| {
            cx.set_global(Shown::default());
            cx.on_window_closed(|cx, _| cx.global_mut::<Shown>().desk = None)
                .detach();
            first(cx);
            cx.spawn(async move |cx| loop {
                let ask = mail.next().await;
                answer(ask, cx);
            })
            .detach();
        });
}

fn answer(ask: Ask, cx: &mut AsyncApp) {
    cx.update(|cx| {
        let shown = cx.global::<Shown>().desk;
        match ask {
            Ask::Show(folder, dark) => {
                theme::set_dark(dark);
                match shown {
                    Some(desk) => {
                        let _ = desk.update(cx, |_, window, _| window.activate_window());
                    }
                    None if cx.global::<Shown>().comes => {}
                    None => open(&folder, true, cx),
                }
            }
            Ask::Theme(dark) => {
                theme::set_dark(dark);
                if let Some(desk) = shown {
                    let _ = desk.update(cx, |_, window, cx| {
                        dress(window);
                        cx.notify();
                    });
                }
            }
            Ask::Language => {
                if let Some(desk) = shown {
                    let _ = desk.update(cx, |desk, window, cx| {
                        window.set_window_title(title());
                        desk.spoken(cx);
                    });
                }
            }
            Ask::Keep(done) => {
                let kept = shown.is_none_or(|desk| {
                    let kept = desk.update(cx, |desk, _, cx| desk.keep_now(cx));
                    kept.unwrap_or(false)
                });
                let _ = done.send(kept);
            }
        }
    });
}

fn title() -> &'static str {
    tr!("分镜速写板", "Storyboard")
}

/// Opens the window. One that is not `front` leaves the foreground to whoever has it.
fn open(folder: &Path, front: bool, cx: &mut App) {
    cx.global_mut::<Shown>().comes = true;
    let store = Store::new(folder);
    let screen = cx.primary_display().map(|d| d.bounds().size);
    let within = |want: f32, has: Option<gpui::Pixels>| {
        px(has.map_or(want, |has| want.min(f32::from(has) * 0.92)))
    };
    let size_ = size(
        within(1400., screen.map(|s| s.width)),
        within(920., screen.map(|s| s.height)),
    );
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size_, cx))),
        window_min_size: Some(size(px(1000.), px(640.))),
        titlebar: Some(TitlebarOptions {
            title: Some(title().into()),
            ..Default::default()
        }),
        focus: front,
        ..Default::default()
    };
    let window = cx.open_window(options, |window, cx| {
        dress(window);
        let new = store.is_new();
        cx.new(|cx| {
            let mut desk = Desk::new(store, window, cx);
            if new {
                desk.show_example(cx);
            }
            desk
        })
    });
    cx.spawn(async move |cx| {
        let window = window.await.ok();
        cx.update(|cx| {
            *cx.global_mut::<Shown>() = Shown {
                desk: window,
                comes: false,
            };
            if let Some(window) = window.filter(|_| front) {
                let _ = window.update(cx, |_, window, _| window.activate_window());
            }
        });
    })
    .detach();
}

/// The icon, and a title bar as dark as the rest: the system's own setting may be another than FinalTools'.
fn dress(window: &Window) {
    own_window::dress(window, theme::dark(), include_bytes!("window.png"));
}
