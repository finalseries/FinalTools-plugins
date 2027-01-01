//! The canvas in its window: what is there, what is done with it, and what comes of it.

mod account;
mod bars;
mod fan;
mod hands;
mod large;
#[cfg(test)]
mod look;
mod menus;
mod motion;
mod parts;
mod shelf;
mod shown;
mod stage;
mod talk;
#[cfg(test)]
mod tests;
mod words;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{
    ClipboardEntry, ClipboardItem, Context, Entity, FocusHandle, Focusable, PathPromptOptions,
    Pixels, Point, SharedString, Task, Window,
};
use lang::{tr, trf, Text};

use super::app;
use super::book::{self, Board, Book, Closed, Kept, Listed, Results, View};
use super::graph::{Draw, Given, Graph, Id, Kind, Link};
use super::layout::{self, Area, BESIDE};
use super::library::{self, Gone};
use super::mail::Mail;
use super::queue::{Busy, Queue, State};
use super::sign_in::SignIn;
use super::theme;
use super::work::{self, News, Ways, SIGNED_OUT, STOPPED};
use crate::api::Lane;
use crate::wallet::Wallet;
use account::Sheet;
use lang::Spoken;
use large::Large;
use motion::Moves;
use shelf::Shelf;
use shown::Pictures;
use talk::{Edits, WHAT};
use words::{Field, Said};

/// How long after a change it is saved.
const SAVE: Duration = Duration::from_millis(700);
const STEPS: usize = 100;

/// What the mouse has hold of.
#[derive(Clone, Debug)]
enum Hold {
    Pan {
        from: Point<Pixels>,
        was: View,
        moved: bool,
    },
    /// `id` is the one under the mouse, and `more` that it is one of several.
    Boxes {
        id: Id,
        more: bool,
        from: (f32, f32),
        was: Vec<(Id, f32, f32)>,
        moved: bool,
    },
    /// All that lies between two corners is picked, beside what was.
    Frame {
        from: (f32, f32),
        to: (f32, f32),
        was: Vec<Id>,
    },
    Wire(Wire),
    /// Pictures of the library, on their way to the canvas.
    Shelf {
        files: Vec<PathBuf>,
        from: Point<Pixels>,
        at: Point<Pixels>,
        moved: bool,
        /// Another one of them.
        more: bool,
    },
    /// A stroke over the picture that is shown large.
    Paint,
}

/// A link that is being pulled out of a box.
#[derive(Clone, Debug)]
struct Wire {
    id: Id,
    from: (f32, f32),
    at: (f32, f32),
}

/// What is open over the canvas.
#[derive(Clone, Debug)]
enum Menu {
    /// The canvases there are. `sure`: a press on the button that deletes one was the first of two.
    Boards {
        all: Vec<Listed>,
        sure: bool,
    },
    Add,
    More,
    Set,
    Model,
    /// The better words that were sent.
    Better,
}

/// What moves, for [`Moves`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Key {
    ViewX,
    ViewY,
    ViewK,
    Shelf,
    Title,
    Left,
    Wide,
    High,
    Up,
    Due,
    Say,
    Menu,
    Large,
    Sheet,
    /// A box as it comes, its ring, the pictures behind it, and how far it is lifted.
    Born(Id),
    Ring(Id),
    Behind(Id),
    Lift(Id),
    /// The pictures of the drawing that is picked, one beside the other, and what is on its right.
    Strip(Id),
    Fan,
}

/// What a press beside a message does.
#[derive(Clone, Debug)]
enum After {
    Undo,
    PutBack(Vec<Gone>),
    Account,
}

pub struct Desk {
    focus: FocusHandle,
    ways: Ways,
    /// What there is to pay with.
    wallet: Wallet,
    /// FinalTools has a page where that is changed.
    apart: bool,
    kept: Kept,
    /// Where that is seen to, while it is open.
    sheet: Option<Sheet>,
    sign_in: SignIn,
    /// Sign-ins that were begun so far.
    numbers: u64,

    path: PathBuf,
    board: Board,
    before: Vec<Graph>,
    after: Vec<Graph>,
    /// The box whose words are typed: all of that is one step.
    typing: Option<Id>,
    dirty: bool,
    saving: Option<Task<()>>,
    /// That it cannot be saved was said.
    warned: bool,

    queue: Queue,
    mail: Mail<News>,
    /// Why there is no picture, and since when one is asked for.
    failed: HashMap<(PathBuf, Id), Spoken>,
    since: HashMap<(PathBuf, Id), Instant>,
    tick: Option<Task<()>>,

    /// From where the canvas is seen, or will be when it stands still. `eye` is from where it is now.
    view: View,
    eye: View,
    /// The size of the window.
    room: (f32, f32),
    /// All of it is in sight, until somebody moves it. `new`: it is another canvas than in the last frame.
    fit: bool,
    new: bool,
    moves: Moves<Key>,
    /// What turns and breathes is counted from here.
    began: Instant,
    /// Those that came while somebody looked.
    born: HashSet<Id>,

    /// The one box that is typed in, and what its text is.
    field: Entity<Field>,
    edits: Edits,
    /// Nobody typed in it since: keys that do something to what is picked still do.
    fresh: bool,
    /// What was typed for new drawings, and for one of a picture.
    draft: String,
    says: HashMap<Id, String>,

