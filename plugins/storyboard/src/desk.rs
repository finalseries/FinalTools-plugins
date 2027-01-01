//! The window: a board, the hand that draws on it, and what is around it.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{
    div, point, px, App, Bounds, ClipboardEntry, Context, ExternalPaths, FocusHandle, KeyDownEvent,
    KeyUpEvent, Modifiers, PathPromptOptions, Pixels, Point, SharedString, Task, Window,
};
use lang::{tr, trf};

use crate::board::{
    Board, Dot, History, Layer, Light, Mark, Picture, Reference, Shot, Slot, Stroke, SHOTS, WIDE,
};
use crate::example;
use crate::export::{self, Made, Show};
use crate::file::{self, Seen};
use crate::hand::Hand;
use crate::icons;
use crate::marks;
use crate::pen::{self, Pen};
use crate::print;
use crate::sheet::Area;
use crate::store::{Beside, Store};
use crate::tablet::{Maker, News};
use canvas::{Cell, Growth};
use cards::Card;
use frame::{Frame, Skin, View};
use give::Give;
use lasso::{Caught, Clip, Hold, Round};
use play::{Player, Print};
use shots::{Carried, Held, Pull};
use sounds::{Sounds, Taken};
use tip::{ERASERS, LETTERS, PENS};
use words::{Fields, What, Writing};

mod bars;
mod canvas;
mod cards;
mod frame;
mod give;
mod lanes;
mod lasso;
mod light;
mod out;
mod paper;
mod pens;
mod play;
mod row;
mod shots;
mod sounds;
#[cfg(test)]
mod tests;
mod tip;
mod voice;
mod words;

/// How long after a change the board is saved. While somebody draws on, it is again and again.
const SAVE: Duration = Duration::from_secs(2);
/// How long after it could not be.
const AGAIN: Duration = Duration::from_secs(15);
/// How long the picture flies from where it was to where it will be.
const FLIGHT: f32 = 0.3;
/// How long after a line the names around the picture come back.
const CALM: Duration = Duration::from_millis(650);
/// A press of the space bar that is shorter plays; a longer one holds the picture.
const TAP: Duration = Duration::from_millis(260);
/// How far beside a picture a line may begin, in pixels.
const BESIDE: f32 = 70.;
/// How far from its last known place a pen is lifted when something of its way was missed, in pixels.
const MISSED: f32 = 8.;

const DRAFT: u32 = 0x6aa6ea;
const INKS: [u32; 5] = [0x1c1c1e, 0xd9372c, 0x1f6fd6, 0x2a8049, 0x8a8a90];

/// Whether something may be seen on its way.
static MOVES: LazyLock<bool> = LazyLock::new(|| !cfg!(test) && pen::moves());

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tool {
    /// Picks marks that are there.
    Hand,
    Pen,
    Eraser,
    Camera,
    Subject,
    Frame,
    Light,
    Words,
    /// Catches what is drawn, to move it.
    Lasso,
}

impl Tool {
    /// One of the things that the marker does.
    fn marks(self) -> bool {
        !matches!(self, Tool::Pen | Tool::Eraser | Tool::Lasso)
    }

    fn sign(self) -> &'static str {
        match self {
            Tool::Pen => icons::PEN,
            Tool::Eraser => icons::ERASER,
            Tool::Hand => icons::HAND,
            Tool::Camera => icons::CAMERA,
            Tool::Subject => icons::SUBJECT,
            Tool::Frame => icons::FRAME,
            Tool::Light => icons::LIGHT,
            Tool::Words => icons::WORDS,
            Tool::Lasso => icons::LASSO,
        }
    }
}

/// A mark that is being drawn.
struct Live {
    slot: Slot,
    mark: Mark,
    hand: Hand,
    /// How it is on the layer so far. Marks that are no strokes are not on one.
    growth: Option<Growth>,
    /// Another mark was picked when it was begun.
    was: bool,
}

/// The hand holds the picture.
struct Pan {
    from: Point<Pixels>,
    view: View,
    moved: bool,
    /// With the pen's button or the mouse's other one, which show the ring when nothing is moved.
    ring: bool,
}

/// What came of it when the hand was lifted.
#[derive(PartialEq)]
enum Did {
    Nothing,
    /// A mark is picked, and something can be done with it.
    Mark,
    /// The sign of a light that an earlier shot has was tapped.
    Lent,
    /// A shot on the wall was only tapped.
    Tap,
    /// The seconds were only tapped.
    Seconds,
}

/// A number on its way to another one.
struct Glide {
    from: f32,
    to: f32,
    since: Option<Instant>,
}

impl Glide {
    fn new(at: f32) -> Glide {
        Glide {
            from: at,
            to: at,
            since: None,
        }
    }

    fn now(&self) -> f32 {
        let Some(since) = self.since else {
            return self.to;
        };
        let left = 1. - (since.elapsed().as_secs_f32() / 0.25).min(1.);
        self.to + (self.from - self.to) * left.powi(3)
    }

    /// True as long as it is on its way.
    fn go(&mut self, to: f32) -> bool {
        if to != self.to {
            (self.from, self.to) = (self.now(), to);
            self.since = MOVES.then(Instant::now);
        }
        let done = self.since.is_none_or(|s| s.elapsed().as_secs_f32() > 0.25);
        if done {
            self.since = None;
        }
        !done
    }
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
    /// The window it is in, which the clipboard wants to know.
    own: gpui::AnyWindowHandle,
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
    /// What the marker does when it is taken.
    marker: Tool,
    /// The layer of the pen that was in the hand last, and the one that is erased if it is always the same.
    layer: Layer,
    rubs: Option<Layer>,
    /// Which of [`PENS`] for the draft and for the ink, of [`ERASERS`] and of [`LETTERS`].
    widths: [usize; 4],
    color: usize,
    show: Show,

