//! The program: what FinalTools asks of it, and its window.

use std::rc::Rc;
use std::sync::{Mutex, PoisonError};

use ft_plugin_guest::core::protocol::ToPlugin;
use ft_plugin_guest::{Host, Plugin};
use gpui::prelude::*;
use gpui::{
    px, size, App, Application, Bounds, Global, QuitMode, TitlebarOptions, Window, WindowBounds,
    WindowHandle, WindowOptions,
};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};

use crate::book::Book;
use crate::ear::Ear;
use crate::mail::Mail;
use crate::pads::Pads;
use crate::view::{Tools, View};
use crate::{demo, theme};

pub const TITLE: &str = "键鼠手柄检测";

/// What another thread asks of the one with the window.
enum Ask {
    /// The plug-in was chosen, and FinalTools is dark or not.
    Show(bool),
    Theme(bool),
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

    fn theme(&mut self, dark: bool, _: &mut Host) {
        Guest::send(Ask::Theme(dark));
    }
}

/// The one window there is.
struct Shown(WindowHandle<View>);

impl Global for Shown {}

/// Runs the plug-in for FinalTools.
pub fn run() {
    let mail = Mail::default();
    *MAIL.lock().unwrap_or_else(PoisonError::into_inner) = Some(mail.clone());
    std::thread::spawn(|| ft_plugin_guest::run::<Guest>());
    start(mail, |_| ());
}

/// Runs it without FinalTools, for work on it. `look` is a view with made-up contents, that listens to nothing.
pub fn run_alone(dark: bool, look: Option<String>) {
    start(Mail::default(), move |cx| {
        theme::set_dark(dark);
        open(look, cx);
    });
}

fn start(mail: Mail<Ask>, first: impl FnOnce(&mut App) + 'static) {
    let platform = gpui_platform_windows::WindowsPlatform::new(false).expect("a screen");
    Application::with_platform(Rc::new(platform))
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx| {
            cx.set_reduce_motion(!moves());
            first(cx);
            cx.spawn(async move |cx| loop {
                let ask = mail.next().await;
                cx.update(|cx| answer(ask, cx));
            })
            .detach();
        });
}

fn answer(ask: Ask, cx: &mut App) {
    let shown = cx.try_global::<Shown>().map(|s| s.0);
    match ask {
        Ask::Show(dark) => {
            theme::set_dark(dark);
            let there = shown.map(|w| w.update(cx, |_, window, _| window.activate_window()));
            if !there.is_some_and(|w| w.is_ok()) {
                open(None, cx);
            }
        }
        Ask::Theme(dark) => {
            theme::set_dark(dark);
            if let Some(shown) = shown {
                let _ = shown.update(cx, |_, window, cx| {
                    dress(window);
                    cx.notify();
                });
            }
        }
    }
}

fn open(look: Option<String>, cx: &mut App) {
    let bounds = Bounds::centered(None, size(px(940.), px(620.)), cx);
    let made_up = look.is_some();
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(800.), px(560.))),
        titlebar: Some(TitlebarOptions {
            title: Some(TITLE.into()),
            appears_transparent: true,
            ..Default::default()
        }),
        focus: !made_up,
        ..Default::default()
    };
    let window = cx.open_window(options, move |window, cx| {
        dress(window);
        let book = Book::default();
        if let Some(look) = &look {
            demo::fill(&book, look);
        }
        let tools = match made_up {
            true => Tools::default(),
            false => tools(&book),
        };
        cx.new(|cx| View::new(book, tools, look.as_deref(), window, cx))
    });
    cx.spawn(async move |cx| {
        if let Ok(window) = window.await {
            cx.update(|cx| {
                cx.set_global(Shown(window));
                if !made_up {
                    let _ = window.update(cx, |_, window, _| window.activate_window());
                }
            });
        }
    })
    .detach();
}

/// The threads that listen. They end with the window.
fn tools(book: &Book) -> Tools {
    let ear = Ear::new(book.clone());
    let pads = Rc::new(Pads::new(book.clone()));
    let shaking = pads.clone();
    Tools {
        front: Rc::new(move |window, front| {
            let own = handle_of(window).filter(|_| front);
            if let Some(ear) = &ear {
                ear.front(own);
            }
            pads.front(own.is_some());
        }),
        shake: Rc::new(move |slot, side| shaking.shake(slot, side)),
    }
}

fn handle_of(window: &Window) -> Option<HWND> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(HWND(handle.hwnd.get() as _)),
        _ => None,
    }
}

/// Whether the person has Windows' animations on.
fn moves() -> bool {
    use windows::core::BOOL;
    use windows::Win32::UI::WindowsAndMessaging::*;
    let mut on = BOOL(1);
    let to = Some((&raw mut on).cast());
    let how = SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0);
    // SAFETY: the setting is a BOOL, which outlives the call.
    let _ = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, to, how) };
    on.as_bool()
}

/// The icon, and a frame as dark as the rest: the system's own setting may be another than FinalTools'.
fn dress(window: &Window) {
    use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
    use windows::Win32::UI::WindowsAndMessaging::*;

    let Some(hwnd) = handle_of(window) else {
        return;
    };
    let dark = i32::from(theme::dark());
    // SAFETY: the window is this thread's and lives; the picture and the number outlive the calls that read them. The
    // icon is made once for a window and ends with the process.
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const dark).cast(),
            size_of_val(&dark) as u32,
        );
        let has = SendMessageW(hwnd, WM_GETICON, Some(WPARAM(ICON_BIG as usize)), None);
        if has.0 == 0 {
            let png = include_bytes!("window.png");
            let icon = CreateIconFromResourceEx(png, true, 0x0003_0000, 0, 0, LR_DEFAULTCOLOR);
            if let Ok(icon) = icon {
                for which in [ICON_BIG, ICON_SMALL] {
                    let icon = LPARAM(icon.0 as isize);
                    SendMessageW(hwnd, WM_SETICON, Some(WPARAM(which as usize)), Some(icon));
                }
            }
        }
    }
}