    pictures: Pictures,
    picked: Vec<Id>,
    link: Option<Link>,
    hold: Option<Hold>,
    /// The box the mouse is on.
    over: Option<Id>,
    menu: Option<Menu>,
    /// A picture that is shown large.
    large: Option<Large>,
    shelf: Shelf,
    said: Spoken,
    then: Option<After>,
    hush: Option<Task<()>>,
    /// Pictures are on their way and the window was to be closed: it asks, or waits for them.
    asks: bool,
    leaves: bool,
}

impl Focusable for Desk {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

/// The name of a picture, none for one that was pasted, where in the library it is from, and what is in it or why that cannot be read.
type Read = (String, Option<PathBuf>, Result<Vec<u8>, Spoken>);

impl Desk {
    pub fn new(ways: Ways, apart: bool, window: &mut Window, cx: &mut Context<Self>) -> Desk {
        app::dress(window);
        let mail: Mail<News> = Mail::default();
        let letters = mail.clone();
        cx.spawn(async move |desk, cx| loop {
            let news = letters.next().await;
            if desk.update(cx, |d, cx| d.hear(news, cx)).is_err() {
                return;
            }
        })
        .detach();
        cx.observe_window_activation(window, |d, w, cx| {
            if w.is_window_active() {
                // Whoever comes back to it is not to have it closed under their hands.
                d.leaves = false;
                // They may have been to Codex to sign in.
                d.came_back(cx);
                d.read_shelf(cx);
                cx.notify();
            }
        })
        .detach();
        // The program may go on without it, for the settings.
        cx.on_release(|d, _| {
            d.sign_in.stop();
            d.queue.stop(None);
        })
        .detach();
        let me = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| {
            me.update(cx, |d, cx| d.may_close(cx)).unwrap_or(true)
        });

        let wallet = ways.safe.load();
        // What no canvas has any more goes before one is open: nothing can be taken back into it then.
        ways.book.sweep();
        let field = cx.new(|cx| Field::new(WHAT.s(), 15., Some(22.5), cx).sends());
        cx.subscribe_in(&field, window, |desk, _, said, window, cx| {
            desk.typed(said, window, cx);
        })
        .detach();
        let shelf = Shelf::new(window, cx);
        let kept = ways.book.kept();
        let whole = View {
            x: 0.,
            y: 0.,
            k: 1.,
        };
        let mut desk = Desk {
            focus: cx.focus_handle(),
            path: ways.book.fresh(),
            ways,
            wallet,
            apart,
            kept,
            sheet: None,
            sign_in: SignIn::Idle,
            numbers: 0,
            board: Board::new(Graph::default()),
            before: Vec::new(),
            after: Vec::new(),
            typing: None,
            dirty: false,
            saving: None,
            warned: false,
            queue: Queue::default(),
            mail,
            failed: HashMap::new(),
            since: HashMap::new(),
            tick: None,
            view: whole,
            eye: whole,
            room: (0., 0.),
            fit: true,
            new: true,
            moves: Moves::new(),
            began: Instant::now(),
            born: HashSet::new(),
            field,
            // Not what it is, so that it is filled.
            edits: Edits::Paint,
            fresh: true,
            draft: String::new(),
            says: HashMap::new(),
            pictures: Pictures::default(),
            picked: Vec::new(),
            link: None,
            hold: None,
            over: None,
            menu: None,
            large: None,
            shelf,
            said: Spoken::default(),
            then: None,
            hush: None,
            asks: false,
            leaves: false,
        };
        if let Some((path, board)) = desk.book().latest() {
            desk.put(path, board);
        }
        desk.read_shelf(cx);
        window.focus(&desk.field.focus_handle(cx), cx);
        desk
    }

    fn book(&self) -> &Book {
        &self.ways.book
    }

    /// How a new drawing is set: as the last one was.
    fn usual(&self) -> Draw {
        self.kept.draw.clone().unwrap_or_default()
    }

    /// The next one is to be set like this one.
    fn remember(&mut self, draw: &Draw) {
        let draw = Draw {
            text: String::new(),
            count: 1,
            paint: None,
            ..draw.clone()
        };
        if self.kept.draw.as_ref() != Some(&draw) {
            self.kept.draw = Some(draw);
            let _ = self.book().keep(&self.kept);
        }
    }

    /// The person wants it.
    pub fn front(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        (self.leaves, self.asks) = (false, false);
        window.activate_window();
        cx.notify();
    }

