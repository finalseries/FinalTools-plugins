//! What is asked before the work begins, and a colour that is looked for: a window of its own, in a process of its own that reads
//! the files it shows. It is told in a line what to show, and says in a line what is to be done, if anything. It ends with whoever
//! started it.

mod card;
mod draw;
#[cfg(test)]
mod look;
#[path = "../../../../shared/mail.rs"]
mod mail;
mod parts;
mod pick;
#[cfg(test)]
mod tests;
mod theme;
#[allow(unsafe_code)]
mod win;
mod worth;

use std::io::{self, BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::rc::Rc;

use convert_core::{film_seen, kind, kit, seen, Dots, Kind, Spoken, To};
use gpui::prelude::*;
use gpui::{
    point, px, size, App, Application, AsyncApp, Bounds, Entity, Pixels, QuitMode, Render, Size,
    TitlebarOptions, WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowKind,
    WindowOptions,
};
use lang::trf;
use serde::{Deserialize, Serialize};

use crate::work::{because, name, NO_WINDOW};
use card::Card;
use mail::Mail;
use pick::Pick;

/// The argument for this role.
pub const ASK: &str = "--ask";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ask {
    /// How large pictures or films are to be.
    Size,
    /// How many bytes they may have.
    Bytes,
    /// Which colour is where. Nothing is made of it.
    Colour,
}

impl Ask {
    /// In the menu, behind those of what is done at once.
    pub fn number(self) -> u8 {
        200 + self as u8
    }

    pub fn numbered(number: u8) -> Option<Ask> {
        let all = [Ask::Size, Ask::Bytes, Ask::Colour];
        all.into_iter().find(|ask| ask.number() == number)
    }
}

#[derive(Serialize, Deserialize)]
struct Order {
    ask: Ask,
    files: Vec<PathBuf>,
    /// Where FFmpeg is if it was fetched.
    folder: PathBuf,
    dark: bool,
}

/// As long as there is this, there is the window.
pub struct Asking {
    window: Child,
    to: ChildStdin,
}

impl Asking {
    pub fn dark(&mut self, dark: bool) {
        let _ = tell(&mut self.to, &dark);
    }

    /// It is the one of this process from now on.
    pub fn language(&mut self) {
        let _ = tell(&mut self.to, &lang::tag());
    }
}

impl Drop for Asking {
    /// It has nothing to take away.
    fn drop(&mut self) {
        let _ = self.window.kill();
        let _ = self.window.wait();
    }
}

fn tell(to: &mut impl Write, what: &impl Serialize) -> io::Result<()> {
    let mut line = serde_json::to_vec(what)?;
    line.push(b'\n');
    to.write_all(&line)?;
    to.flush()
}

/// `said` hears what is to be done, or None when the window is gone without it.
pub fn start(
    ask: Ask,
    files: Vec<PathBuf>,
    folder: &Path,
    dark: bool,
    said: impl FnOnce(Option<To>) + Send + 'static,
) -> io::Result<Asking> {
    let mut window = Command::new(std::env::current_exe()?)
        .arg(ASK)
        .env(lang::VARIABLE, lang::tag())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(NO_WINDOW)
        .spawn()?;
    win::allow(window.id());
    let (Some(mut to), Some(from)) = (window.stdin.take(), window.stdout.take()) else {
        return Err(io::ErrorKind::BrokenPipe.into());
    };
    let order = Order {
        ask,
        files,
        folder: folder.into(),
        dark,
    };
    let told = tell(&mut to, &order);
    let asking = Asking { window, to };
    told?;
    std::thread::spawn(move || {
        let line = BufReader::new(from).lines().next();
        let line = line.and_then(|line| line.ok());
        said(line.and_then(|line| serde_json::from_str(&line).ok()));
    });
    Ok(asking)
}

/// What the thread with the windows hears from others.
enum Heard {
    Dark(bool),
    /// It is another one now.
    Language,
    /// The size of the first picture and some of its dots, or why there are none.
    Seen(Result<((u32, u32), Dots), Spoken>),
    /// It is a film, and there is no FFmpeg yet that reads it.
    Unknown,
}

/// This process's window.
pub fn run() {
    let mut order = String::new();
    let read = io::stdin().lock().read_line(&mut order);
    let order = read.ok().and_then(|_| serde_json::from_str(&order).ok());
    let Some(Order {
        ask,
        files,
        folder,
        dark,
    }) = order
    else {
        return;
    };
    theme::set_dark(dark);
    let mail = Mail::default();
    let to = mail.clone();
    std::thread::spawn(move || {
        for line in io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            if let Ok(dark) = serde_json::from_str(&line) {
                to.send(Heard::Dark(dark));
            } else if let Ok(tag) = serde_json::from_str::<String>(&line) {
                lang::told(&tag);
                to.send(Heard::Language);
            }
        }
        win::end();
    });
    let Ok(platform) = gpui_platform_windows::WindowsPlatform::new(false) else {
        return;
    };
    Application::with_platform(Rc::new(platform))
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            cx.set_reduce_motion(!own_window::hosted::moves());
            cx.spawn(async move |cx| {
                match ask {
                    Ask::Colour => colour(files, &mail, cx).await,
                    _ => number(ask, files, folder, &mail, cx).await,
                }
                win::end();
            })
            .detach();
        });
}

