//! The program: what FinalTools asks of it, and its window. There is one, however often it is chosen.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Mutex, PoisonError};

use ft_plugin_guest::core::protocol::ToPlugin;
use ft_plugin_guest::{Host, Plugin};
use gpui::prelude::*;
use gpui::{
    px, size, App, Application, AsyncApp, Bounds, Global, QuitMode, TitlebarOptions, Window,
    WindowBounds, WindowHandle, WindowOptions,
};

use lang::Text;

use crate::desk::{Desk, What};
use crate::mail::Mail;
use crate::{clip, theme};

const TITLE: Text = Text::new("图片与视频编辑", "Image & Video Editor");

/// What another thread asks of the one with the window.
enum Ask {
    /// The plug-in was chosen.
    Show(bool),
    Theme(bool),
    /// The language is another one.
    Language,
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
    fn handle(&mut self, message: ToPlugin, _: &[u8], host: &mut Host) {
        // A `close` comes before another `open`: the window stays.
        if let ToPlugin::Open { .. } = message {
            Guest::send(Ask::Show(host.dark()));
        }
    }

    fn started(&mut self, host: &mut Host) {
        lang::told(&host.language());
    }

    fn theme(&mut self, dark: bool, _: &mut Host) {
        Guest::send(Ask::Theme(dark));
    }

    fn language(&mut self, language: &str, _: &mut Host) {
        lang::told(language);
        Guest::send(Ask::Language);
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
pub fn run_alone(dark: bool, file: Option<PathBuf>) {
    start(Mail::default(), move |cx| {
        theme::set_dark(dark);
        open(file, false, cx);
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
            Ask::Show(dark) => {
                theme::set_dark(dark);
                match shown {
                    Some(desk) => {
                        let _ = desk.update(cx, |_, window, _| window.activate_window());
                    }
                    None if cx.global::<Shown>().comes => {}
                    None => open(None, true, cx),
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
                        window.set_window_title(&TITLE);
                        desk.language(cx);
                    });
                }
            }
        }
    });
}

/// Opens the window. One that is not `front` leaves the foreground to whoever has it.
fn open(file: Option<PathBuf>, front: bool, cx: &mut App) {
    cx.global_mut::<Shown>().comes = true;
    let screen = cx.primary_display().map(|d| d.bounds().size);
    let within = |want: f32, has: Option<gpui::Pixels>| {
        px(has.map_or(want, |has| want.min(f32::from(has) * 0.92)))
    };
    let size_ = size(
        within(1180., screen.map(|s| s.width)),
        within(820., screen.map(|s| s.height)),
    );
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size_, cx))),
        window_min_size: Some(size(px(720.), px(480.))),
        titlebar: Some(TitlebarOptions {
            title: Some(TITLE.s().into()),
            ..Default::default()
        }),
        focus: front,
        ..Default::default()
    };
    let window = cx.open_window(options, |window, cx| {
        dress(window);
        cx.new(|cx| {
            let mut desk = Desk::new(clip::pictures(), window, cx);
            if let Some(file) = file {
                desk.open(What::File(file), window, cx);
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
