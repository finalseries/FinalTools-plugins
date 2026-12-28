//! The window: a board, the hand that draws on it, and what is around it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    div, point, px, App, Bounds, ClipboardEntry, Context, ExternalPaths, FocusHandle, KeyDownEvent,
    KeyUpEvent, PathPromptOptions, Pixels, Point, SharedString, Task, Window,
};

use crate::board::{
    Board, Dot, History, Layer, Layout, Mark, Picture, Reference, Shot, Slot, Stroke, SHOTS, WIDE,
};
use crate::export::{self, Made, Show};
use crate::file::{self, Seen};
use crate::hand::Hand;
use crate::marks;
use crate::pdf;
use crate::pen::{self, Pen};
use crate::prompt;
use crate::sheet::{per, Area, Sheet, What};
use crate::store::Store;
use bars::Menu;
use canvas::{Cell, Growth};
use play::Player;
use shots::{Carried, Held};
use tip::{ERASERS, LETTERS, PENS, USUAL};
use words::{Fields, Writing};

mod bars;
mod canvas;
mod play;
mod shots;
#[cfg(test)]
mod tests;
mod tip;
mod words;

/// How long after a change the board is saved. While somebody draws on, it is again and again.
const SAVE: Duration = Duration::from_secs(2);
/// How long after it could not be.
const AGAIN: Duration = Duration::from_secs(15);

const DRAFTS: [u32; 5] = [0x8db9ec, 0xf0a39b, 0x9ccc9c, 0xc9b3e6, 0xc4c4ca];
const INKS: [u32; 5] = [0x1c1c1e, 0xd9372c, 0x1f6fd6, 0x2e7d4f, 0x8a8a90];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tool {
    /// Picks marks that are there.
    Hand,
    Pen,
    Eraser,
    Camera,
    Subject,
    Frame,
    Words,
}

/// Where the page is in the window: how far its corner is from the drawing's, and how large a unit of it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct View {
    x: f32,
    y: f32,
    k: f32,
}

/// A mark that is being drawn.
struct Live {
    slot: Slot,
    area: Area,
    mark: Mark,
    hand: Hand,
    /// How it is on the layer so far. Marks that are no strokes are not on one.
    growth: Option<Growth>,
}

/// Where the board is saved. Only one thread at a time saves it.
#[derive(Clone)]
struct Place(Arc<Mutex<(PathBuf, Seen)>>);

impl Place {
    fn new(path: PathBuf, seen: Seen) -> Place {
        Place(Arc::new(Mutex::new((path, seen))))
    }

    fn save(&self, board: &Board) -> Result<PathBuf, String> {
        let mut place = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        *place = file::save(board, &place.0, place.1)?;
        Ok(place.0.clone())
    }
}

pub struct Desk {
    store: Store,
    focus: FocusHandle,
    board: Board,
    history: History,
    place: Place,
    path: PathBuf,
    /// Counts up with every change; what is saved is the board of `saved`.
    changes: u64,
    saved: u64,
    saving: Option<Task<()>>,
    /// The last time it could not be saved.
    alarm: bool,
    /// A window that is closed again although it could not be saved goes.
    warned: bool,

    tool: Tool,
    layer: Layer,
    /// Which of [`PENS`], [`ERASERS`] and [`LETTERS`], and which of the colours each layer has.
    widths: [usize; 3],
    colors: [usize; 2],
    show: Show,
    /// The page is as a program gets it that makes a video: [`Show::PLAIN`], whatever is in `show`.
    plain: bool,

    /// The picture that is worked on.
    slot: Slot,
    page: usize,
    /// It alone is seen.
    alone: bool,
    view: View,
    /// All of the page or the picture is to be seen, whatever size the window has.
    fits: bool,
    /// Where the drawing is in the window.
    bounds: Bounds<Pixels>,
    cells: HashMap<Slot, Cell>,
    /// Pieces of the screen that nobody will see again.
    old: Vec<Arc<gpui::RenderImage>>,
    live: Option<Live>,
    /// The mark that is picked: the picture, and which of its marks.
    picked: Option<(Slot, usize)>,
    held: Option<Held>,
    carried: Option<Carried>,
    /// The board is seen as a film, and not as a page.
    player: Option<Player>,
    /// What is known of the shot that is worked on.
    fields: Fields,
    /// What is typed now, and in the shot of which number. All of it is one step.
    typing: Option<(usize, What)>,
    note: Option<Writing>,
    /// Where the mouse or the pen is, if it is in the drawing.
    over: Option<Point<Pixels>>,
    /// Where the hand holds the page.
    pan: Option<Point<Pixels>>,
    space: bool,

    menu: Option<Menu>,
    /// Where the button of [`Menu::Ratios`] begins.
    ratios: Rc<std::cell::Cell<Pixels>>,
    said: SharedString,
    hush: Option<Task<()>>,
    /// A pen touches. The mouse that Windows moves along with it does not count.
    touched: bool,
    /// A pen was here, so its pressure comes.
    heard: bool,
    /// It says that no pressure comes.
    warns: bool,
}

