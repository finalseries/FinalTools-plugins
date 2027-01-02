//! The program: what FinalTools asks of it, and its window, which stands in FinalTools' panel. A FinalTools from before it had a
//! place for one gets a window like any other.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Mutex, PoisonError};

use ft_plugin_guest::core::protocol::{Level, ToPlugin};
use ft_plugin_guest::core::ui::{Event, Kind, Node, Tree};
use ft_plugin_guest::{Host, Plugin, Remote};
use gpui::prelude::*;
use gpui::{
    px, size, App, Application, Bounds, Global, QuitMode, TitlebarOptions,
    WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowKind, WindowOptions,
};
use lang::{tr, Text};

use crate::book::Book;
use crate::ear::Ear;
use crate::mail::Mail;
use crate::pads::Pads;
use crate::view::{Panel, Tools, View, PANEL};
use crate::win::{self, Place};
use crate::{demo, theme};

pub const TITLE: Text = Text::new("键鼠手柄检测", "Input Test");

/// What another thread asks of the one with the window.
enum Ask {
    /// The plug-in was chosen, and FinalTools is dark or not. With a panel for its window, the way to it.
    Show(bool, Option<Remote>),
    Theme(bool),
    /// The person changed it: all that is shown is drawn in it.
    Language,
    /// A key that FinalTools had no use for.
    Key(Event),
    /// The panel was closed.
    Leave,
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
        match message {
            // Without a panel a `close` comes before another `open`: the window stays.
            ToPlugin::Open { .. } => {
                let panel = host.is_hosted().then(|| host.remote());
                Guest::send(Ask::Show(host.dark(), panel));
            }
            ToPlugin::Event {
                event: event @ Event::Key { .. },
            } => Guest::send(Ask::Key(event)),
            ToPlugin::Close if host.is_hosted() => Guest::send(Ask::Leave),
            _ => {}
        }
    }

    fn started(&mut self, host: &mut Host) {
        lang::told(&host.language());
    }

    fn language(&mut self, language: &str, _: &mut Host) {
        lang::told(language);
        Guest::send(Ask::Language);
    }

    fn theme(&mut self, dark: bool, _: &mut Host) {
        Guest::send(Ask::Theme(dark));
    }
}

/// Installed before the asynchronous open starts. None while it is in flight.
struct Shown(Option<WindowHandle<View>>);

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
        open(look, None, cx);
    });
}

fn start(mail: Mail<Ask>, first: impl FnOnce(&mut App) + 'static) {
    let Ok(platform) = gpui_platform_windows::WindowsPlatform::new(false) else {
        return open_failed();
    };
    Application::with_platform(Rc::new(platform))
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx| {
            cx.set_reduce_motion(!win::moves());
            first(cx);
            cx.spawn(async move |cx| loop {
                let ask = mail.next().await;
                cx.update(|cx| answer(ask, cx));
            })
            .detach();
        });
}

fn answer(ask: Ask, cx: &mut App) {
    let shown = cx.try_global::<Shown>().and_then(|s| s.0);
    match ask {
        Ask::Show(dark, panel) => {
            theme::set_dark(dark);
            let there = shown.filter(|_| panel.is_none());
            let there = there.map(|w| w.update(cx, |_, window, _| window.activate_window()));
            if !there.is_some_and(|w| w.is_ok()) {
                open(None, panel, cx);
            }
        }
        Ask::Key(key) => {
            if let Some(shown) = shown {
                let _ = shown.update(cx, |view, window, cx| view.pressed(&key, window, cx));
            }
        }
        // The program ends with its window.
        Ask::Leave => match shown {
            Some(shown) => {
                let _ = shown.update(cx, |_, window, _| window.remove_window());
            }
            None => cx.quit(),
        },
        Ask::Language => {
            if let Some(shown) = shown {
                let _ = shown.update(cx, |view, window, cx| {
                    if !view.is_in_panel() {
                        window.set_window_title(&TITLE);
                    }
                    cx.notify();
                });
            }
        }
        Ask::Theme(dark) => {
            theme::set_dark(dark);
            if let Some(shown) = shown {
                let _ = shown.update(cx, |view, window, cx| {
                    if !view.is_in_panel() {
                        own_window::dress(window, dark, include_bytes!("window.png"));
                    }
                    cx.notify();
                });
            }
        }
    }
}