/// Says what is to be done, and ends.
fn done(to: Option<To>) {
    if let Some(to) = to {
        let _ = tell(&mut io::stdout().lock(), &to);
    }
    win::end();
}

/// Reads the first of the files, or all its dots where no size is given. `folder` is where FFmpeg may be.
fn see(files: &[PathBuf], most: Option<u32>, folder: PathBuf, mail: &Mail<Heard>) {
    let Some(file) = files.first().cloned() else {
        return;
    };
    let to = mail.clone();
    std::thread::spawn(move || {
        let seen = match most {
            Some(most) if is_film(&file) => match kit::find(&folder) {
                Some(program) => film_seen(&program, &file, most),
                None => return to.send(Heard::Unknown),
            },
            _ => seen(&file, most),
        };
        to.send(Heard::Seen(seen.map_err(|why| because(&why, Some(&file)))));
    });
}

fn is_film(file: &Path) -> bool {
    kind(file) == Some(Kind::Video)
}

async fn number(
    ask: Ask,
    files: Vec<PathBuf>,
    folder: PathBuf,
    mail: &Mail<Heard>,
    cx: &mut AsyncApp,
) {
    see(&files, Some(card::SEEN), folder, mail);
    let opening = cx.update(|cx| {
        let options = beside(card::size(ask), cx);
        cx.open_window(options, move |window, cx| {
            cx.new(|cx| Card::new(ask, &files, Rc::new(done), window, cx))
        })
    });
    let hears = |card: &mut Card, heard, _: &mut _, cx: &mut gpui::Context<Card>| match heard {
        Heard::Dark(_) => cx.notify(),
        Heard::Language => card.reword(cx),
        Heard::Seen(Ok((size, dots))) => card.seen(size, &dots, cx),
        Heard::Seen(Err(why)) => card.unseen(why, cx),
        Heard::Unknown => card.unknown(cx),
    };
    shows(opening.await.ok(), mail, hears, cx).await;
}

async fn colour(files: Vec<PathBuf>, mail: &Mail<Heard>, cx: &mut AsyncApp) {
    see(&files, None, PathBuf::new(), mail);
    let name = files.first().map(|f| name(f)).unwrap_or_default();
    let opening = cx.update(|cx| {
        let options = framed(&name, cx);
        cx.open_window(options, |window, cx| {
            dress(window);
            cx.new(|cx| Pick::new(name, Rc::new(|| done(None)), window, cx))
        })
    });
    let hears = |pick: &mut Pick,
                 heard,
                 window: &mut gpui::Window,
                 cx: &mut gpui::Context<Pick>| match heard {
        Heard::Dark(_) => {
            dress(window);
            cx.notify();
        }
        Heard::Language => pick.reword(window, cx),
        Heard::Seen(seen) => pick.seen(seen.map(|s| s.1), cx),
        Heard::Unknown => {}
    };
    shows(opening.await.ok(), mail, hears, cx).await;
}