impl Desk {
    pub fn new(mut store: Store, window: &mut Window, cx: &mut Context<Self>) -> Desk {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let me = cx.entity().downgrade();
        // Those of the tests are no real windows.
        if !cfg!(test) {
            let me = me.clone();
            pen::listen(window, cx, move |what, window, cx| {
                let told = me.update(cx, |desk, cx| desk.pen(&what, window, cx));
                told.unwrap_or(false)
            });
        }
        window.on_window_should_close(cx, move |_, cx| {
            me.update(cx, |desk, cx| desk.goes(cx)).unwrap_or(true)
        });
        // The space bar is let go in another window.
        cx.observe_window_activation(window, |desk, _, _| desk.space = false)
            .detach();
        // The keys go to the page again when what they were for is gone, such as the box of a note.
        cx.on_focus_lost(window, |desk, window, cx| window.focus(&desk.focus, cx))
            .detach();
        // The board that was open last. What cannot be read stays as it is, and is said.
        let last = store.last.clone().filter(|p| p.exists());
        let (path, seen, board, said) = match last.map(|p| (file::open(&p), file::seen(&p), p)) {
            Some((Ok(board), seen, path)) => (path, seen, board, String::new()),
            Some((Err(e), _, path)) => {
                let said = format!("{}：{e}", name(&path));
                (store.fresh(), None, Board::default(), said)
            }
            None => (store.fresh(), None, Board::default(), String::new()),
        };
        if store.last.as_ref() != Some(&path) {
            store.last = None;
        }
        let mut desk = Desk {
            store,
            focus,
            board,
            history: History::default(),
            place: Place::new(path.clone(), seen),
            path,
            changes: 0,
            saved: 0,
            saving: None,
            alarm: false,
            warned: false,
            tool: Tool::Pen,
            layer: Layer::Ink,
            widths: [USUAL[1]; 3],
            colors: [0, 0],
            show: Show::default(),
            plain: false,
            slot: Slot::default(),
            page: 0,
            alone: false,
            view: View {
                x: 0.,
                y: 0.,
                k: 1.,
            },
            fits: true,
            bounds: Bounds::default(),
            cells: HashMap::new(),
            old: Vec::new(),
            live: None,
            picked: None,
            held: None,
            carried: None,
            player: None,
            fields: Fields::new(window, cx),
            typing: None,
            note: None,
            over: None,
            pan: None,
            space: false,
            menu: None,
            ratios: Rc::default(),
            said: SharedString::default(),
            hush: None,
            touched: false,
            heard: false,
            warns: false,
        };
        desk.refill(cx);
        if !said.is_empty() {
            desk.say(said, cx);
        }
        desk
    }

