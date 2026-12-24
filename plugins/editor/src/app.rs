//! The program: what FinalTools asks of it, and its windows.

use std::collections::VecDeque;
use std::future::poll_fn;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{mpsc, Arc, Mutex, PoisonError};
use std::task::{Poll, Waker};
use std::time::Duration;

use ft_plugin_guest::core::protocol::ToPlugin;
use ft_plugin_guest::{Host, Plugin};
use gpui::prelude::*;
use gpui::{
    px, size, App, Application, AsyncApp, Bounds, Global, Pixels, Point, QuitMode, TitlebarOptions,
    Window, WindowBounds, WindowHandle, WindowOptions,
};

use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};

use crate::desk::{Begin, Desk};
use crate::store::Store;
use crate::{pictures, theme};

/// What another thread asks of the one with the windows.
enum Ask {
    /// The plug-in was chosen. Its folder comes with it.
    Show(PathBuf, bool),
    Theme(bool),
    /// Keep what is not saved. The answer says that it is kept.
    Keep(mpsc::Sender<()>),
}

#[derive(Default)]
struct Inbox {
    asks: VecDeque<Ask>,
    waker: Option<Waker>,
}

/// The way from FinalTools' thread to the windows'.
#[derive(Clone, Default)]
pub struct Mail(Arc<Mutex<Inbox>>);

impl Mail {
    fn send(&self, ask: Ask) {
        let mut own = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        own.asks.push_back(ask);
        if let Some(waker) = own.waker.take() {
            waker.wake();
        }
    }

    async fn next(&self) -> Ask {
        poll_fn(|cx| {
            let mut own = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            match own.asks.pop_front() {
                Some(ask) => Poll::Ready(ask),
                None => {
                    own.waker = Some(cx.waker().clone());
                    Poll::Pending
                }
            }
        })
        .await
    }
}

static MAIL: Mutex<Option<Mail>> = Mutex::new(None);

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

    fn theme(&mut self, dark: bool, _: &mut Host) {
        Guest::send(Ask::Theme(dark));
    }

    fn quit(&mut self, _: &mut Host) {
        let (tx, rx) = mpsc::channel();
        Guest::send(Ask::Keep(tx));
        // FinalTools waits two seconds.
        let _ = rx.recv_timeout(Duration::from_millis(1700));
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
    serve(mail);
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

fn serve(mail: Mail) {
    start(mail, |_| ());
}

fn start(mail: Mail, first: impl FnOnce(&mut App) + 'static) {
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
            for desk in cx.global::<Shared>().desks.clone() {
                let _ = desk.update(cx, |desk, window, cx| desk.retint(window, cx));
            }
        }
        Ask::Keep(done) => {
            if cx.has_global::<Shared>() {
                for desk in cx.global::<Shared>().desks.clone() {
                    let _ = desk.update(cx, |desk, _, cx| desk.keep(cx));
                }
            }
            let _ = done.send(());
        }
    });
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
            title: Some("文件编辑器".into()),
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