fn dress(window: &gpui::Window) {
    own_window::dress(window, theme::dark(), include_bytes!("window.png"));
}

/// The window has what comes, until this process ends.
async fn shows<V: Render>(
    window: Option<WindowHandle<V>>,
    mail: &Mail<Heard>,
    hears: impl Fn(&mut V, Heard, &mut gpui::Window, &mut gpui::Context<V>),
    cx: &mut AsyncApp,
) {
    let Some(window) = window else { return };
    let _ = window.update(cx, |_, window, _| {
        if !win::front(window) {
            window.activate_window();
        }
    });
    loop {
        let heard = mail.next().await;
        if let Heard::Dark(dark) = heard {
            theme::set_dark(dark);
        }
        let told = window.update(cx, |view: &mut V, window, cx| {
            hears(view, heard, window, cx);
        });
        if told.is_err() {
            return;
        }
    }
}

/// At the pointer and all of it on the screen, over other windows.
fn beside(own: Size<Pixels>, cx: &App) -> WindowOptions {
    let (screen, at) = win::pointer().unzip();
    let displays = cx.displays();
    let here = |d: &&Rc<dyn gpui::PlatformDisplay>| Some(u64::from(d.id())) == screen;
    let display = displays.iter().find(here).cloned();
    let display = display.or_else(|| cx.primary_display());
    let room = display.as_ref().map(|d| d.visible_bounds());
    let at = at.unwrap_or_default();
    let bounds = Bounds::new(
        room.map_or(at, |room| placed(at, own, room, px(card::ROOM))),
        own,
    );
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: None,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        display_id: display.map(|d| d.id()),
        window_background: WindowBackgroundAppearance::Transparent,
        ..Default::default()
    }
}

/// Right under the pointer, or as near as there is room. `around` is what has only the shadow in it, which may be cut off.
fn placed(
    at: gpui::Point<Pixels>,
    own: Size<Pixels>,
    room: Bounds<Pixels>,
    around: Pixels,
) -> gpui::Point<Pixels> {
    let gap = px(8.);
    let side = |at: Pixels, own: Pixels, from: Pixels, to: Pixels| {
        let last = to - gap - own + around;
        (at + gap - around).min(last).max(from + gap - around)
    };
    point(
        side(at.x, own.width, room.left(), room.right()),
        side(at.y, own.height, room.top(), room.bottom()),
    )
}

/// Of the window for a colour in a file of this name.
fn title(name: &str) -> String {
    trf!("{name} - 取色器", "{name} - Color Picker")
}

/// A window like any other, for a file of this name.
fn framed(name: &str, cx: &App) -> WindowOptions {
    let bounds = Bounds::centered(None, size(px(pick::WIDE), px(pick::HIGH)), cx);
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(560.), px(360.))),
        titlebar: Some(TitlebarOptions {
            title: Some(title(name).into()),
            appears_transparent: true,
            ..Default::default()
        }),
        ..Default::default()
    }
}

/// For what has the picture of another's making.
type Shown = Option<std::sync::Arc<gpui::RenderImage>>;

fn shown(pixels: image::RgbaImage) -> Shown {
    let image = gpui::RenderImage::new(vec![image::Frame::new(pixels)]);
    Some(std::sync::Arc::new(image))
}

/// A box for a number that has what it says, and how it stands there.
fn field(text: &str, name: &'static str, size: f32, cx: &mut App) -> Entity<line_field::Field> {
    let colors = || line_field::Colors {
        text: theme::ink(),
        hint: theme::ink2(),
        selection: theme::selection(),
        caret: theme::ink(),
    };
    cx.new(|cx| line_field::Field::new(text, "", size, colors, cx).named(name))
}
