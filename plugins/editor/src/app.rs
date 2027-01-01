//! The program: what FinalTools asks of it, and its windows.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{mpsc, Mutex, PoisonError};
use std::time::Duration;

use ft_plugin_guest::core::protocol::ToPlugin;
use ft_plugin_guest::{Host, Plugin};
use gpui::prelude::*;
use gpui::{
    px, size, App, Application, AsyncApp, Bounds, Global, Pixels, Point, QuitMode, TitlebarOptions,
    Window, WindowBounds, WindowHandle, WindowOptions,
};

use lang::tr;
use windows::Win32::Foundation::{HWND, POINT};

use crate::desk::{Begin, Desk};
use crate::mail::Mail;
use crate::store::Store;
use crate::{pictures, theme};

/// What another thread asks of the one with the windows.
enum Ask {
    /// The plug-in was chosen. Its folder comes with it.
    Show(PathBuf, bool),
    Theme(bool),
    /// The interface is in another language.
    Language,
    /// True only if every window kept its latest changes.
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
    fn handle(&mut self, message: ToPlugin, _: &[u8], host: &mut Host) {
        // A `close` comes before another `open`: the windows stay.
        if let ToPlugin::Open { .. } = message {
            Guest::send(Ask::Show(host.data_dir().into(), host.dark()));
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

    fn quit(&mut self, _: &mut Host) {
        let (tx, rx) = mpsc::channel();
        Guest::send(Ask::Keep(tx));
        // FinalTools waits two seconds.
        match rx.recv_timeout(Duration::from_millis(1700)) {
            Ok(true) => {}
            Ok(false) => eprintln!(
                "{}",
                tr!(
                    "退出时有草稿未能保存",
                    "Some drafts couldn’t be saved before quitting"
                )
            ),
            Err(_) => eprintln!(
                "{}",
                tr!(
                    "退出时未能确认草稿是否保存",
                    "Couldn’t confirm that drafts were saved before quitting"
                )
            ),
        }
    }
}

/// What all windows share.
pub struct Shared {
    pub store: Store,
    /// Leaves the foreground to whoever has it, for work on the plug-in.
    quiet: bool,
    pub desks: Vec<WindowHandle<Desk>>,
}

impl Global for Shared {}

impl Shared {
    #[cfg(test)]
    pub fn set(store: Store, cx: &mut App) {
        let desks = Vec::new();
        cx.set_global(Shared {
            store,
            quiet: true,
            desks,
        });
    }
}

/// Runs the plug-in for FinalTools.
pub fn run() {
    let mail = Mail::default();
    *MAIL.lock().unwrap_or_else(PoisonError::into_inner) = Some(mail.clone());
    std::thread::spawn(|| ft_plugin_guest::run::<Guest>());
    start(mail, |_| ());
}

/// Runs it without FinalTools, for work on it.
pub fn run_alone(folder: PathBuf, dark: bool, files: Vec<PathBuf>) {
    start(Mail::default(), move |cx| {
        theme::set_dark(dark);
        share(&folder, true, cx);
        if files.is_empty() {
            open(Begin::Start, cx);
        }
        for file in files {
            open(Begin::File(file), cx);
        }
    });
}

fn start(mail: Mail<Ask>, first: impl FnOnce(&mut App) + 'static) {
    let platform = gpui_platform_windows::WindowsPlatform::new(false).expect("a screen");
    Application::with_platform(Rc::new(platform))
        .with_assets(pictures::Pictures)
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx| {
            cx.on_window_closed(|cx, id| {
                if cx.has_global::<Shared>() {
                    let desks = &mut cx.global_mut::<Shared>().desks;
                    desks.retain(|d| d.window_id() != id);
                }
            })
            .detach();
            first(cx);
            cx.spawn(async move |cx| loop {
                let ask = mail.next().await;
                answer(ask, cx);
            })
            .detach();
        });
}

fn share(folder: &Path, quiet: bool, cx: &mut App) {
    if !cx.has_global::<Shared>() {
        cx.set_global(Shared {
            store: Store::new(folder),
            quiet,
            desks: Vec::new(),
        });
    }
}

fn answer(ask: Ask, cx: &mut AsyncApp) {
    cx.update(|cx| match ask {
        Ask::Show(folder, dark) => {
            theme::set_dark(dark);
            share(&folder, false, cx);
            let last = cx.active_window();
            let desks = cx.global::<Shared>().desks.clone();
            let last = desks
                .iter()
                .find(|d| last.is_some_and(|l| l.window_id() == d.window_id()));
            match last.or(desks.last()) {
                Some(desk) => {
                    let _ = desk.update(cx, |_, window, _| window.activate_window());
                }
                None => open(Begin::Start, cx),
            }
        }
        Ask::Theme(dark) => {
            theme::set_dark(dark);
            let Some(shared) = cx.try_global::<Shared>() else {
                return;
            };
            for desk in shared.desks.clone() {
                let _ = desk.update(cx, |desk, window, cx| desk.retint(window, cx));
            }
        }
        Ask::Language => {
            let Some(shared) = cx.try_global::<Shared>() else {
                return;
            };
            for desk in shared.desks.clone() {
                let _ = desk.update(cx, |desk, window, cx| desk.reword(window, cx));
            }
        }
        Ask::Keep(done) => {
            let mut kept = true;
            if cx.has_global::<Shared>() {
                for desk in cx.global::<Shared>().desks.clone() {
                    kept &= desk
                        .update(cx, |desk, _, cx| desk.keep_latest(cx))
                        .unwrap_or(false);
                }
            }
            let _ = done.send(kept);
        }
    });
}

#[cfg(test)]
#[gpui::test]
fn a_theme_before_the_first_window_needs_no_store(cx: &mut gpui::TestAppContext) {
    let mut app = cx.to_async();
    answer(Ask::Theme(true), &mut app);
    assert!(theme::dark());
    assert!(!cx.update(|cx| cx.has_global::<Shared>()));
    answer(Ask::Theme(false), &mut app);
}

/// The window that has a file open, other than the one that asks.
pub fn with_file(path: &Path, cx: &App) -> Option<WindowHandle<Desk>> {
    let desks = &cx.global::<Shared>().desks;
    let has = |d: &&WindowHandle<Desk>| d.read(cx).is_ok_and(|d| d.path() == Some(path));
    desks.iter().find(has).copied()
}

/// Opens another window.
pub fn open(begin: Begin, cx: &mut App) {
    let shared = cx.global::<Shared>();
    let (count, quiet) = (shared.desks.len() as f32, shared.quiet);
    let mut bounds = Bounds::centered(None, size(px(1080.), px(860.)), cx);
    bounds.origin.x += px(28. * (count % 8.));
    bounds.origin.y += px(28. * (count % 8.));
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(420.), px(320.))),
        titlebar: Some(TitlebarOptions {
            title: Some(tr!("文件编辑器", "File Editor").into()),
            ..Default::default()
        }),
        focus: !quiet,
        ..Default::default()
    };
    let window = cx.open_window(options, |window, cx| {
        dress(window);
        cx.new(|cx| Desk::new(begin, window, cx))
    });
    cx.spawn(async move |cx| {
        if let Ok(window) = window.await {
            cx.update(|cx| {
                cx.global_mut::<Shared>().desks.push(window);
                if !quiet {
                    let _ = window.update(cx, |_, window, _| window.activate_window());
                }
            });
        }
    })
    .detach();
}