fn open(look: Option<String>, panel: Option<Remote>, cx: &mut App) {
    if cx.try_global::<Shown>().is_some_and(|s| s.0.is_none()) {
        return;
    }
    cx.set_global(Shown(None));
    let made_up = look.is_some();
    let in_panel = panel.is_some();
    // For a picture of the panel, without a FinalTools.
    let bare = look.as_ref().is_some_and(|l| l.contains("panel"));
    let wide = if bare || in_panel {
        PANEL
    } else {
        (940., 620.)
    };
    let bounds = Bounds::centered(None, size(px(wide.0), px(wide.1)), cx);
    let lost = panel.clone();
    let options = if in_panel {
        stands(bounds)
    } else {
        framed(bounds, made_up, bare)
    };
    let window = cx.open_window(options, move |window, cx| {
        if !in_panel {
            own_window::dress(window, theme::dark(), include_bytes!("window.png"));
        }
        let book = Book::default();
        if let Some(look) = &look {
            demo::fill(&book, look);
        }
        let tools = match panel {
            _ if made_up => Tools {
                panel: bare.then(Panel::default),
                ..Tools::default()
            },
            panel => tools(&book, panel, window),
        };
        cx.new(|cx| View::new(book, tools, look.as_deref(), window, cx))
    });
    cx.spawn(async move |cx| match window.await {
        Ok(window) => cx.update(|cx| {
            cx.set_global(Shown(Some(window)));
            if !made_up && !in_panel {
                let _ = window.update(cx, |_, window, _| window.activate_window());
            }
        }),
        Err(_) => {
            cx.update(|cx| cx.remove_global::<Shown>());
            if let Some(remote) = lost {
                remote.notify(
                    tr!(
                        "没能打开检测，请再试一次",
                        "Couldn’t open the test. Try again."
                    ),
                    Level::Warning,
                );
                remote.close();
            } else {
                open_failed();
                cx.update(|cx| cx.quit());
            }
        }
    })
    .detach();
}

/// A window of its own.
fn framed(bounds: Bounds<gpui::Pixels>, made_up: bool, bare: bool) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(800.), px(560.))),
        titlebar: (!bare).then(|| TitlebarOptions {
            title: Some(TITLE.s().into()),
            appears_transparent: true,
            ..Default::default()
        }),
        focus: !made_up,
        ..Default::default()
    }
}

/// Without a frame or a ground: FinalTools' own shows through. It is shown, placed and hidden by FinalTools.
fn stands(bounds: Bounds<gpui::Pixels>) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: None,
        focus: false,
        show: false,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        window_background: WindowBackgroundAppearance::Transparent,
        // It is never active, and as lively as one that is.
        inactive_frame_interval: None,
        ..Default::default()
    }
}

fn open_failed() {
    use windows::core::HSTRING;
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR};
    let says = HSTRING::from(tr!(
        "无法打开检测窗口，请重新启动插件",
        "Couldn’t open the test window. Restart the extension."
    ));
    let title = HSTRING::from(TITLE.s());
    // SAFETY: both strings are there for the call, and the application has no window yet.
    unsafe {
        MessageBoxW(None, &says, &title, MB_ICONERROR);
    }
}

/// The threads that listen. They end with the window.
fn tools(book: &Book, panel: Option<Remote>, window: &gpui::Window) -> Tools {
    let ear = Ear::new(book.clone());
    if ear.is_none() {
        book.warn(Some(Text::new(
            "无法启动键鼠检测，系统快捷键仍然有效",
            "Couldn’t start the keyboard and mouse test. System shortcuts still work",
        )));
    }
    let pads = Rc::new(Pads::new(book.clone()));
    let shaking = pads.clone();
    // Where the test has the keyboard, which for one in the panel is known once FinalTools has put it there.
    let place: Rc<Cell<Option<Place>>> = Rc::default();
    let hosted = panel.is_some();
    let at = place.clone();
    let front = move |window: &gpui::Window, front: bool| {
        let own = win::handle_of(window).map(|own| Place::new(own, own));
        let place = if hosted { at.get() } else { own };
        let place = place.filter(|_| front);
        if let Some(ear) = &ear {
            ear.front(place);
        }
        pads.front(place);
    };
    Tools {
        front: Rc::new(front),
        shake: Rc::new(move |slot, side| shaking.shake(slot, side)),
        panel: panel.map(|remote| in_panel(remote, place, window)),
    }
}

fn in_panel(remote: Remote, place: Rc<Cell<Option<Place>>>, window: &gpui::Window) -> Panel {
    let own = win::stand(window);
    let told = remote.clone();
    Panel {
        holds: Rc::new(move |window| {
            if !place.get().is_some_and(Place::holds) {
                place.set(win::handle_of(window).and_then(win::stands_in));
            }
            place.get().is_some()
        }),
        tell: Rc::new(move |keys| {
            let Some(window) = own else {
                return;
            };
            told.ui(Tree {
                root: Node {
                    id: "window".into(),
                    kind: Kind::Window {
                        window,
                        height: PANEL.1 as u32,
                        back: false,
                        keys,
                        action: None,
                    },
                },
            });
        }),
        come: Rc::new(move || remote.front()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    #[gpui::test]
    fn a_second_open_waits_for_the_first_window(cx: &mut TestAppContext) {
        cx.update(|cx| {
            open(Some("none".into()), None, cx);
            open(Some("none".into()), None, cx);
        });
        cx.run_until_parked();
        assert_eq!(cx.windows().len(), 1);
        cx.update(|cx| assert!(cx.global::<Shown>().0.is_some()));
    }
}