    /// The picture that is worked on.
    slot: Slot,
    /// All shots are seen.
    wall: bool,
    /// The board is [the one to look at](example), not one of the person's own.
    example: bool,
    /// The shots are still where they are on the wall, while the picture flies away from it.
    gone: bool,
    view: View,
    /// It is where it belongs, whatever size the window has.
    fits: bool,
    /// From where it flies there, and since when.
    fly: Option<(View, Instant)>,
    /// To which side the shot before went.
    slide: Option<(f32, Instant)>,
    /// The wheel that turned the wall into a picture turns on for a while.
    quiet: Option<Instant>,
    /// The whole window.
    bounds: Bounds<Pixels>,
    cells: HashMap<Slot, Cell>,
    prints: HashMap<(Slot, Print), play::Printed>,
    /// Pieces of the screen that nobody will see again.
    old: Vec<Arc<gpui::RenderImage>>,
    live: Option<Live>,
    /// Somebody draws, so what is around the picture is not seen.
    draws: bool,
    calm: Option<Task<()>>,
    /// The mark that is picked: the picture, and which of its marks.
    picked: Option<(Slot, usize)>,
    held: Option<Held>,
    /// What the lasso has, what of it is held, and the loop that is drawn.
    caught: Option<Caught>,
    hold: Option<Hold>,
    round: Option<Round>,
    /// The tool that was in the hand before all of a shot was caught with a key.
    came: Option<Tool>,
    clip: Option<Clip>,
    /// How the light falls, for each side it was asked for.
    balls: RefCell<HashMap<(i32, u8), Arc<gpui::RenderImage>>>,
    carried: Option<Carried>,
    pull: Option<Pull>,
    player: Player,
    sounds: Sounds,
    /// How far up the row of shots is, whether the mouse is on it, and whether it was folded there.
    up: Glide,
    near: bool,
    folded: bool,
    /// The list beside the picture, and what it was measured for.
    list: gpui::ListState,
    listed: (u64, usize, usize),
    /// What is known of the shot that is worked on.
    fields: Fields,
    /// What is typed now, and in the shot of which number. All of it is one step.
    typing: Option<(usize, What)>,
    note: Option<Writing>,
    /// The page on which the board is handed over.
    give: Option<Give>,
    /// The window that asks for a printer is open.
    prints_now: bool,
    printer: fn(isize, &print::Job) -> Result<Option<usize>, String>,
    /// Where the mouse or the pen is, if it is in the window.
    over: Option<Point<Pixels>>,
    pan: Option<Pan>,
    space: Option<Instant>,

    card: Option<Card>,
    /// The one that the press closed. Its button does not open it again.
    shut: Option<Card>,
    /// Where the cards belong, by name, and where nothing is drawn because something lies there.
    spots: Rc<RefCell<HashMap<&'static str, Bounds<Pixels>>>>,
    solid: Rc<RefCell<Vec<Bounds<Pixels>>>>,
    said: SharedString,
    /// See [`Desk::warn`].
    grave: bool,
    hush: Option<Task<()>>,
    /// A pen touches. The mouse that Windows moves along with it does not count.
    touched: bool,
    /// Where it was last, and how hard it was pressed.
    nib: Option<(Point<Pixels>, f32)>,
    /// It says that no pressure comes, and of whose tablet.
    warns: Option<Maker>,
    /// It said so since it was opened.
    warned_pen: bool,
}

impl Desk {
    pub fn new(mut store: Store, window: &mut Window, cx: &mut Context<Self>) -> Desk {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let me = cx.entity().downgrade();
        // Those of the tests are no real windows.
        if !cfg!(test) {
            let me = me.clone();
            pen::listen(window, cx, !store.knows, move |what, window, cx| {
                let told = me.update(cx, |desk, cx| desk.pen(&what, window, cx));
                told.unwrap_or(false)
            });
        }
        window.on_window_should_close(cx, move |_, cx| {
            me.update(cx, |desk, cx| desk.goes(cx)).unwrap_or(true)
        });
        // The space bar is let go in another window.
        cx.observe_window_activation(window, |desk, _, _| desk.space = None)
            .detach();
        // The keys go to the picture again when what they were for is gone, such as the box of a note.
        cx.on_focus_lost(window, |desk, window, cx| window.focus(&desk.focus, cx))
            .detach();
        // The board that was open last. What cannot be read stays as it is, and is said.
        let last = store.last.clone().filter(|p| p.exists());
        let (path, seen, board, said) = match last.map(|p| (file::open(&p), file::seen(&p), p)) {
            Some((Ok(board), seen, path)) => (path, seen, board, String::new()),
            Some((Err(e), _, path)) => {
                let said = trf!("{}：{e}", "{}: {e}", name(&path));
                (store.fresh(), None, Board::default(), said)
            }
            None => (store.fresh(), None, Board::default(), String::new()),
        };
        if store.last.as_ref() != Some(&path) {
            store.last = None;
        }
        let mut desk = Desk {
            store,
            own: window.window_handle(),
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
            marker: Tool::Camera,
            layer: Layer::Ink,
            rubs: None,
            widths: [3; 4],
            color: 0,
            show: Show::default(),
            slot: Slot::default(),
            wall: false,
            example: false,
            gone: false,
            view: View {
                x: 0.,
                y: 0.,
                k: 1.,
            },
            fits: true,
            fly: None,
            slide: None,
            quiet: None,
            bounds: Bounds::default(),
            cells: HashMap::new(),
            prints: HashMap::new(),
            old: Vec::new(),
            live: None,
            draws: false,
            calm: None,
            picked: None,
            held: None,
            caught: None,
            hold: None,
            round: None,
            came: None,
            clip: None,
            balls: RefCell::default(),
            carried: None,
            pull: None,
            player: Player::default(),
            sounds: Sounds::default(),
            up: Glide::new(0.),
            near: false,
            folded: false,
            list: gpui::ListState::new(0, gpui::ListAlignment::Top, px(200.)),
            listed: (0, 0, 0),
            fields: Fields::new(window, cx),
            typing: None,
            note: None,
            give: None,
            prints_now: false,
            // No test opens a window on somebody's screen.
            printer: match cfg!(test) {
                true => |_, job| Ok(Some(job.pages)),
                false => print::ask,
            },
            over: None,
            pan: None,
            space: None,
            card: None,
            shut: None,
            spots: Rc::default(),
            solid: Rc::default(),
            said: SharedString::default(),
            grave: false,
            hush: None,
            touched: false,
            nib: None,
            warns: None,
            warned_pen: false,
        };
        desk.refill(cx);
        desk.read_sounds(cx);
        if !said.is_empty() {
            desk.warn(said, cx);
        }
        desk
    }