    /// Says something for a while.
    fn say(&mut self, what: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.said = what.into();
        self.hush = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(5)).await;
            let _ = this.update(cx, |desk, cx| {
                desk.said = SharedString::default();
                cx.notify();
            });
        }));
        cx.notify();
    }

    // The file.

    /// The board is another now, and will be saved soon.
    fn changed(&mut self, cx: &mut Context<Self>) {
        self.changes += 1;
        self.warned = false;
        self.refill(cx);
        self.save_soon(SAVE, cx);
        cx.notify();
    }

    fn save_soon(&mut self, after: Duration, cx: &mut Context<Self>) {
        if self.saving.is_some() {
            return;
        }
        self.saving = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(after).await;
            let what = this.update(cx, |d, _| (d.board.clone(), d.place.clone(), d.changes));
            let Ok((board, place, changes)) = what else {
                return;
            };
            let done = cx.background_spawn({
                let place = place.clone();
                async move { place.save(&board) }
            });
            let done = done.await;
            let _ = this.update(cx, |desk, cx| {
                // Meanwhile another board may be here.
                if !Arc::ptr_eq(&desk.place.0, &place.0) {
                    return;
                }
                desk.saving = None;
                let kept = desk.saved_at(done, changes, cx);
                if desk.changes != desk.saved {
                    desk.save_soon(if kept { SAVE } else { AGAIN }, cx);
                }
            });
        }));
    }

    fn saved_at(
        &mut self,
        done: Result<PathBuf, String>,
        changes: u64,
        cx: &mut Context<Self>,
    ) -> bool {
        self.alarm = done.is_err();
        match done {
            Ok(path) => {
                self.saved = changes;
                if path != self.path {
                    let said = format!(
                        "原来的文件写不进去，或被别的程序改过，现在存到「{}」",
                        name(&path)
                    );
                    self.say(said, cx);
                }
                if self.store.last.as_ref() != Some(&path) {
                    self.store.last = Some(path.clone());
                    self.store.keep();
                }
                self.path = path;
            }
            Err(e) => self.say(e, cx),
        }
        cx.notify();
        !self.alarm
    }

    /// Saves what is not saved yet. False when it cannot be.
    pub fn keep_now(&mut self, cx: &mut Context<Self>) -> bool {
        self.settle(cx);
        if self.changes == self.saved {
            return true;
        }
        let changes = self.changes;
        let done = self.place.save(&self.board);
        self.saved_at(done, changes, cx)
    }

    /// Whether the window may be closed.
    fn goes(&mut self, cx: &mut Context<Self>) -> bool {
        if self.keep_now(cx) || self.warned {
            return true;
        }
        self.warned = true;
        self.say("分镜没有存下来。再关一次就不存了，也可以先另存到别处", cx);
        false
    }

    /// Another board comes to the desk. The one that is there is saved before.
    fn turn_to(&mut self, board: Board, path: PathBuf, cx: &mut Context<Self>) -> bool {
        if !self.keep_now(cx) {
            return false;
        }
        let seen = file::seen(&path);
        self.saving = None;
        self.place = Place::new(path.clone(), seen);
        (self.path, self.board) = (path, board);
        self.history = History::default();
        self.end_typing(cx);
        self.picked = None;
        self.drop_player();
        (self.changes, self.saved, self.alarm) = (0, 0, false);
        self.forget();
        (self.slot, self.page, self.alone, self.fits) = (Slot::default(), 0, false, true);
        self.refill(cx);
        cx.notify();
        true
    }

    fn open(&mut self, path: &Path, cx: &mut Context<Self>) {
        if path == self.path {
            return;
        }
        match file::open(path) {
            Ok(board) => {
                if self.turn_to(board, path.into(), cx) {
                    self.store.last = Some(path.into());
                    self.store.keep();
                }
            }
            Err(e) => self.say(format!("{}：{e}", name(path)), cx),
        }
    }

    fn begin_new(&mut self, cx: &mut Context<Self>) {
        // It is saved first, so that the new one gets another name.
        if self.keep_now(cx) {
            let board = Board {
                layout: self.board.layout,
                ratio: self.board.ratio,
                ..Default::default()
            };
            let path = self.store.fresh();
            self.turn_to(board, path, cx);
        }
    }

    fn ask_open(&mut self, cx: &mut Context<Self>) {
        let asked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = asked.await {
                let _ = this.update(cx, |desk, cx| {
                    if let Some(path) = paths.first() {
                        desk.open(path, cx);
                    }
                });
            }
        })
        .detach();
    }

    fn ask_save_as(&mut self, cx: &mut Context<Self>) {
        self.settle(cx);
        let folder = self.path.parent().unwrap_or(&self.store.folder);
        let asked = cx.prompt_for_new_path(&existing(folder), Some(&name(&self.path)));
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(mut path))) = asked.await {
                if path.extension().is_none_or(|e| e != file::END) {
                    path.as_mut_os_string().push(format!(".{}", file::END));
                    path = file::free(&path);
                }
                let _ = this.update(cx, |desk, cx| desk.save_as(path, cx));
            }
        })
        .detach();
    }

    /// The person was asked whether a file that is there may go.
    fn save_as(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.settle(cx);
        let place = Place::new(path.clone(), file::seen(&path));
        match place.save(&self.board) {
            Ok(path) => {
                self.saving = None;
                self.place = place;
                self.path = path.clone();
                self.saved_at(Ok(path.clone()), self.changes, cx);
                self.say(format!("已另存为「{}」", name(&path)), cx);
            }
            Err(e) => self.say(e, cx),
        }
    }

    // Copies.

    fn copy(&mut self, one: bool, window: &Window, cx: &mut Context<Self>) {
        self.settle(cx);
        let (board, slot, page, show) = (self.board.clone(), self.slot, self.page, self.shows());
        let what = if one { self.title() } else { "整页".into() };
        let what = format!("{what}{}", if self.plain { "的线稿" } else { "" });
        let made = cx.background_spawn(async move {
            let made = if one {
                export::cell(&board, slot, show)
            } else {
                export::page(&board, page, show)
            };
            made.png().map(|png| (png, made))
        });
        let window = window.window_handle();
        self.say("正在复制…", cx);
        cx.spawn(async move |this, cx| {
            let made = made.await;
            let _ = window.update(cx, |_, window, cx| {
                let done = made.and_then(|(png, made)| put(&png, &made, window, cx));
                let _ = this.update(cx, |desk, cx| match done {
                    Ok(()) => desk.say(format!("已复制{what}"), cx),
                    Err(e) => desk.say(e, cx),
                });
            });
        })
        .detach();
    }

    /// What goes to a program with the pictures.
    fn copy_prompt(&mut self, cx: &mut Context<Self>) {
        self.settle(cx);
        match prompt::prompt(&self.board, self.page, self.slot.shot) {
            Ok(text) => {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                self.say("已复制提示词。图片要另外复制，一起交给 AI", cx);
            }
            Err(why) => self.say(why, cx),
        }
    }

    /// The page, or `one` picture of it.
    fn ask_save_picture(&mut self, one: bool, cx: &mut Context<Self>) {
        self.settle(cx);
        let stem = self.path.file_stem().unwrap_or_default().to_string_lossy();
        let plain = if self.plain { " 线稿" } else { "" };
        let which = if one {
            self.title()
        } else {
            format!("第 {} 页", self.page + 1).into()
        };
        let name_ = format!("{stem} {which}{plain}.png");
        let folder = self.path.parent().unwrap_or(&self.store.folder);
        let asked = cx.prompt_for_new_path(&existing(folder), Some(&name_));
        let (board, slot, page, show) = (self.board.clone(), self.slot, self.page, self.shows());
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(mut path))) = asked.await else {
                return;
            };
            if path.extension().is_none() {
                // The dialog has not asked about this one.
                path = file::free(&path.with_extension("png"));
            }
            let to = path.clone();
            let done = cx.background_spawn(async move {
                let made = if one {
                    export::cell(&board, slot, show)
                } else {
                    export::page(&board, page, show)
                };
                let png = made.png()?;
                file::write(&to, &png).map_err(|e| format!("图片没有存下来：{e}"))
            });
            let done = done.await;
            let _ = this.update(cx, |desk, cx| match done {
                Ok(()) => desk.say(format!("已存成「{}」", name(&path)), cx),
                Err(e) => desk.say(e, cx),
            });
        })
        .detach();
    }

    /// All pages in one file, to print or to send.
    fn ask_save_pdf(&mut self, cx: &mut Context<Self>) {
        self.settle(cx);
        let used = self.board.used();
        if used == 0 {
            return self.say("还没有画东西，先画一格再存 PDF", cx);
        }
        let stem = self.path.file_stem().unwrap_or_default().to_string_lossy();
        let plain = if self.plain { " 线稿" } else { "" };
        let folder = self.path.parent().unwrap_or(&self.store.folder);
        let asked = cx.prompt_for_new_path(&existing(folder), Some(&format!("{stem}{plain}.pdf")));
        let (board, show) = (self.board.clone(), self.shows());
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(mut path))) = asked.await else {
                return;
            };
            if path.extension().is_none() {
                // The dialog has not asked about this one.
                path = file::free(&path.with_extension("pdf"));
            }
            let _ = this.update(cx, |desk, cx| desk.say("正在存 PDF…", cx));
            let to = path.clone();
            let done = cx.background_spawn(async move {
                let pages = export::pages(&board, show)?;
                let made = pdf::file(&pages)?;
                file::write(&to, &made).map_err(|e| format!("PDF 没有存下来：{e}"))?;
                Ok::<_, String>(pages.len())
            });
            let done = done.await;
            let _ = this.update(cx, |desk, cx| match done {
                Ok(n) => desk.say(format!("已存成「{}」，共 {n} 页", name(&path)), cx),
                Err(e) => desk.say(e, cx),
            });
        })
        .detach();
    }

    /// Every picture for a program, one file each, and what is said about them.
    fn ask_files(&mut self, cx: &mut Context<Self>) {
        self.settle(cx);
        if prompt::files(&self.board).0.is_empty() {
            return self.say("线稿层还没有画，没有图可以给 AI", cx);
        }
        let asked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("存到这里".into()),
        });
        let name_ = format!("{} 给 AI", name(&self.path));
        let board = self.board.clone();
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = asked.await else {
                return;
            };
            let Some(folder) = paths.first() else {
                return;
            };
            // Another time it is another folder, so nothing in one is lost.
            let to = file::free(&folder.join(name_));
            let _ = this.update(cx, |desk, cx| desk.say("正在导出…", cx));
            let done = cx.background_spawn({
                let to = to.clone();
                async move { export::files(&board, &to) }
            });
            let done = done.await;
            let _ = this.update(cx, |desk, cx| match done {
                Ok(n) => {
                    let folder = to.file_name().unwrap_or_default().to_string_lossy();
                    desk.say(
                        format!("已导出 {n} 张图和提示词，在「{folder}」文件夹里"),
                        cx,
                    );
                }
                Err(e) => desk.say(e, cx),
            });
        })
        .detach();
    }

    // The references.

    fn paste(&mut self, cx: &mut Context<Self>) {
        for entry in cx
            .read_from_clipboard()
            .iter()
            .flat_map(|item| item.entries())
        {
            match entry {
                ClipboardEntry::Image(image) => {
                    let bytes = image.bytes.clone();
                    return self.refer(move || Ok(bytes), self.slot, cx);
                }
                ClipboardEntry::ExternalPaths(paths) => {
                    if let Some(path) = paths.paths().first().cloned() {
                        return self.refer_to(path, self.slot, cx);
                    }
                }
                _ => {}
            }
        }
        self.say("剪贴板里没有图片", cx);
    }

    fn refer_to(&mut self, path: PathBuf, slot: Slot, cx: &mut Context<Self>) {
        self.refer(move || file::read(&path, file::LARGEST_PICTURE), slot, cx);
    }

    /// Puts a picture under the drawing.
    fn refer(
        &mut self,
        read: impl FnOnce() -> Result<Vec<u8>, String> + Send + 'static,
        slot: Slot,
        cx: &mut Context<Self>,
    ) {
        let made = cx.background_spawn(async move { file::reference(read()?) });
        let place = self.place.clone();
        cx.spawn(async move |this, cx| {
            let made: Result<Reference, String> = made.await;
            let _ = this.update(cx, |desk, cx| match made {
                Ok(made) if !file::has_room(&desk.board, &made) => {
                    desk.say("参考图太多了，再放分镜就存不下来。先拿掉几张", cx);
                }
                Ok(made) if Arc::ptr_eq(&place.0, &desk.place.0) => {
                    desk.show.reference = true;
                    desk.edit(slot, cx, |picture| picture.reference = Some(Arc::new(made)));
                    desk.say("参考图已经垫在这一格下面", cx);
                }
                Ok(_) => {}
                Err(e) => desk.say(e, cx),
            });
        })
        .detach();
    }

    fn dropped(&mut self, paths: &ExternalPaths, at: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(path) = paths.paths().first() else {
            return;
        };
        if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(file::END))
        {
            return self.open(&path.clone(), cx);
        }
        let slot = self.cell_at(at).map_or(self.slot, |(slot, _)| slot);
        self.go(slot, cx);
        self.refer_to(path.clone(), slot, cx);
    }

    // The shots.

    /// One step that can be taken back, in a picture.
    fn edit(&mut self, slot: Slot, cx: &mut Context<Self>, f: impl FnOnce(&mut Picture)) {
        self.settle(cx);
        self.keep(cx);
        f(self.board.picture_mut(slot));
        self.changed(cx);
    }

    fn edit_shot(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Shot)) {
        self.settle(cx);
        self.keep(cx);
        f(self.board.shot_mut(self.slot.shot));
        self.changed(cx);
    }

    fn step(&mut self, back: bool, cx: &mut Context<Self>) {
        // A stroke that is not at its end yet is the last step.
        if self.live.is_some() {
            self.stop();
            return cx.notify();
        }
        self.settle(cx);
        self.end_typing(cx);
        self.picked = None;
        match self.history.step(&mut self.board, back) {
            Some(slot) => {
                let slot = self.seen(slot);
                self.go(slot, cx);
                self.changed(cx);
            }
            None if back => self.say("没有可以撤销的了", cx),
            None => self.say("没有可以重做的了", cx),
        }
    }

    /// The picture, or the first one of its shot where the last one is not seen.
    fn seen(&self, slot: Slot) -> Slot {
        Slot {
            last: slot.last && self.board.layout == Layout::Pairs,
            ..slot
        }
    }

    /// How many cells there are to go to: a page more than what is used.
    fn count(&self) -> usize {
        let used = match self.board.layout {
            Layout::Pairs => self.board.used() * 2,
            _ => self.board.used(),
        };
        let per = per(self.board.layout);
        (used.div_ceil(per) + 1).max(self.page + 1).min(SHOTS / per) * per
    }

    fn pages(&self) -> usize {
        self.count() / per(self.board.layout)
    }

    fn go(&mut self, slot: Slot, cx: &mut Context<Self>) {
        self.settle(cx);
        let page = self.board.layout.cell(slot) / per(self.board.layout);
        if page != self.page {
            self.forget();
            self.fits = true;
        }
        self.fits |= self.alone && slot != self.slot;
        self.work_on(slot, cx);
        self.page = page;
    }

    /// The picture is on the page already.
    fn work_on(&mut self, slot: Slot, cx: &mut Context<Self>) {
        if slot.shot != self.slot.shot {
            self.end_typing(cx);
        }
        // What is picked is seen: nothing else is to be taken away with a key.
        self.picked = self.picked.filter(|p| p.0 == slot);
        self.slot = slot;
        self.refill(cx);
        cx.notify();
    }

    fn go_by(&mut self, by: isize, cx: &mut Context<Self>) {
        let layout = self.board.layout;
        let cell = layout.cell(self.slot).saturating_add_signed(by);
        self.go(layout.slot(cell.min(self.count() - 1)), cx);
    }

    fn go_page(&mut self, page: usize, cx: &mut Context<Self>) {
        if page >= self.pages() {
            return self.say("这一页还空着，先画了再翻", cx);
        }
        let layout = self.board.layout;
        self.go(layout.slot(page * per(layout)), cx);
    }

    fn look(&mut self, alone: bool, cx: &mut Context<Self>) {
        self.settle(cx);
        (self.alone, self.fits) = (alone, true);
        cx.notify();
    }

    fn set_layout(&mut self, layout: Layout, cx: &mut Context<Self>) {
        if layout == self.board.layout {
            return;
        }
        self.settle(cx);
        self.board.layout = layout;
        self.picked = None;
        self.forget();
        self.slot = self.seen(self.slot);
        self.page = layout.cell(self.slot) / per(layout);
        (self.alone, self.fits) = (false, true);
        self.changed(cx);
    }

    fn set_ratio(&mut self, ratio: usize, cx: &mut Context<Self>) {
        if ratio != self.board.ratio {
            self.settle(cx);
            self.board.ratio = ratio;
            self.fits = true;
            self.changed(cx);
        }
    }

    /// For a program, or for people.
    fn set_plain(&mut self, plain: bool, cx: &mut Context<Self>) {
        self.settle(cx);
        (self.plain, self.picked) = (plain, None);
        self.fits = true;
        cx.notify();
    }

    fn shows(&self) -> Show {
        if self.plain {
            Show::PLAIN
        } else {
            self.show
        }
    }

    fn sheet(&self) -> Sheet {
        Sheet::new(&self.board, self.page, self.shows().words)
    }

    /// 「镜头 3」, or 「镜头 3 尾帧」.
    fn title(&self) -> SharedString {
        let which = match (self.board.layout, self.slot.last) {
            (Layout::Pairs, true) => " 尾帧",
            (Layout::Pairs, false) => " 首帧",
            _ => "",
        };
        format!("镜头 {}{which}", self.slot.shot + 1).into()
    }

    // The hand.

    fn pen(&mut self, what: &[Pen], window: &mut Window, cx: &mut Context<Self>) -> bool {
        // There is nothing to draw on: it presses the buttons, as a mouse.
        if self.player.is_some() {
            return false;
        }
        let scale = window.scale_factor();
        let at = |t: &pen::Touch| point(px(t.x / scale), px(t.y / scale));
        let mut draws = true;
        let straight = window.modifiers().alt;
        for what in what {
            match what {
                Pen::Down(touch) | Pen::Grab(touch) => {
                    self.hover(at(touch), cx);
                    draws = if matches!(what, Pen::Grab(_)) {
                        self.grab(at(touch), cx)
                    } else {
                        self.press(at(touch), touch.p, touch.eraser, window, cx)
                    };
                    if draws {
                        (self.touched, self.heard, self.warns) = (true, true, false);
                    }
                }
                Pen::Move(touch) => {
                    self.hover(at(touch), cx);
                    self.drag(at(touch), touch.p, straight);
                }
                Pen::Up => {
                    self.touched = false;
                    self.let_go(window, cx);
                    // Not when it goes down: the pen would be taken from the window in the middle of the stroke.
                    if !window.is_window_active() {
                        window.activate_window();
                    }
                }
            }
        }
        self.grow(cx);
        draws
    }

    /// The picture at a place in the window, and where on the page it is.
    fn cell_at(&self, at: Point<Pixels>) -> Option<(Slot, Area)> {
        if !self.bounds.contains(&at) {
            return None;
        }
        let (x, y) = self.on_page(at);
        let cells = self.sheet().cells;
        let n = cells.iter().position(|c| c.has(x, y))?;
        let first = self.page * per(self.board.layout);
        Some((self.board.layout.slot(first + n), cells[n]))
    }

    fn on_page(&self, at: Point<Pixels>) -> (f32, f32) {
        let (x, y) = (at.x - self.bounds.origin.x, at.y - self.bounds.origin.y);
        let v = self.view;
        ((f32::from(x) - v.x) / v.k, (f32::from(y) - v.y) / v.k)
    }

    fn dot(&self, at: Point<Pixels>, area: Area, p: f32) -> Dot {
        let (x, y) = self.on_page(at);
        let k = WIDE / area.w;
        Dot {
            x: (x - area.x) * k,
            y: (y - area.y - area.h / 2.) * k,
            p,
        }
    }

    /// Whether something can be pressed there that is no button.
    fn free(&self, at: Point<Pixels>) -> bool {
        // A note has a box of its own.
        let note = self.note_place().is_some_and(|b| b.contains(&at));
        self.menu.is_none() && self.bounds.contains(&at) && !note
    }

    /// The hand takes the page. False when it is not there.
    fn grab(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) -> bool {
        let free = self.free(at);
        if free {
            self.lift(cx);
            self.pan = Some(at);
            cx.notify();
        }
        free
    }

    /// The pen or the mouse goes down. False when there is nothing to draw on.
    fn press(
        &mut self,
        at: Point<Pixels>,
        p: f32,
        eraser: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.free(at) {
            return false;
        }
        let wrote = self.note.is_some();
        self.settle(cx);
        window.focus(&self.focus, cx);
        if self.space {
            self.pan = Some(at);
            return true;
        }
        let Some((slot, area)) = self.cell_at(at) else {
            self.picked = None;
            return self.press_beside(at, window, cx);
        };
        self.work_on(slot, cx);
        let dot = self.dot(at, area, p);
        let tool = if eraser { Tool::Eraser } else { self.tool };
        let draft = self.layer == Layer::Draft;
        let ink = matches!(tool, Tool::Pen | Tool::Eraser) && !draft;
        if self.plain && !ink && tool != Tool::Hand {
            self.say("给 AI 的画面只有线稿。切回「给人看」再画草稿和标记", cx);
            return true;
        }
        let mark = match tool {
            Tool::Hand => {
                self.pick(slot, area, dot, cx);
                return true;
            }
            Tool::Words => {
                // The first press beside a note is its end.
                let there = self.mark_at(slot, area, dot, cx);
                let marks = &self.board.picture(slot).marks;
                let there = there.filter(|n| matches!(*marks[*n], Mark::Words(_)));
                if !wrote || there.is_some() {
                    self.show.marks = true;
                    self.write_note(slot, dot, there, window, cx);
                }
                return true;
            }
            Tool::Pen | Tool::Eraser => {
                let erase = tool == Tool::Eraser;
                let widths = [PENS, ERASERS];
                let colors = if draft { DRAFTS } else { INKS };
                // What is drawn is seen.
                *(if draft {
                    &mut self.show.draft
                } else {
                    &mut self.show.ink
                }) = true;
                Mark::Stroke(Stroke {
                    layer: self.layer,
                    erase,
                    color: colors[self.colors[usize::from(!draft)]],
                    width: widths[usize::from(erase)][self.widths[usize::from(erase)]],
                    dots: vec![dot],
                })
            }
            Tool::Camera => Mark::Camera(dot, dot),
            Tool::Subject => Mark::Subject(vec![dot]),
            Tool::Frame => Mark::Frame(dot, dot),
        };
        self.show.marks |= !matches!(mark, Mark::Stroke(_));
        let growth = matches!(mark, Mark::Stroke(_)).then(|| self.growth(slot));
        self.live = Some(Live {
            slot,
            area,
            mark,
            hand: Hand::new(dot),
            growth,
        });
        self.grow(cx);
        cx.notify();
        true
    }

    /// It is somewhere else now. [`Desk::grow`] shows it.
    fn drag(&mut self, at: Point<Pixels>, p: f32, straight: bool) {
        if let Some(from) = self.pan {
            self.view.x += f32::from(at.x - from.x);
            self.view.y += f32::from(at.y - from.y);
            self.fits = false;
            self.pan = Some(at);
            return;
        }
        self.move_held(at);
        self.move_carried(at);
        let Some(area) = self.live.as_ref().map(|l| l.area) else {
            return;
        };
        let dot = self.dot(at, area, p);
        // Half a pixel, in units.
        let near = 0.5 / self.view.k * WIDE / area.w;
        let reach = self.reach(area);
        let Some(live) = &mut self.live else {
            return;
        };
        let erases = matches!(&live.mark, Mark::Stroke(s) if s.erase);
        match &mut live.mark {
            Mark::Camera(_, to) | Mark::Frame(_, to) => *to = dot,
            Mark::Stroke(Stroke { dots, .. }) | Mark::Subject(dots) => {
                if straight {
                    live.hand.jump(dot);
                    let first = dots[0];
                    // As wide as the hardest press, for a pen is lifted softly.
                    let p = dots.iter().fold(p, |p, d| p.max(d.p));
                    *dots = vec![Dot { p, ..first }, Dot { p, ..dot }];
                    if let Some(growth) = &mut live.growth {
                        growth.anew = true;
                    }
                } else {
                    let dot = live.hand.go(dot, if erases { 0. } else { reach });
                    if dots.last().is_none_or(|d| d.far(dot) >= near) {
                        dots.push(dot);
                    }
                }
            }
            // It is written, not drawn.
            Mark::Words(_) => {}
        }
    }

    /// Before anything else is done: what was drawn or moved stays, and what was written.
    fn settle(&mut self, cx: &mut Context<Self>) {
        self.lift(cx);
        self.end_note(cx);
    }

    /// The pen or the mouse is lifted. A note that was only pressed, once it is picked, is written in.
    fn let_go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((slot, n)) = self.lift(cx) {
            self.write_note(slot, Dot::default(), Some(n), window, cx);
        }
    }

    /// What was drawn or moved stays. Gives the note that is meant, if it was one and nothing else was done.
    fn lift(&mut self, cx: &mut Context<Self>) -> Option<(Slot, usize)> {
        self.pan = None;
        self.drop_carried(cx);
        let note = self.drop_held(cx);
        self.drop_live(cx);
        note
    }

    fn drop_live(&mut self, cx: &mut Context<Self>) {
        let Some(mut live) = self.live.take() else {
            return;
        };
        // The line ends where the hand has.
        if let Mark::Stroke(Stroke { dots, .. }) | Mark::Subject(dots) = &mut live.mark {
            if dots.last().is_some_and(|d| d.far(live.hand.at) > 0.5) {
                dots.push(live.hand.at);
            }
        }
        let slot = live.slot;
        let erased = match &live.mark {
            Mark::Stroke(stroke) if stroke.erase => Some(stroke.layer),
            _ => None,
        };
        // Where nothing is, nothing is erased.
        let nothing = erased.is_some_and(|layer| !self.board.picture(slot).drawn(layer));
        if nothing || !marks::stays(&live.mark) {
            cx.notify();
            return;
        }
        self.keep(cx);
        self.board.picture_mut(slot).marks.push(Arc::new(live.mark));
        if let Some(growth) = live.growth {
            self.grown(slot, growth);
        }
        // With nothing left of it a layer is as it was before anybody drew.
        if let Some(layer) = erased.filter(|layer| self.cleared(slot, *layer)) {
            self.board.picture_mut(slot).clear(layer);
            self.picked = None;
        }
        self.changed(cx);
    }

    /// As if nothing had been begun.
    fn stop(&mut self) {
        (self.pan, self.held, self.carried) = (None, None, None);
        if let Some(live) = self.live.take() {
            if let (Mark::Stroke(stroke), Some(growth)) = (&live.mark, live.growth) {
                self.ungrown(live.slot, stroke.layer, growth);
            }
        }
    }

    fn zoom(&mut self, at: Point<Pixels>, by: f32, cx: &mut Context<Self>) {
        self.end_note(cx);
        let (x, y) = self.on_page(at);
        let k = (self.view.k * by).clamp(0.1, 12.);
        self.view.x += x * (self.view.k - k);
        self.view.y += y * (self.view.k - k);
        self.view.k = k;
        self.fits = false;
        cx.notify();
    }

    fn mouse_lifted(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.touched {
            return;
        }
        let drew = matches!(
            self.live,
            Some(Live {
                growth: Some(_),
                ..
            })
        );
        self.let_go(window, cx);
        // Once is enough, and only where a tablet's driver is there.
        if drew && !self.heard && !self.warns && !self.store.knows && pen::driver() {
            self.warns = true;
            cx.notify();
        }
    }

    // The keys.

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        let (ctrl, shift) = (key.modifiers.control, key.modifiers.shift);
        if key.modifiers.platform || key.modifiers.alt && !ctrl && self.live.is_none() {
            return;
        }
        if self.player.is_some() {
            return self.play_key(event, cx);
        }
        if self.menu.take().is_some() {
            cx.notify();
            if key.key == "escape" {
                cx.stop_propagation();
                return;
            }
        }
        let held = event.is_held;
        // What is typed is no order, but some are the same everywhere.
        if self.writes(window, cx) {
            match (ctrl, key.key.as_str()) {
                (false, "escape") => {
                    self.settle(cx);
                    window.focus(&self.focus, cx);
                    return cx.stop_propagation();
                }
                (false, "tab") => {
                    self.next_field(shift, window, cx);
                    return cx.stop_propagation();
                }
                (false, "pageup" | "pagedown") => {}
                (true, "s" | "e" | "o" | "n" | "z" | "y" | "v") => {}
                _ => return,
            }
        }
        match (ctrl, key.key.as_str()) {
            (true, "d") if !held => self.double_shot(cx),
            (true, "enter") if !held => self.insert_shot(cx),
            (true, "delete" | "backspace") if !held => self.remove_shot(cx),
            (true, "left") => self.shift_shot(true, cx),
            (true, "right") => self.shift_shot(false, cx),
            (false, "delete" | "backspace") => self.remove_picked(cx),
            (true, "c") if !held => self.copy(shift, window, cx),
            (true, "v") if !held => self.paste(cx),
            (true, "s") if !held && shift => self.ask_save_as(cx),
            (true, "s") if !held => self.ask_save_picture(false, cx),
            (true, "e") if !held && shift => self.ask_files(cx),
            (true, "e") if !held => self.ask_save_pdf(cx),
            (true, "o") if !held => self.ask_open(cx),
            (true, "n") if !held => self.begin_new(cx),
            (true, "z") => self.step(!shift, cx),
            (true, "y") => self.step(false, cx),
            (false, "p") if !held => self.play(window, cx),
            (false, "v") => self.take(Tool::Hand, cx),
            (false, "t") => self.take(Tool::Words, cx),
            (false, "b") => self.take(Tool::Pen, cx),
            (false, "e") => self.take(Tool::Eraser, cx),
            (false, "a") => self.take(Tool::Camera, cx),
            (false, "s") => self.take(Tool::Subject, cx),
            (false, "r") => self.take(Tool::Frame, cx),
            (false, "1") => self.draw_on(Layer::Draft, cx),
            (false, "2") => self.draw_on(Layer::Ink, cx),
            (false, "f") if !held => self.look(!self.alone, cx),
            (_, "0") => self.look(false, cx),
            (true, "=" | "+") => self.zoom_by_key(true, cx),
            (true, "-" | "_") => self.zoom_by_key(false, cx),
            (false, "[") => self.widen(false, cx),
            (false, "]") => self.widen(true, cx),
            (false, "tab") => self.go_by(if shift { -1 } else { 1 }, cx),
            (false, "pageup") => self.go_page(self.page.saturating_sub(1), cx),
            (false, "pagedown") => self.go_page(self.page + 1, cx),
            (false, "space") => {
                self.space = true;
                cx.notify();
            }
            (false, "escape") => {
                if self.live.is_some() || self.held.is_some() || self.carried.is_some() {
                    self.stop();
                    cx.notify();
                } else if self.picked.take().is_some() {
                    cx.notify();
                } else if self.alone {
                    self.look(false, cx);
                }
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    fn key_up(&mut self, event: &KeyUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key == "space" {
            self.space = false;
            cx.notify();
        }
    }

    fn take(&mut self, tool: Tool, cx: &mut Context<Self>) {
        (self.tool, self.picked) = (tool, None);
        cx.notify();
    }

    fn draw_on(&mut self, layer: Layer, cx: &mut Context<Self>) {
        self.layer = layer;
        *(match layer {
            Layer::Draft => &mut self.show.draft,
            Layer::Ink => &mut self.show.ink,
        }) = true;
        if !matches!(self.tool, Tool::Pen | Tool::Eraser) {
            self.tool = Tool::Pen;
        }
        cx.notify();
    }
}

/// A file's name without how it ends.
fn name(path: &Path) -> String {
    let stem = path.file_stem().unwrap_or_default();
    stem.to_string_lossy().into_owned()
}

/// The folder, or the nearest around it that is there: a dialog cannot begin in one that is not.
fn existing(folder: &Path) -> PathBuf {
    let there = folder.ancestors().find(|f| f.is_dir());
    there.unwrap_or(folder).into()
}

fn put(png: &[u8], made: &Made, window: &Window, cx: &mut App) -> Result<(), String> {
    // Tests have a clipboard of their own.
    if cfg!(test) {
        let image = gpui::Image::from_bytes(gpui::ImageFormat::Png, png.to_vec());
        cx.write_to_clipboard(gpui::ClipboardItem::new_image(&image));
        return Ok(());
    }
    let window = pen::handle(window).ok_or("剪贴板用不了")?;
    crate::clip::put(window, png, &made.dib())
}