    /// The language is another now. What is drawn is said anew by itself; the rest was handed to somebody.
    pub fn say_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.set_window_title(app::title());
        let hint = self.hint();
        self.field.update(cx, |f, _| f.hint(hint));
        self.shelf.find.update(cx, |f, _| f.hint(shelf::FIND.s()));
        if let Some(sheet) = &self.sheet {
            sheet.hint(cx);
        }
        if let Some(Menu::Boards { all, .. }) = &mut self.menu {
            *all = self.ways.book.list();
        }
        cx.notify();
    }

    /// What was typed before the window was there is of a new drawing. What stands there already stays.
    pub fn write(&mut self, text: &str, cx: &mut Context<Self>) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        self.end_typing(cx);
        self.pick_none();
        (self.menu, self.large) = (None, None);
        if !self.draft.is_empty() {
            self.draft.push('\n');
        }
        self.draft.push_str(text);
        self.refill(cx);
        cx.notify();
    }

    /// Before the program ends. Whether all is saved.
    pub fn keep_latest(&mut self, cx: &mut Context<Self>) -> bool {
        self.end_typing(cx);
        self.save(cx)
    }

    fn say(&mut self, what: impl Into<Spoken>, cx: &mut Context<Self>) {
        self.say_with(what, None, cx);
    }

    fn say_with(&mut self, what: impl Into<Spoken>, then: Option<After>, cx: &mut Context<Self>) {
        (self.said, self.then) = (what.into(), then);
        self.hush = Some(cx.spawn(async move |desk, cx| {
            cx.background_executor().timer(Duration::from_secs(6)).await;
            let _ = desk.update(cx, |desk, cx| {
                desk.hush(cx);
            });
        }));
        cx.notify();
    }

    fn hush(&mut self, cx: &mut Context<Self>) {
        self.said = Spoken::default();
        self.then = None;
        cx.notify();
    }

    fn do_after(&mut self, cx: &mut Context<Self>) {
        match self.then.take() {
            Some(After::Undo) => self.step(true, cx),
            Some(After::PutBack(gone)) => self.put_back(gone, cx),
            Some(After::Account) => self.open_sheet(cx),
            None => {}
        }
        self.hush(cx);
    }

    // The canvases.

    fn put(&mut self, path: PathBuf, board: Board) {
        (self.path, self.board) = (path, board);
        (self.fit, self.new) = (self.board.view.is_none(), true);
        self.view = self.board.view.unwrap_or(self.view);
        self.before.clear();
        self.after.clear();
        self.picked.clear();
        self.says.clear();
        self.born.clear();
        self.moves.still = true;
        (self.typing, self.link, self.hold, self.large) = (None, None, None, None);
    }

    fn open(&mut self, path: &Path, cx: &mut Context<Self>) {
        self.menu = None;
        if path == self.path {
            return cx.notify();
        }
        if !self.save(cx) {
            return;
        }
        match book::read(path) {
            Ok(board) => self.put(path.into(), board),
            Err(Closed::Newer) => {
                return self.say(
                    Text::new(
                        "这张画布是新版插件存的，更新后才能打开",
                        "A newer version of this extension saved this canvas. Update to open it.",
                    ),
                    cx,
                )
            }
            Err(Closed::Unreadable) => {
                return self.say(
                    Text::new(
                        "这张画布读不了，文件留着没动",
                        "This canvas can’t be read. Its file wasn’t changed.",
                    ),
                    cx,
                )
            }
        }
        cx.notify();
    }

    fn new_board(&mut self, cx: &mut Context<Self>) {
        self.menu = None;
        if self.save(cx) {
            let path = self.book().fresh();
            self.put(path, Board::new(Graph::default()));
            cx.notify();
        }
    }

    /// Takes this canvas away, and shows the next one.
    fn delete_board(&mut self, cx: &mut Context<Self>) {
        self.menu = None;
        if self.queue.has(&self.path) {
            return self.say(Text::new(
                "这张画布还有图在画，画完或停止后再删",
                "Images are still being created on this canvas. Delete it once they finish or you stop them."
            ), cx);
        }
        if self.path.exists() && std::fs::remove_file(&self.path).is_err() {
            return self.say(
                Text::new("没删掉，稍后再试", "Couldn’t delete this. Try again later."),
                cx,
            );
        }
        self.dirty = false;
        match self.book().latest() {
            Some((path, board)) => self.put(path, board),
            None => {
                let path = self.book().fresh();
                self.put(path, Board::new(Graph::default()));
            }
        }
        cx.notify();
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.dirty = true;
        self.saving = Some(cx.spawn(async move |desk, cx| {
            cx.background_executor().timer(SAVE).await;
            let _ = desk.update(cx, |d, cx| d.save(cx));
        }));
        cx.notify();
    }

    /// Whether all of it is saved.
    fn save(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.dirty {
            return true;
        }
        self.board.view = (!self.fit).then_some(self.view);
        let kept = self.book().save(&self.path, &self.board).is_ok();
        if !kept && !self.warned {
            self.warned = true;
            self.say(
                Text::new(
                    "画布没存下来：看看磁盘是不是满了",
                    "Couldn’t save the canvas. Check whether your disk is full.",
                ),
                cx,
            );
        }
        self.dirty = !kept;
        self.warned &= !kept;
        kept
    }

    // The steps.

    /// Before a step.
    fn keep(&mut self, cx: &mut Context<Self>) {
        self.end_typing(cx);
        self.after.clear();
        if self.before.last() != Some(&self.board.graph) {
            self.before.push(self.board.graph.clone());
        }
        if self.before.len() > STEPS {
            self.before.remove(0);
        }
    }

    fn end_typing(&mut self, cx: &mut Context<Self>) {
        if self.typing.take().is_some() {
            // From here on the canvas takes it back.
            self.field.update(cx, |f, _| f.forget());
        }
    }

    fn step(&mut self, back: bool, cx: &mut Context<Self>) {
        self.end_typing(cx);
        let (from, to) = if back {
            (&mut self.before, &mut self.after)
        } else {
            (&mut self.after, &mut self.before)
        };
        // One that changed nothing is none.
        while from.last() == Some(&self.board.graph) {
            from.pop();
        }
        let Some(mut graph) = from.pop() else {
            return;
        };
        graph.number_from(self.board.graph.last());
        to.push(std::mem::replace(&mut self.board.graph, graph));
        self.link = None;
        let graph = &self.board.graph;
        self.picked.retain(|id| graph.node(*id).is_some());
        self.large = None;
        self.refill(cx);
        self.changed(cx);
    }

    // The boxes.

    fn pick(&mut self, id: Id) {
        self.picked = vec![id];
        self.link = None;
        self.board.graph.raise(id);
    }

    fn pick_none(&mut self) {
        (self.picked, self.link) = (Vec::new(), None);
    }

    /// The one box that is picked.
    fn one(&self) -> Option<Id> {
        match self.picked[..] {
            [id] => Some(id),
            _ => None,
        }
    }

    /// The size a box will have.
    fn size_of(kind: &Kind) -> (f32, f32) {
        let mut one = Board::new(Graph::default());
        let id = one.graph.add(0., 0., kind.clone());
        let node = one.graph.node(id);
        node.map_or((0., 0.), |n| layout::size(&one, n))
    }

    /// The part of the window where the canvas can be seen: beside the library and above the box.
    fn clear_room(&self) -> Area {
        let left = self.shelf.wide();
        Area {
            x: left + 55.,
            y: 76.,
            w: (self.room.0 - left - 110.).max(200.),
            h: (self.room.1 - 76. - 124.).max(160.),
        }
    }

    /// A new box with its corner there, where it is the one that is picked. It is one step with the link from `with`.
    fn add(
        &mut self,
        kind: Kind,
        (x, y): (f32, f32),
        with: Option<Id>,
        cx: &mut Context<Self>,
    ) -> Id {
        self.keep(cx);
        if self.board.graph.nodes.is_empty() {
            // It comes where the box was, and the box goes down.
            (self.view.k, self.fit) = (1., false);
        }
        let id = self.board.graph.add(x, y, kind);
        self.born.insert(id);
        let linked = with.map_or(Ok(()), |from| self.board.graph.link(from, id));
        self.pick(id);
        self.changed(cx);
        if let Err(why) = linked {
            self.say(why, cx);
        }
        id
    }

    /// Into the middle of what is in sight, where there is room.
    fn add_here(&mut self, kind: Kind, cx: &mut Context<Self>) -> Id {
        let size = Self::size_of(&kind);
        let room = self.clear_room();
        let middle = (room.x + room.w / 2., room.y + room.h / 2.);
        if self.board.graph.nodes.is_empty() {
            self.view.k = 1.;
        }
        let (x, y) = self.view.world(middle);
        let at = (x - size.0 / 2., y - size.1 / 2.);
        let at = layout::free(&self.board, at, size);
        let id = self.add(kind, at, None, cx);
        self.reveal(id);
        id
    }

    /// A drawing beside a box, or there, which goes on from it.
    fn go_on(
        &mut self,
        from: Id,
        text: String,
        at: Option<(f32, f32)>,
        cx: &mut Context<Self>,
    ) -> Option<Id> {
        let graph = &self.board.graph;
        let node = graph.node(from)?;
        let draw = match &node.kind {
            // As that one was made, but only one of it.
            Kind::Draw(draw) => Draw {
                text,
                count: 1,
                paint: None,
                ..draw.clone()
            },
            _ => Draw {
                text,
                ..self.usual()
            },
        };
        let kind = Kind::Draw(draw);
        let (own, new) = (layout::area(&self.board, node), Self::size_of(&kind));
        let at = match at {
            Some((x, y)) => (x + layout::OFF, y - new.1 / 2.),
            None => (own.x + own.w + BESIDE, own.y + (own.h - new.1) / 2.),
        };
        let at = layout::free(&self.board, at, new);
        let id = self.add(kind, at, Some(from), cx);
        self.reveal(id);
        Some(id)
    }

    /// Moves the canvas until the box is in sight with what belongs to it, and no more than that.
    fn reveal(&mut self, id: Id) {
        let Some(node) = self.board.graph.node(id) else {
            return;
        };
        let a = layout::area(&self.board, node);
        let (left, top) = self.view.screen((a.x, a.y));
        let (right, bottom) = self.view.screen((a.x + a.w, a.y + a.h));
        let several = self.board.results.get(&id).is_some_and(|r| r.all.len() > 1);
        let above = if several { 136. } else { 74. };
        let by = |low: f32, high: f32, least: f32, most: f32| match () {
            () if low < least => low - least,
            () if high > most => (high - most).min(low - least),
            () => 0.,
        };
        let before = self.view;
        let side = self.shelf.wide() + 24.;
        self.view.x += by(left, right, side, self.room.0 - 60.) / self.view.k;
        self.view.y += by(top, bottom + 44., above, self.room.1 - 126.) / self.view.k;
        self.fit &= self.view == before;
    }

    fn remove(&mut self, cx: &mut Context<Self>) {
        self.keep(cx);
        if let Some(link) = self.link.take() {
            self.board.graph.unlink(link);
        }
        let picked = std::mem::take(&mut self.picked);
        self.board.graph.remove(&picked);
        self.large = None;
        self.changed(cx);
        if !picked.is_empty() {
            self.say_with(
                Text::new("已从画布拿掉", "Removed from the canvas"),
                Some(After::Undo),
                cx,
            );
        }
    }

    fn double(&mut self, cx: &mut Context<Self>) {
        if self.picked.is_empty() {
            return;
        }
        self.keep(cx);
        let old = self.picked.clone();
        let new = self.board.graph.double(&old, 36.);
        for (old, new) in old.iter().zip(&new) {
            if let Some(results) = self.board.results.get(old).cloned() {
                self.board.results.insert(*new, results);
            }
        }
        self.picked = new;
        self.changed(cx);
    }

    /// Another setting of the drawing that is picked, or of the next one.
    fn set(&mut self, how: impl FnOnce(&mut Draw), cx: &mut Context<Self>) {
        let own = self.one().filter(|id| self.board.graph.draw(*id).is_some());
        let mut draw = match own {
            Some(id) => self.board.graph.draw(id).cloned().unwrap_or_default(),
            None => self.usual(),
        };
        how(&mut draw);
        self.remember(&draw);
        if let Some(id) = own {
            self.keep(cx);
            if let Some(own) = self.board.graph.draw_mut(id) {
                *own = draw;
            }
            self.changed(cx);
        }
        cx.notify();
    }

    /// Another one of the pictures of a drawing is the one that counts.
    fn turn_to(&mut self, id: Id, at: usize, cx: &mut Context<Self>) {
        if let Some(r) = self.board.results.get_mut(&id) {
            r.at = at.min(r.all.len().saturating_sub(1));
            self.changed(cx);
        }
    }

    // Pictures from elsewhere.

    fn choose_files(&mut self, cx: &mut Context<Self>) {
        self.menu = None;
        let to = self.takes_pictures();
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: None,
        });
        cx.spawn(async move |desk, cx| {
            if let Ok(Ok(Some(paths))) = paths.await {
                let _ = desk.update(cx, |d, cx| d.add_files(paths, to, None, cx));
            }
        })
        .detach();
    }

    /// The drawing that is picked gets what is chosen from somewhere.
    fn takes_pictures(&self) -> Option<Id> {
        self.one().filter(|id| self.board.graph.draw(*id).is_some())
    }

    /// Pictures become boxes of their own, or the picture of the box `to`; those for a drawing are linked with it.
    fn add_files(
        &mut self,
        paths: Vec<PathBuf>,
        to: Option<Id>,
        at: Option<(f32, f32)>,
        cx: &mut Context<Self>,
    ) {
        let ours = self.shelf.all.iter().map(|i| i.path.clone()).collect();
        let read = move || {
            let ours: HashSet<PathBuf> = ours;
            let one = |path: PathBuf| {
                let from = ours.contains(&path).then(|| path.clone());
                let name = path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into();
                let large = |m: std::fs::Metadata| m.len() > crate::MAX_REFERENCE_BYTES;
                if std::fs::metadata(&path).is_ok_and(large) {
                    return (name, from, Err(crate::TOO_LARGE.into()));
                }
                let bytes = std::fs::read(&path)
                    .map_err(|_| Text::new("读不了这个文件", "This file can’t be read").into());
                (name, from, bytes)
            };
            paths.into_iter().map(one).collect()
        };
        self.add_pictures(read, to, at, cx);
    }

    fn add_pictures(
        &mut self,
        read: impl FnOnce() -> Vec<Read> + Send + 'static,
        to: Option<Id>,
        at: Option<(f32, f32)>,
        cx: &mut Context<Self>,
    ) {
        let (book, path) = (self.book().clone(), self.path.clone());
        let work = cx.background_executor().spawn(async move {
            let keep = |(name, path, bytes): Read| {
                let given = bytes.and_then(|bytes| {
                    let size = book::usable(&bytes)?;
                    let file = book
                        .put(&bytes)
                        .map_err(|_| Text::new("图片存不下来", "Couldn’t save this image"))?;
                    let name = name.clone();
                    Ok(Given {
                        file: Some(file),
                        name,
                        size,
                        path,
                    })
                });
                given.map_err(|why| {
                    Spoken::of(|| {
                        let name = match name.is_empty() {
                            true => tr!("粘贴的图片", "Pasted image"),
                            false => &name,
                        };
                        trf!("{name}：{why}", "{name}: {why}")
                    })
                })
            };
            read().into_iter().map(keep).collect::<Vec<_>>()
        });
        cx.spawn(async move |desk, cx| {
            let all = work.await;
            let _ = desk.update(cx, |d, cx| {
                // It was for the canvas that was there.
                if d.path == path {
                    d.take_pictures(all, to, at, cx);
                }
            });
        })
        .detach();
    }

    fn take_pictures(
        &mut self,
        all: Vec<Result<Given, Spoken>>,
        to: Option<Id>,
        at: Option<(f32, f32)>,
        cx: &mut Context<Self>,
    ) {
        // It may have been taken away while they were read.
        let to = to.filter(|to| self.board.graph.node(*to).is_some());
        let (good, bad): (Vec<_>, Vec<_>) = all.into_iter().partition(Result::is_ok);
        let mut why = bad.into_iter().filter_map(Result::err).next();
        let mut good = good.into_iter().filter_map(Result::ok).peekable();
        if good.peek().is_some() {
            self.keep(cx);
            // The first one is in place of the picture it was laid on.
            let mut changed = false;
            if let Some(Kind::Picture(own)) = to
                .and_then(|to| self.board.graph.node_mut(to))
                .map(|n| &mut n.kind)
            {
                *own = good.next().unwrap_or_default();
                changed = true;
            }
            let draw = to.filter(|to| self.board.graph.draw(*to).is_some());
            let mut picked: Vec<Id> = to.into_iter().collect();
            if self.board.graph.nodes.is_empty() {
                (self.view.k, self.fit) = (1., false);
            }
            for (n, given) in good.enumerate() {
                // One that is there already is linked, and not laid there once more.
                let same = given.path.as_ref().and_then(|path| {
                    let mut nodes = self.board.graph.nodes.iter();
                    let same = |n: &&super::graph::Node| matches!(&n.kind, Kind::Picture(g) if g.path.as_ref() == Some(path));
                    nodes.find(same).map(|n| n.id)
                });
                let id = match same.filter(|_| draw.is_some()) {
                    Some(id) => id,
                    None => {
                        let kind = Kind::Picture(given);
                        let place = self.place_for(&kind, n, draw, at);
                        let id = self.board.graph.add(place.0, place.1, kind);
                        self.born.insert(id);
                        id
                    }
                };
                match draw.map(|draw| self.board.graph.link(id, draw)) {
                    Some(Err(said)) => why = why.or(Some(said.into())),
                    Some(Ok(())) => {}
                    None => picked.push(id),
                }
            }
            if to.is_none() {
                picked.truncate(crate::MAX_REFERENCES);
            }
            self.picked = picked;
            if let Some(id) = self.one() {
                self.reveal(id);
            }
            self.changed(cx);
            if changed {
                self.say_with(Text::new("换好了", "Replaced"), Some(After::Undo), cx);
            }
        }
        if let Some(why) = why {
            self.say(why, cx);
        }
    }

    /// Where the `n`th of some pictures goes: left of the drawing it is for, around a place, or into the middle.
    fn place_for(
        &self,
        kind: &Kind,
        n: usize,
        draw: Option<Id>,
        at: Option<(f32, f32)>,
    ) -> (f32, f32) {
        let (w, h) = Self::size_of(kind);
        let draw = draw.and_then(|d| self.board.graph.node(d));
        let place = match (draw, at) {
            (Some(node), _) => {
                let own = layout::area(&self.board, node);
                (own.x - 110. - w, own.y + (own.h - h) / 2.)
            }
            (None, at) => {
                let room = self.clear_room();
                let middle = (room.x + room.w / 2., room.y + room.h / 2.);
                let (x, y) = at.unwrap_or_else(|| self.view.world(middle));
                (x - w / 2. + n as f32 * (w + 24.), y - h / 2.)
            }
        };
        layout::free(&self.board, place, (w, h))
    }

    /// Pictures that were copied elsewhere. Words go into the box by themselves.
    fn paste(&mut self, cx: &mut Context<Self>) {
        let Some(held) = cx.read_from_clipboard() else {
            return;
        };
        let to = self.takes_pictures();
        for entry in held.entries() {
            match entry {
                ClipboardEntry::ExternalPaths(paths) => {
                    return self.add_files(paths.paths().to_vec(), to, None, cx);
                }
                ClipboardEntry::Image(picture) => {
                    let bytes = picture.bytes.clone();
                    let read = move || {
                        let known = crate::api::Format::of(&bytes).is_some();
                        let bytes = if known {
                            Some(bytes)
                        } else {
                            book::as_png(&bytes)
                        };
                        let bytes =
                            bytes.ok_or_else(|| Text::new("读不了", "Can’t be read").into());
                        vec![(String::new(), None, bytes)]
                    };
                    return self.add_pictures(read, to, None, cx);
                }
                ClipboardEntry::String(_) => {}
            }
        }
    }

    // Drawing.

    /// What a press on one drawing makes.
    fn plan(&self, id: Id) -> Vec<Id> {
        let comes = |id| self.queue.busy(&self.path, id).is_some();
        let has = |id| self.board.picture(id).is_some() || comes(id);
        self.board.graph.plan(id, has)
    }

    /// What there is to draw on all of the canvas. One that lacks something is left out with what needs it: nobody pressed
    /// on it.
    fn plan_all(&self) -> Vec<Id> {
        let comes = |id| self.queue.busy(&self.path, id).is_some();
        let graph = &self.board.graph;
        let mut out: Vec<Id> = Vec::new();
        let mut all = graph.plan_all(|id| comes(id) || self.board.right(id));
        all.retain(|id| {
            let none = |r: &Id| out.contains(r) && self.board.picture(*r).is_none();
            let lacks = graph.lacks(*id).is_some() || graph.references(*id).iter().any(none);
            if lacks {
                out.push(*id);
            }
            !lacks
        });
        all
    }

    /// How many pictures those are.
    fn count(&self, plan: &[Id]) -> u32 {
        let draws = plan.iter().filter_map(|id| self.board.graph.draw(*id));
        draws.map(|d| d.count).sum()
    }

    fn draw(&mut self, id: Id, cx: &mut Context<Self>) {
        let plan = self.plan(id);
        for id in &plan {
            if let Some(why) = self.board.graph.lacks(*id) {
                self.pick(*id);
                self.reveal(*id);
                return self.say(why, cx);
            }
        }
        self.start(&plan, cx);
    }

    fn draw_all(&mut self, cx: &mut Context<Self>) {
        let plan = self.plan_all();
        if plan.is_empty() {
            return self.say(
                Text::new(
                    "没有要画的：都画好了，或还没写提示词",
                    "Nothing to create. Everything is done, or has no prompt yet.",
                ),
                cx,
            );
        }
        self.start(&plan, cx);
    }

    fn start(&mut self, plan: &[Id], cx: &mut Context<Self>) {
        self.end_typing(cx);
        // It may have changed since the last look.
        self.wallet = self.ways.safe.load();
        for id in plan {
            let Some(draw) = self.board.graph.draw(*id) else {
                continue;
            };
            if self.wallet.auth(draw.lane).is_err() {
                return self.open_sheet_for(plan, draw.lane, cx);
            }
        }
        for id in plan {
            self.failed.remove(&(self.path.clone(), *id));
            if let Some(draw) = self.board.graph.draw(*id).cloned() {
                self.remember(&draw);
            }
        }
        // The pictures come back to this file if another canvas is open by then, and the example has none yet.
        self.dirty |= !self.path.exists();
        self.save(cx);
        self.queue.add(&self.path, &self.board, plan);
        self.pump(cx);
    }

    /// Asks for whatever there is room for.
    fn pump(&mut self, cx: &mut Context<Self>) {
        while let Some(order) = self.queue.next() {
            let (ways, mail) = (self.ways.clone(), self.mail.clone());
            std::thread::spawn(move || work::run(&ways, &order, &|news| mail.send(news)));
        }
        self.mark_since();
        if self.tick.is_none() && !self.queue.is_empty() {
            // What is on its way breathes, or else only the seconds go on.
            let each = if cx.reduce_motion() { 1000 } else { 33 };
            let each = Duration::from_millis(each);
            self.tick = Some(cx.spawn(async move |desk, cx| loop {
                cx.background_executor().timer(each).await;
                let goes = desk.update(cx, |d, cx| {
                    cx.notify();
                    let goes = !d.queue.is_empty();
                    if !goes {
                        d.tick = None;
                    }
                    goes
                });
                if !goes.unwrap_or(false) {
                    return;
                }
            }));
        }
        cx.notify();
    }

    /// The seconds are counted from when the first one of a drawing was asked for.
    fn mark_since(&mut self) {
        let queue = &self.queue;
        self.since
            .retain(|(path, id), _| queue.busy(path, *id).is_some());
        for id in self.ids() {
            let asked = |b: Busy| b.asked + b.words > 0 || b.waits.is_some();
            if self.queue.busy(&self.path, id).is_some_and(asked) {
                let key = (self.path.clone(), id);
                self.since.entry(key).or_insert_with(Instant::now);
            }
        }
    }

    fn ids(&self) -> Vec<Id> {
        self.board.graph.nodes.iter().map(|n| n.id).collect()
    }

    /// All that was not sent yet is not, or only what is for one drawing.
    fn stop(&mut self, of: Option<Id>, cx: &mut Context<Self>) {
        let path = self.path.clone();
        let of = of.map(|id| (path.as_path(), id));
        let (gone, lost) = self.queue.stop(of);
        for id in lost {
            self.failed.remove(&(self.path.clone(), id));
        }
        self.mark_since();
        let left = match of {
            Some((path, id)) => self.queue.busy(path, id).map_or(0, |b| b.asked),
            None => self.queue.len(),
        };
        let said = Spoken::of(|| {
            let rest = match left {
                0 => String::new(),
                n => trf!(
                    zh: ("；{n} 张已经送出，画好仍会存下"),
                    en: (" {} already sent will still be saved.", lang::count(n, "image", "images"))
                ),
            };
            trf!(
                zh: ("停了 {gone} 张{rest}"),
                en: ("Stopped {}.{rest}", lang::count(gone, "image", "images"))
            )
        });
        self.say(said, cx);
        self.leave_if_done(cx);
    }

    fn hear(&mut self, news: News, cx: &mut Context<Self>) {
        match news {
            News::Waits(job, seconds) => self.queue.goes(job, State::Waits(seconds)),
            News::Words(job) => self.queue.goes(job, State::Words),
            News::Goes(job) => self.queue.goes(job, State::Asked),
            News::Code(number, code) => self.sign_in.code_came(number, code),
            News::Signed(number, done) => self.signed(number, done, cx),
            News::Done(job, done) => {
                let done = *done;
                // The sign-in may have been renewed for it, or found to be over.
                self.wallet_changed(cx);
                if done
                    .as_ref()
                    .is_err_and(|why| *why == Spoken::from(SIGNED_OUT))
                {
                    self.signed_out(cx);
                }
                let file = done.as_ref().ok().map(|d| d.0.file.clone());
                if let Some(over) = self.queue.over(job, file.as_deref()) {
                    let key = |id| (over.board.clone(), id);
                    for id in &over.lost {
                        let why = Text::new(
                            "前面的图没画成，这张没有画",
                            "An image this one needs wasn’t created, so this one wasn’t either.",
                        );
                        self.failed.insert(key(*id), why.into());
                    }
                    match done {
                        Ok((made, said)) => {
                            let add = |board: &mut Board| {
                                let results = board.results.entry(over.node).or_default();
                                results.add(made, over.first);
                            };
                            self.add_to(&over.board, add, cx);
                            if let Some(said) = said {
                                self.say(said, cx);
                            }
                        }
                        // The button for that was pressed.
                        Err(why) if why == Spoken::from(STOPPED) => {}
                        Err(why) => {
                            self.failed.insert(key(over.node), why);
                        }
                    }
                }
                self.pump(cx);
                self.read_shelf(cx);
                self.leave_if_done(cx);
            }
        }
        cx.notify();
    }

    /// Something comes for a canvas, which may be another one than is open.
    fn add_to(&mut self, path: &Path, how: impl FnOnce(&mut Board), cx: &mut Context<Self>) {
        if path == self.path {
            how(&mut self.board);
            return self.changed(cx);
        }
        // One that cannot be read is left alone: the picture is in the Downloads folder.
        if let Ok(mut board) = book::read(path) {
            how(&mut board);
            if self.book().save(path, &board).is_err() {
                self.say(
                    Text::new(
                        "画布没存下来：看看磁盘是不是满了",
                        "Couldn’t save the canvas. Check whether your disk is full.",
                    ),
                    cx,
                );
            }
        }
    }

    // The pictures made.

    fn made(&self, id: Id) -> Option<&book::Made> {
        self.board.results.get(&id).and_then(Results::now)
    }

    /// The file of a box' picture where the person has it.
    fn file_of(&self, id: Id) -> Option<PathBuf> {
        let path = match &self.board.graph.node(id)?.kind {
            Kind::Picture(given) => given.path.clone(),
            _ => self.made(id)?.path.clone(),
        };
        path.filter(|p| p.is_file())
    }

    fn show_file(&mut self, path: Option<PathBuf>, cx: &mut Context<Self>) {
        self.menu = None;
        match path.filter(|p| p.is_file()) {
            Some(path) => cx.reveal_path(&path),
            None => self.say(
                Text::new(
                    "文件已经不在那里了；「存到下载」可以再存一份",
                    "The file isn’t there anymore. Save to Downloads makes another copy.",
                ),
                cx,
            ),
        }
        cx.notify();
    }

    fn save_again(&mut self, id: Id, cx: &mut Context<Self>) {
        self.menu = None;
        let Some(made) = self.made(id).cloned() else {
            return;
        };
        let (o, end) = (
            &made.origin,
            made.file.rsplit_once('.').map_or("png", |f| f.1),
        );
        let name = crate::name::file_name(&o.model, Some(made.size), o.created, &o.prompt, end);
        let bytes = std::fs::read(self.book().picture(&made.file));
        let folder = self.ways.downloads.clone();
        let path = folder.zip(bytes.ok());
        let path = path.and_then(|(folder, bytes)| book::give(&folder, &name, &bytes).ok());
        let Some(path) = path else {
            return self.say(
                Text::new(
                    "没存成：看看磁盘是不是满了",
                    "Couldn’t save. Check whether your disk is full.",
                ),
                cx,
            );
        };
        if let Some(r) = self.board.results.get_mut(&id) {
            if let Some(m) = r.all.iter_mut().find(|m| m.file == made.file) {
                m.path = Some(path);
            }
        }
        self.changed(cx);
        self.read_shelf(cx);
        self.say(Text::new("已存到「下载」", "Saved to Downloads"), cx);
    }

    /// A picture as it is on the canvas.
    fn own_file(&self, id: Id) -> Option<PathBuf> {
        Some(self.book().picture(self.board.picture(id)?))
    }

    fn copy_picture(&mut self, path: Option<PathBuf>, cx: &mut Context<Self>) {
        self.menu = None;
        let Some(bytes) = path.and_then(|p| std::fs::read(p).ok()) else {
            return self.say(
                Text::new(
                    "没复制成：图片读不了",
                    "Couldn’t copy. The image can’t be read.",
                ),
                cx,
            );
        };
        let format = match crate::api::Format::of(&bytes) {
            Some(crate::api::Format::Jpeg) => gpui::ImageFormat::Jpeg,
            Some(crate::api::Format::Webp) => gpui::ImageFormat::Webp,
            _ => gpui::ImageFormat::Png,
        };
        let picture = gpui::Image::from_bytes(format, bytes);
        cx.write_to_clipboard(ClipboardItem::new_image(&picture));
        self.say(Text::new("已复制图片", "Image copied"), cx);
    }

    // Leaving.

    fn can_pay(&self, lane: Lane) -> bool {
        self.wallet.auth(lane).is_ok()
    }

    /// Whether the window may go now. If pictures are on their way it asks.
    fn may_close(&mut self, cx: &mut Context<Self>) -> bool {
        self.end_typing(cx);
        if !self.queue.is_empty() && !self.asks {
            self.asks = true;
            self.menu = None;
            cx.notify();
            return false;
        }
        // Once it was said that it cannot be saved, it may be closed all the same.
        let known = self.warned;
        self.save(cx) || known
    }

    fn leave_later(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        (self.asks, self.leaves) = (false, true);
        window.minimize_window();
        self.leave_if_done(cx);
        cx.notify();
    }

    fn leave_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save(cx);
        window.remove_window();
    }

    fn leave_if_done(&mut self, cx: &mut Context<Self>) {
        // One that is not saved stays, with what it says.
        if self.leaves && self.queue.is_empty() && self.save(cx) {
            cx.defer(|cx| {
                for window in cx.windows() {
                    let _ = window.update(cx, |_, window, _| window.remove_window());
                }
            });
        }
    }
}