    /// Says something for a while.
    fn say(&mut self, what: impl Into<SharedString>, cx: &mut Context<Self>) {
        (self.said, self.grave) = (what.into(), false);
        self.hush = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(5)).await;
            let _ = this.update(cx, |desk, cx| {
                desk.said = SharedString::default();
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// The same for why something does not work, or may be lost. It is not gone before its time.
    fn warn(&mut self, what: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.say(what, cx);
        self.grave = true;
    }

    // The file.

    /// The board is another now, and will be saved soon.
    fn changed(&mut self, cx: &mut Context<Self>) {
        self.changes += 1;
        self.warned = false;
        self.refill(cx);
        self.remix();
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
                    let said = trf!("原来的文件写不进去，或被别的程序改过，现在存到「{}」", "The original file couldn’t be written, or another app changed it. The board is now saved to “{}”.",
                        name(&path)
                    );
                    self.warn(said, cx);
                }
                if self.store.last.as_ref() != Some(&path) {
                    self.store.last = Some(path.clone());
                    self.store.keep();
                }
                self.path = path;
            }
            Err(e) => self.warn(e, cx),
        }
        cx.notify();
        !self.alarm
    }

    /// Saves what is not saved yet. False when it cannot be.
    pub fn keep_now(&mut self, cx: &mut Context<Self>) -> bool {
        self.end_take(true, cx);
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
        self.warn(tr!("分镜没有存下来。再关一次就不存了，也可以先另存到别处", "The board isn’t saved. Close again to leave without saving, or save it somewhere else first."), cx);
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
        (self.picked, self.card, self.give) = (None, None, None);
        (self.player, self.sounds) = (Player::default(), Sounds::default());
        (self.changes, self.saved, self.alarm) = (0, 0, false);
        self.forget();
        (self.slot, self.wall, self.fits) = (Slot::default(), false, true);
        self.example = false;
        self.land();
        self.refill(cx);
        self.read_sounds(cx);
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
            Err(e) => self.warn(trf!("{}：{e}", "{}: {e}", name(path)), cx),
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

    /// A finished board, all shots at once. It becomes a file only when somebody changes it.
    pub fn show_example(&mut self, cx: &mut Context<Self>) {
        // One that was changed is saved first, so that this one gets another name.
        if !self.keep_now(cx) {
            return;
        }
        let name = format!("{}.{}", example::name(), file::END);
        let path = file::free(&self.store.folder.join(name));
        match example::board() {
            Ok(board) => {
                if self.turn_to(board, path, cx) {
                    (self.wall, self.example) = (true, true);
                }
            }
            Err(e) => self.warn(e, cx),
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
                self.say(trf!("已另存为「{}」", "Saved as “{}”", name(&path)), cx);
            }
            Err(e) => self.warn(e, cx),
        }
    }

    // The references.

    fn paste(&mut self, cx: &mut Context<Self>) {
        let text = cx.read_from_clipboard().and_then(|item| item.text());
        if text.is_some_and(|text| self.is_copied(&text)) {
            return self.paste_caught(cx);
        }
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
        self.say(
            tr!("剪贴板里没有图片", "There is no image on the clipboard"),
            cx,
        );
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
                Ok(made) if !file::has_room(&desk.board, made.bytes.len()) => {
                    desk.say(tr!("参考图太多了，再放分镜就存不下来。先拿掉几张", "The board can’t be saved with any more reference images. Remove a few first."), cx);
                }
                Ok(made) if Arc::ptr_eq(&place.0, &desk.place.0) => {
                    desk.show.reference = true;
                    desk.edit(slot, cx, |picture| picture.reference = Some(Arc::new(made)));
                    desk.say(tr!("参考图已经垫在这一格下面", "The reference image now lies under this shot"), cx);
                }
                Ok(_) => {}
                Err(e) => desk.warn(e, cx),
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
        if sounds::is_sound(path) {
            return self.drop_file(&path.clone(), at, cx);
        }
        // It goes to the shot it is let go on.
        let other = self.shot_at(at).filter(|n| *n < self.count());
        let slot = other.map_or(self.slot, |shot| Slot { shot, last: false });
        match other {
            Some(shot) if self.wall => self.choose(shot, cx),
            Some(_) => self.go(slot, cx),
            None => {}
        }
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
        let holds = self.live.is_some() || self.holds_caught();
        if holds || self.pull.is_some() || self.player.holds() || self.sounds.holds() {
            return self.stop(cx);
        }
        self.settle(cx);
        self.end_typing(cx);
        (self.picked, self.card) = (None, None);
        self.end_take(true, cx);
        match self.history.step(&mut self.board, back) {
            Some(slot) => {
                self.move_to(slot.unwrap_or(self.slot), cx);
                self.changed(cx);
                self.within_film();
            }
            None if back => self.say(tr!("没有可以撤销的了", "Nothing to undo"), cx),
            None => self.say(tr!("没有可以重做的了", "Nothing to redo"), cx),
        }
    }

    /// How many shots are seen. The one that is worked on is, also when nothing is in it yet.
    fn count(&self) -> usize {
        self.board.used().max(self.slot.shot + 1)
    }

    /// Goes to a picture to draw on it.
    fn go(&mut self, slot: Slot, cx: &mut Context<Self>) {
        self.settle(cx);
        self.card = None;
        self.end_film(cx);
        self.move_to(slot, cx);
    }

    fn move_to(&mut self, slot: Slot, cx: &mut Context<Self>) {
        let (from, to) = (self.slot.shot, slot.shot);
        if from != to && !self.player.timed() {
            self.land();
            if self.wall {
                self.shift_view(to);
            } else if *MOVES {
                self.slide = Some(((to as f32 - from as f32).signum(), Instant::now()));
            }
        }
        self.work_on(slot, cx);
        if from != to {
            if self.wall {
                self.fly_home();
            } else {
                self.fits = true;
            }
        }
    }

    /// Another shot is the one that all others are counted from. It stays where it is in the window.
    fn shift_view(&mut self, to: usize) {
        let shots = self.count().max(to + 1);
        let (x, y) = self
            .frame()
            .apart(self.on_wall(), self.slot.shot, to, shots);
        self.view.x += x * self.view.k;
        self.view.y += y * self.view.k;
    }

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

    /// The shot on the wall is worked on where it is.
    fn choose(&mut self, shot: usize, cx: &mut Context<Self>) {
        if shot != self.slot.shot {
            self.shift_view(shot);
            self.fits = false;
        }
        self.work_on(Slot { shot, last: false }, cx);
    }

    fn go_by(&mut self, by: isize, cx: &mut Context<Self>) {
        let shot = self.slot.shot;
        match shot.checked_add_signed(by) {
            Some(to) if to < self.count() => self.go(
                Slot {
                    shot: to,
                    last: false,
                },
                cx,
            ),
            Some(to) if to < SHOTS && by > 0 => self.go_new(cx),
            _ => {}
        }
    }

    /// The place after the last shot.
    fn go_new(&mut self, cx: &mut Context<Self>) {
        let used = self.board.used();
        if self.slot.shot >= used {
            return self.say(
                tr!(
                    "这一格还是空的，先画了再加",
                    "This shot is still empty. Draw in it before you add another."
                ),
                cx,
            );
        }
        if used < SHOTS {
            self.go(
                Slot {
                    shot: used,
                    last: false,
                },
                cx,
            );
        }
    }

    // What is seen, and where.

    fn on_wall(&self) -> bool {
        self.wall || self.gone
    }

    fn skin(&self) -> Skin {
        match self.store.beside {
            _ if self.wall => Skin::Wall,
            Beside::Nothing => Skin::One,
            Beside::Near => Skin::Near,
            // There is no room for them there.
            Beside::List if self.sounds.mixes => Skin::One,
            Beside::List => Skin::List,
        }
    }

    fn frame(&self) -> Frame {
        Frame {
            w: f32::from(self.bounds.size.width),
            h: f32::from(self.bounds.size.height),
            ratio: self.board.ratio(),
            skin: self.skin(),
            open: self.store.open,
            runs: self.player.runs(),
            mixes: self.sounds.mixes,
            up: self.up.now(),
            row: self.row_high(),
        }
    }

    fn home(&self) -> View {
        self.frame().home(self.slot.shot, self.count())
    }

    /// The picture is where it belongs.
    fn land(&mut self) {
        (self.fly, self.slide, self.gone) = (None, None, false);
        if self.fits {
            self.view = self.home();
        }
    }

    /// The picture goes from where it is to where it belongs now.
    fn fly_home(&mut self) {
        self.fits = true;
        if *MOVES {
            self.fly = Some((self.view, Instant::now()));
        } else {
            self.land();
        }
    }

    /// Where the picture is in this moment.
    fn settle_view(&mut self, window: &mut Window) {
        self.bounds.size = window.viewport_size();
        // A line that is drawn down to the row does not call it.
        let near = self.near && !self.folded && self.live.is_none();
        let raised = self.frame().raised() || near;
        if self.up.go(f32::from(raised)) {
            window.request_animation_frame();
        }
        if self
            .slide
            .is_some_and(|s| s.1.elapsed().as_secs_f32() > 0.25)
        {
            self.slide = None;
        }
        if self.slide.is_some() {
            window.request_animation_frame();
        }
        if !self.fits || self.live.is_some() {
            return;
        }
        let home = self.home();
        self.view = home;
        if let Some((from, since)) = self.fly {
            let t = since.elapsed().as_secs_f32() / FLIGHT;
            if t < 1. {
                self.view = from.to(home, 1. - (1. - t).powi(3));
                window.request_animation_frame();
            } else {
                (self.fly, self.gone) = (None, false);
            }
        }
    }

    /// All shots, or the one that is worked on.
    fn show_all(&mut self, all: bool, cx: &mut Context<Self>) {
        if all == self.wall {
            return;
        }
        self.settle(cx);
        self.end_film(cx);
        (self.picked, self.card) = (None, None);
        if all {
            self.slot.last = false;
        }
        (self.wall, self.gone) = (all, !all);
        self.fly_home();
        cx.notify();
    }

    fn set_beside(&mut self, beside: Beside, cx: &mut Context<Self>) {
        self.settle(cx);
        self.store.beside = beside;
        self.store.keep();
        if !self.wall {
            self.fly_home();
        }
        cx.notify();
    }

    fn set_ratio(&mut self, ratio: usize, cx: &mut Context<Self>) {
        if ratio != self.board.ratio {
            self.settle(cx);
            self.board.ratio = ratio;
            self.fits = true;
            self.land();
            self.changed(cx);
        }
    }

    // The hand.

    fn pen(&mut self, what: &[Pen], window: &mut Window, cx: &mut Context<Self>) -> bool {
        for what in what {
            match what {
                Pen::Is(News::Mute(maker)) => {
                    (self.warns, self.warned_pen) = (Some(*maker), true);
                    cx.notify();
                }
                Pen::Is(News::Ink) if std::mem::take(&mut self.warned_pen) => {
                    self.warns = None;
                    self.say(
                        tr!(
                            "收到笔的压力了，线会随轻重变粗细",
                            "Pen pressure works. Lines now get thicker as you press harder."
                        ),
                        cx,
                    );
                }
                _ => {}
            }
        }
        // There is nothing to draw on: it presses the buttons, as a mouse.
        if self.give.is_some() {
            return false;
        }
        let scale = window.scale_factor();
        let at = |t: &pen::Touch| point(px(t.x / scale), px(t.y / scale));
        let mut draws = true;
        let how = window.modifiers();
        for what in what {
            match what {
                Pen::Down(touch) | Pen::Grab(touch) => {
                    self.hover(at(touch), cx);
                    draws = if matches!(what, Pen::Grab(_)) {
                        self.grab(at(touch), true, cx)
                    } else {
                        self.press(at(touch), touch.p, touch.eraser, window, cx)
                    };
                    self.touched |= draws;
                    self.nib = Some((at(touch), touch.p));
                }
                Pen::Move(touch) => {
                    self.hover(at(touch), cx);
                    self.drag(at(touch), touch.p, how, cx);
                    self.nib = Some((at(touch), touch.p));
                }
                Pen::Up(last) => {
                    // What is not known of the way is straight, for that is better than no line.
                    if let (Some((from, p)), Some(last)) = (self.nib.take(), last) {
                        let (to, by) = (at(last), at(last) - from);
                        if f32::from(by.x).hypot(f32::from(by.y)) > MISSED {
                            self.drag(to, p, how, cx);
                        }
                    }
                    self.touched = false;
                    self.let_go(window, cx);
                    // Not when it goes down: the pen would be taken from the window in the middle of the stroke.
                    if !window.is_window_active() {
                        window.activate_window();
                    }
                }
                Pen::Is(_) => {}
            }
        }
        self.grow(cx);
        draws
    }

    /// The picture that is worked on, in its own units.
    fn sheet(&self) -> Area {
        Area {
            x: 0.,
            y: 0.,
            w: WIDE,
            h: WIDE / self.board.ratio(),
        }
    }

    fn on_sheet(&self, at: Point<Pixels>) -> (f32, f32) {
        let v = self.view;
        ((f32::from(at.x) - v.x) / v.k, (f32::from(at.y) - v.y) / v.k)
    }

    fn dot(&self, at: Point<Pixels>, p: f32) -> Dot {
        let (x, y) = self.on_sheet(at);
        Dot {
            x,
            y: y - self.sheet().h / 2.,
            p,
        }
    }

    /// Whether something can be drawn there: nothing lies on it.
    fn free(&self, at: Point<Pixels>) -> bool {
        self.bounds.contains(&at) && !self.solid.borrow().iter().any(|b| b.contains(&at))
    }

    /// The hand takes the picture. False when it is not there.
    fn grab(&mut self, at: Point<Pixels>, ring: bool, cx: &mut Context<Self>) -> bool {
        let free = self.free(at);
        if free {
            self.lift(cx);
            self.land();
            self.card = None;
            self.pan = Some(Pan {
                from: at,
                view: self.view,
                moved: false,
                ring,
            });
            cx.notify();
        }
        free
    }

    /// The pen or the mouse goes down. False when there is something else than the picture.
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
        self.land();
        self.card = None;
        window.focus(&self.focus, cx);
        cx.notify();
        if self.space.is_some() {
            return self.grab(at, false, cx);
        }
        if self.player.runs() {
            self.pause(cx);
            return true;
        }
        self.end_film(cx);
        if !eraser && self.hold_caught(at) || self.press_other(at, cx) {
            return true;
        }
        if self.tool == Tool::Lasso && !eraser {
            if self.wall {
                self.show_all(false, cx);
            } else {
                self.begin_round(at, cx);
            }
            return true;
        }
        let dot = self.dot(at, p);
        // A line may begin beside the picture and go into it.
        let near = if self.wall || self.skin() == Skin::Near {
            10.
        } else {
            BESIDE
        };
        let more = near / self.view.k;
        let high = self.sheet().h / 2. + more;
        if dot.x < -more || dot.x > WIDE + more || dot.y.abs() > high {
            self.picked = None;
            return true;
        }
        let slot = self.slot;
        let tool = if eraser { Tool::Eraser } else { self.tool };
        let was = self.picked_light().is_some();
        if tool.marks() {
            if let Some(n) = self.mark_at(dot, cx) {
                self.pick(n, dot, cx);
                return true;
            }
        }
        self.picked = None;
        let mark = match tool {
            Tool::Hand => {
                if self.wall {
                    self.show_all(false, cx);
                } else if self.on_sign(dot) {
                    self.card = Some(Card::Lent);
                }
                return true;
            }
            // It is no pen.
            Tool::Lasso => return true,
            Tool::Words => {
                // The first press beside a note is its end.
                if !wrote {
                    self.show.marks = true;
                    self.write_note(slot, dot, None, window, cx);
                }
                return true;
            }
            Tool::Pen | Tool::Eraser => {
                let erase = tool == Tool::Eraser;
                let layer = self.rubs.filter(|_| erase).unwrap_or(self.layer);
                // What is drawn is seen.
                *self.shows(layer) = true;
                Mark::Stroke(Stroke {
                    layer,
                    erase,
                    color: match layer {
                        Layer::Draft => DRAFT,
                        Layer::Ink => INKS[self.color],
                    },
                    width: match (erase, layer) {
                        (true, _) => ERASERS[self.widths[2]],
                        (_, Layer::Ink) => PENS[self.widths[1]],
                        (_, Layer::Draft) => PENS[self.widths[0]],
                    },
                    dots: vec![dot],
                    rubs: Vec::new(),
                })
            }
            Tool::Camera => Mark::Camera(dot, dot),
            Tool::Subject => Mark::Subject(vec![dot]),
            Tool::Frame => Mark::Frame(dot, dot),
            Tool::Light => {
                let old = self.board.picture(slot).light();
                Mark::Light(Light {
                    sun: dot,
                    to: dot,
                    depth: old.map(|l| l.1.depth).unwrap_or_default(),
                    on: false,
                })
            }
        };
        self.show.marks |= !matches!(mark, Mark::Stroke(_));
        let growth = match &mark {
            Mark::Stroke(stroke) => Some(self.growth(slot, stroke.layer)),
            _ => None,
        };
        (self.draws, self.calm) = (true, None);
        self.live = Some(Live {
            slot,
            mark,
            hand: Hand::new(dot),
            growth,
            was,
        });
        self.grow(cx);
        true
    }

    /// Something else than the shot that is worked on is meant by the press.
    fn press_other(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) -> bool {
        if !self.wall && self.skin() != Skin::Near {
            return false;
        }
        match self.shot_at(at) {
            Some(shot) if shot == self.count() => self.go_new(cx),
            Some(shot) if !self.wall => self.go(Slot { shot, last: false }, cx),
            Some(shot) => {
                self.choose(shot, cx);
                return false;
            }
            None if self.wall => match self.name_at(at) {
                Some(shot) => {
                    self.choose(shot, cx);
                    self.carry(shot, at, false);
                }
                None => return false,
            },
            None => return false,
        }
        true
    }

    /// It is somewhere else now. [`Desk::grow`] shows it.
    fn drag(&mut self, at: Point<Pixels>, p: f32, how: Modifiers, cx: &mut Context<Self>) {
        if let Some(pan) = &mut self.pan {
            let by = at - pan.from;
            let (x, y) = (f32::from(by.x), f32::from(by.y));
            pan.moved |= x.hypot(y) > if pan.ring { 18. } else { 4. };
            if pan.moved {
                (self.view.x, self.view.y) = (pan.view.x + x, pan.view.y + y);
                self.fits = false;
            }
            return;
        }
        self.move_held(at);
        self.move_caught(at, how);
        self.move_carried(at, cx);
        self.move_pull(at, cx);
        self.move_grab(at, cx);
        self.move_sound(at, cx);
        if self.live.is_none() {
            return;
        }
        let dot = self.dot(at, p);
        // Half a pixel, in units.
        let near = 0.5 / self.view.k;
        let reach = self.reach();
        let Some(live) = &mut self.live else {
            return;
        };
        let erases = matches!(&live.mark, Mark::Stroke(s) if s.erase);
        match &mut live.mark {
            Mark::Camera(_, to) | Mark::Frame(_, to) => *to = dot,
            Mark::Light(light) => light.to = dot,
            Mark::Stroke(Stroke { dots, .. }) | Mark::Subject(dots) => {
                if how.alt {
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
            // They are not drawn.
            Mark::Words(_) => {}
        }
    }

    /// Before anything else is done: what was drawn or moved stays, and what was written.
    fn settle(&mut self, cx: &mut Context<Self>) {
        self.lift(cx);
        self.end_note(cx);
    }

    /// The pen or the mouse is lifted.
    fn let_go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(pan) = self.pan.take() {
            if pan.ring && !pan.moved {
                self.card = Some(Card::Ring(pan.from));
            }
            return cx.notify();
        }
        match self.lift(cx) {
            Did::Nothing => {}
            Did::Mark => self.card = Some(Card::Mark),
            Did::Lent => self.card = Some(Card::Lent),
            Did::Tap => self.show_all(false, cx),
            Did::Seconds => self.focus_field(What::Time, window, cx),
        }
    }

    /// What was drawn or moved stays.
    fn lift(&mut self, cx: &mut Context<Self>) -> Did {
        self.pan = None;
        self.drop_carried(cx);
        self.drop_grab(cx);
        self.drop_sound(cx);
        self.drop_caught(cx);
        if self.drop_pull(cx) {
            return Did::Seconds;
        }
        if self.drop_held(cx) {
            return Did::Mark;
        }
        self.drop_live(cx)
    }

    fn drop_live(&mut self, cx: &mut Context<Self>) -> Did {
        let Some(mut live) = self.live.take() else {
            return Did::Nothing;
        };
        cx.notify();
        self.calm = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(CALM).await;
            let _ = this.update(cx, |desk, cx| {
                desk.draws = false;
                cx.notify();
            });
        }));
        // The line ends where the hand has.
        if let Mark::Stroke(Stroke { dots, .. }) | Mark::Subject(dots) = &mut live.mark {
            if dots.last().is_some_and(|d| d.far(live.hand.at) > 0.5) {
                dots.push(live.hand.at);
            }
        }
        let slot = live.slot;
        if self.wall && self.only_tapped(&live.mark) {
            self.take_back(live);
            return Did::Tap;
        }
        if let Mark::Light(light) = live.mark {
            return self.drop_light(slot, light, live.was, cx);
        }
        let erased = match &live.mark {
            Mark::Stroke(stroke) if stroke.erase => Some(stroke.layer),
            _ => None,
        };
        // Where nothing is, nothing is erased.
        let nothing = erased.is_some_and(|layer| !self.board.picture(slot).drawn(layer));
        if nothing {
            return Did::Nothing;
        }
        if !marks::stays(&live.mark) {
            let sign = !live.was && self.on_sign(live.hand.at);
            return if sign { Did::Lent } else { Did::Nothing };
        }
        self.keep(cx);
        let ways = marks::ways(&live.mark);
        let stroke = matches!(live.mark, Mark::Stroke(_));
        self.board.picture_mut(slot).marks.push(Arc::new(live.mark));
        if let Some(growth) = live.growth {
            self.grown(slot, growth);
        }
        // With nothing left of it a layer is as it was before anybody drew.
        if let Some(layer) = erased.filter(|layer| self.cleared(slot, *layer)) {
            self.board.picture_mut(slot).clear(layer);
        }
        // An arrow says how the camera moves, so nobody has to write it, too.
        if let Some(ways) = ways.filter(|_| !slot.last) {
            let shot = self.board.shot_mut(slot.shot);
            if !ways.contains(&shot.way) {
                shot.way = ways[0];
            }
        }
        self.changed(cx);
        if stroke {
            return Did::Nothing;
        }
        self.picked = Some((slot, self.board.picture(slot).marks.len() - 1));
        Did::Mark
    }

    fn only_tapped(&self, mark: &Mark) -> bool {
        match mark {
            Mark::Stroke(s) => s.dots.iter().all(|d| d.far(s.dots[0]) * self.view.k < 6.),
            Mark::Light(light) => light.to.far(light.sun) < 45.,
            mark => !marks::stays(mark),
        }
    }

    /// As if nothing had been begun.
    fn stop(&mut self, cx: &mut Context<Self>) {
        self.pan = None;
        self.held = None;
        self.undo_hold();
        self.undrag(cx);
        self.undo_sound(cx);
        self.player.let_go();
        cx.notify();
        if let Some(live) = self.live.take() {
            // What is around the picture is seen again.
            (self.draws, self.calm) = (false, None);
            self.take_back(live);
        }
    }

    fn take_back(&mut self, live: Live) {
        if let (Mark::Stroke(stroke), Some(growth)) = (&live.mark, live.growth) {
            self.ungrown(live.slot, stroke.layer, growth);
        }
    }

    /// Nearer or farther. Beyond the whole picture are all of them, and near to one on the wall is that one.
    fn zoom(&mut self, at: Point<Pixels>, by: f32, cx: &mut Context<Self>) {
        if self.fly.is_some() || self.player.runs() || self.live.is_some() {
            return;
        }
        self.end_note(cx);
        self.card = None;
        cx.notify();
        let whole = self.frame().stage().w / WIDE;
        if !self.wall && by < 1. && self.view.k <= whole * 1.001 {
            self.quiet = Some(Instant::now());
            return self.show_all(true, cx);
        }
        let least = self.home().k;
        let k = (self.view.k * by).clamp(least, whole * 8.);
        if self.wall && by > 1. && k > whole * 0.8 {
            if let Some(shot) = self.shot_at(at).filter(|n| *n < self.count()) {
                self.choose(shot, cx);
            }
            self.quiet = Some(Instant::now());
            return self.show_all(false, cx);
        }
        if by < 1. && k <= least * 1.03 {
            self.fits = true;
            return self.land();
        }
        let (x, y) = self.on_sheet(at);
        self.view.x += x * (self.view.k - k);
        self.view.y += y * (self.view.k - k);
        self.view.k = k;
        self.fits = false;
    }

    /// The wheel turns on for a moment after it has changed what is seen.
    fn wheel(&mut self, at: Point<Pixels>, far: f32, cx: &mut Context<Self>) {
        let still = self.quiet.is_some_and(|q| q.elapsed().as_millis() < 400);
        if still || self.fly.is_some() {
            self.quiet = Some(Instant::now());
            return;
        }
        self.zoom(at, (far * 0.0035).exp(), cx);
    }

    fn mouse_lifted(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.touched {
            return;
        }
        self.let_go(window, cx);
    }

    // The keys.

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        let (ctrl, shift) = (key.modifiers.control, key.modifiers.shift);
        if key.modifiers.platform || key.modifiers.alt && !ctrl && self.live.is_none() {
            return;
        }
        if self.give.is_some() {
            return self.give_key(event, window, cx);
        }
        let held = event.is_held;
        // What is typed is no order, but some are the same everywhere.
        if self.writes(window, cx) {
            match (ctrl, key.key.as_str()) {
                (false, "escape") => {
                    self.settle(cx);
                    self.card = None;
                    window.focus(&self.focus, cx);
                    return cx.stop_propagation();
                }
                (false, "tab") => {
                    self.next_field(shift, window, cx);
                    return cx.stop_propagation();
                }
                (true, "s" | "e" | "o" | "n" | "z" | "y" | "v") => {}
                _ => return,
            }
        }
        if self.sounds.mixes && !ctrl && self.mix_key(&key.key, held, cx) {
            return cx.stop_propagation();
        }
        let caught = self.caught().is_some();
        let far = if shift { 10. } else { 1. };
        match (ctrl, key.key.as_str()) {
            (false, "left") if caught => self.nudge(-far, 0., cx),
            (false, "right") if caught => self.nudge(far, 0., cx),
            (false, "up") if caught => self.nudge(0., -far, cx),
            (false, "down") if caught => self.nudge(0., far, cx),
            (false, "enter") if caught => self.release(cx),
            (false, "delete" | "backspace") if caught => self.remove_caught(cx),
            (true, "d") if !held && caught => self.double_caught(cx),
            (true, "c" | "x") if !held && caught => self.copy_caught(key.key == "x", cx),
            (true, "a") if !held => self.catch_all(cx),
            (true, "d") if !held => self.double_shot(cx),
            (true, "enter") if !held => self.insert_shot(cx),
            (true, "delete" | "backspace") if !held => self.remove_shot(cx),
            (true, "left") => self.shift_shot(true, cx),
            (true, "right") => self.shift_shot(false, cx),
            (false, "delete" | "backspace") => self.remove_picked(cx),
            (true, "c") if !held => self.copy(give::Taken::Picture(self.slot), cx),
            (true, "v") if !held => self.paste(cx),
            (true, "s") if !held && shift => self.ask_save_as(cx),
            (true, "s") if !held => self.ask_save_picture(give::Taken::Picture(self.slot), cx),
            (true, "e") if !held => self.hand_over(shift, cx),
            (true, "o") if !held => self.ask_open(cx),
            (true, "n") if !held => self.begin_new(cx),
            (true, "z") => self.step(!shift, cx),
            (true, "y") => self.step(false, cx),
            (false, "p") if !held => self.play_or_pause(cx),
            (false, "m") if !held => self.record_line(cx),
            (false, "n") if !held => self.mix_or_not(cx),
            (false, "v") => self.take(Tool::Hand, cx),
            (false, "t") => self.take(Tool::Words, cx),
            (false, "b") => self.take(Tool::Pen, cx),
            (false, "e") => self.take(Tool::Eraser, cx),
            (false, "a") => self.take(Tool::Camera, cx),
            (false, "s") => self.take(Tool::Subject, cx),
            (false, "r") => self.take(Tool::Frame, cx),
            (false, "g") => self.take(Tool::Light, cx),
            (false, "l") => self.take(Tool::Lasso, cx),
            (false, "1") => self.draw_on(Layer::Draft, cx),
            (false, "2") => self.draw_on(Layer::Ink, cx),
            (false, "f") if !held && self.wall => self.show_all(false, cx),
            (false, "f") if !held => self.whole(cx),
            (_, "0") if !held => self.show_all(!self.wall, cx),
            (true, "=" | "+") => self.zoom_by_key(true, cx),
            (true, "-" | "_") => self.zoom_by_key(false, cx),
            (false, "[") => self.widen(false, cx),
            (false, "]") => self.widen(true, cx),
            (false, "tab") => self.skip(shift, cx),
            (false, "left" | "pageup") => self.skip(true, cx),
            (false, "right" | "pagedown") => self.skip(false, cx),
            (false, "home") => self.skip_to(0, cx),
            (false, "end") => self.skip_to(self.board.used().saturating_sub(1), cx),
            (false, "space") => {
                if self.player.timed() {
                    if !held {
                        self.play_or_pause(cx);
                    }
                } else if self.space.is_none() {
                    self.space = Some(Instant::now());
                    cx.notify();
                }
            }
            (false, "escape") => self.escape(cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    /// Away with what was done last.
    fn escape(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let holds = self.live.is_some() || self.held.is_some() || self.carried.is_some();
        let holds = holds || self.holds_caught();
        if holds || self.pull.is_some() || self.player.holds() || self.sounds.holds() {
            return self.stop(cx);
        }
        if self.sounds.take.is_some() {
            self.card = None;
            self.end_take(false, cx);
            return;
        }
        if self.card.take().is_some() || self.picked.take().is_some() {
            return;
        }
        if self.caught().is_some() {
            return self.release(cx);
        }
        if self.player.timed() {
            self.end_film(cx);
        } else if self.wall {
            self.show_all(false, cx);
        } else {
            self.whole(cx);
        }
    }

    /// All of the picture is seen again.
    fn whole(&mut self, cx: &mut Context<Self>) {
        self.fly_home();
        cx.notify();
    }

    fn key_up(&mut self, event: &KeyUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key == "space" {
            let tapped = self.space.take().is_some_and(|s| s.elapsed() < TAP);
            if tapped && self.pan.is_none() {
                self.play_or_pause(cx);
            }
            cx.notify();
        }
    }

    fn take(&mut self, tool: Tool, cx: &mut Context<Self>) {
        (self.tool, self.picked, self.card) = (tool, None, None);
        (self.came, self.round) = (None, None);
        self.check_caught();
        if tool.marks() {
            self.marker = tool;
        }
        cx.notify();
    }

    fn shows(&mut self, layer: Layer) -> &mut bool {
        match layer {
            Layer::Draft => &mut self.show.draft,
            Layer::Ink => &mut self.show.ink,
        }
    }

    fn draw_on(&mut self, layer: Layer, cx: &mut Context<Self>) {
        self.layer = layer;
        *self.shows(layer) = true;
        self.take(Tool::Pen, cx);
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