fn handle_of(window: &Window) -> Option<HWND> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(HWND(handle.hwnd.get() as _)),
        _ => None,
    }
}

/// Puts the input method's list of words below the line that is written. GPUI puts it half way down the line.
pub fn put_words(window: &Window, below: Point<Pixels>) {
    use windows::Win32::UI::Input::Ime::{
        ImmGetContext, ImmReleaseContext, ImmSetCandidateWindow, CANDIDATEFORM, CFS_CANDIDATEPOS,
    };
    let Some(hwnd) = handle_of(window) else {
        return;
    };
    let scale = window.scale_factor();
    let form = CANDIDATEFORM {
        dwStyle: CFS_CANDIDATEPOS,
        ptCurrentPos: POINT {
            x: (f32::from(below.x) * scale) as i32,
            y: (f32::from(below.y) * scale) as i32,
        },
        ..Default::default()
    };
    // SAFETY: the window is this thread's and lives; what it gives is given back, and the form outlives the call.
    unsafe {
        let context = ImmGetContext(hwnd);
        if !context.is_invalid() {
            let _ = ImmSetCandidateWindow(context, &form);
            let _ = ImmReleaseContext(hwnd, context);
        }
    }
}

/// The icon, and a title bar as dark as the rest: the system's own setting may be another than FinalTools'.
pub fn dress(window: &Window) {
    own_window::dress(window, theme::dark(), include_bytes!("window.png"));
}
