//! The canvas in its window: what is there, what is done with it, and what comes of it.

mod bars;
mod boxes;
mod hands;
#[cfg(test)]
mod look;
mod shown;
#[cfg(test)]
mod tests;
mod words;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use gpui::prelude::*;
use gpui::{
    ClipboardEntry, ClipboardItem, Context, Entity, FocusHandle, Focusable, PathPromptOptions,
    Pixels, Point, SharedString, Task, Window,
};
use own_window::beside::{self, Place};

use super::app;
use super::book::{self, Board, Book, Closed, Listed, Results, View};
use super::graph::{Draw, Given, Graph, Id, Kind, Link, WORDS};
use super::layout::{self, Socket};
use super::mail::Mail;
use super::queue::Queue;
use super::theme;
use super::work::{self, News, Ways, STOPPED};
use crate::api::Lane;
use crate::shared::Handed;
use shown::Pictures;
use words::{Field, Said};

/// How long after a change it is saved.
const SAVE: Duration = Duration::from_millis(700);
/// How often it is looked whether the panel has something new, and whether the plug-in is still there.
const LOOK: Duration = Duration::from_secs(3);
const STEPS: usize = 100;
/// Between a box and the one that is made beside it.
const BESIDE: f32 = 90.;

/// What the mouse has hold of.
#[derive(Clone, Debug)]
enum Hold {
    Pan {
        from: Point<Pixels>,
        was: View,
    },
    Boxes {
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
    Edge {
        id: Id,
        from: (f32, f32),
        was: (f32, f32),
        moved: bool,
    },
}

/// A link that is being pulled out of a socket.
#[derive(Clone, Debug)]
struct Wire {
    id: Id,
    socket: Socket,
    from: (f32, f32),
    at: (f32, f32),
    /// The one that was there, and is taken off with this.
    loose: Option<Link>,
}

/// What is open over the canvas.
#[derive(Clone, Debug)]
enum Card {
    /// The canvases there are. `sure`: a press on the button that deletes one was the first of two.
    Boards {
        all: Vec<Listed>,
        sure: bool,
    },
    /// What can be added there, and be linked with that.
    Add {
        at: (f32, f32),
        with: Option<(Id, Socket)>,
    },
    Box(Id),
    Model(Id),
    Shape(Id),
    Quality(Id),
    Count(Id),
}

pub struct Desk {
    focus: FocusHandle,
    ways: Ways,
    place: Place,
    host: PathBuf,
    /// What the panel wrote for this window, and when.
    handed: Handed,
    seen: Option<SystemTime>,

    path: PathBuf,
    board: Board,
    before: Vec<Graph>,
    after: Vec<Graph>,
    /// The box that is typed in: all of that is one step.
    typing: Option<Id>,
    dirty: bool,
    saving: Option<Task<()>>,
    /// That it cannot be saved was said.
    warned: bool,

    queue: Queue,
    mail: Mail<News>,
    /// Why there is no picture, and since when one is asked for.
    failed: HashMap<(PathBuf, Id), String>,
    since: HashMap<(PathBuf, Id), Instant>,
    tick: Option<Task<()>>,

    view: View,
    /// The size of the window.
    room: (f32, f32),
    /// All of it is in sight, until somebody moves it. `new`: it is another canvas than in the last frame.
    fit: bool,
    new: bool,
    fields: HashMap<Id, Entity<Field>>,
    pictures: Pictures,
    picked: Vec<Id>,
    link: Option<Link>,
    hold: Option<Hold>,
    space: bool,
    card: Option<(Card, Point<Pixels>)>,
    /// The box whose picture is shown large.
    large: Option<Id>,
    said: SharedString,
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

impl Desk {
    pub fn new(
        ways: Ways,
        place: Place,
        host: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Desk {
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
        cx.spawn_in(window, async move |desk, cx| loop {
            cx.background_executor().timer(LOOK).await;
            if desk.update_in(cx, |d, w, cx| d.look(w, cx)).is_err() {
                return;
            }
        })
        .detach();
        cx.observe_window_activation(window, |d, w, cx| {
            if w.is_window_active() {
                // Whoever comes back to it is not to have it closed under their hands.
                d.leaves = false;
                d.look(w, cx);
            }
        })
        .detach();
        let me = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| {
            me.update(cx, |d, cx| d.may_close(cx)).unwrap_or(true)
        });

        let handed = ways.shared.load().unwrap_or_default();
        // What no canvas has any more goes before one is open: nothing can be taken back into it then.
        ways.book.sweep();
        let mut desk = Desk {
            focus: cx.focus_handle(),
            path: ways.book.fresh(),
            seen: ways.shared.changed(),
            ways,
            place,
            host,
            handed,
            board: Board::default(),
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
            view: View {
                x: 0.,
                y: 0.,
                k: 1.,
            },
            room: (0., 0.),
            fit: true,
            new: true,
            fields: HashMap::new(),
            pictures: Pictures::default(),
            picked: Vec::new(),
            link: None,
            hold: None,
            space: false,
            card: None,
            large: None,
            said: SharedString::default(),
            hush: None,
            asks: false,
            leaves: false,
        };
        let all = desk.book().list();
        let last = all
            .iter()
            .find_map(|l| Some((l, book::read(&l.path).ok()?)));
        match last {
            Some((listed, board)) => desk.put(listed.path.clone(), board),
            // Who has never been here sees what it is for.
            None if all.is_empty() => {
                let example = Graph::example(&desk.usual());
                desk.put(desk.path.clone(), Board::new(example));
            }
            None => {}
        }
        window.focus(&desk.focus, cx);
        desk
    }

    fn book(&self) -> &Book {
        &self.ways.book
    }

    /// How the panel is set, for a new drawing.
    fn usual(&self) -> Draw {
        let h = &self.handed;
        let mut draw = Draw::default();
        if !h.model.is_empty() {
            draw.lane = h.lane;
            draw.quality.clone_from(&h.quality);
            draw.take_model(h.lane, &h.model);
            draw.shape.clone_from(&h.shape);
        }
        draw
    }

    /// The panel, or the person, wants it.
    pub fn front(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        (self.leaves, self.asks) = (false, false);
        self.look(window, cx);
        window.activate_window();
        cx.notify();
    }

    /// Whether there is something new from the panel, and whether the plug-in is still there.
    fn look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.place.folder.is_dir() {
            // It was removed, with all that was here.
            self.dirty = false;
            return window.remove_window();
        }
        let seen = self.ways.shared.changed();
        if seen == self.seen {
            return;
        }
        self.seen = seen;
        if let Some(handed) = self.ways.shared.load() {
            if handed.dark != theme::dark() {
                theme::set_dark(handed.dark);
                app::dress(window);
            }
            self.handed = handed;
            cx.notify();
        }
    }

    fn say(&mut self, what: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.said = what.into();
        self.hush = Some(cx.spawn(async move |desk, cx| {
            cx.background_executor().timer(Duration::from_secs(6)).await;
            let _ = desk.update(cx, |desk, cx| {
                desk.said = SharedString::default();
                cx.notify();
            });
        }));
        cx.notify();
    }

    // The canvases.

    fn put(&mut self, path: PathBuf, board: Board) {
        (self.path, self.board) = (path, board);
        (self.fit, self.new) = (self.board.view.is_none(), true);
        self.view = self.board.view.unwrap_or(self.view);
        self.before.clear();
        self.after.clear();
        self.fields.clear();
        self.picked.clear();
        (self.typing, self.link, self.hold, self.large) = (None, None, None, None);
    }

    fn open(&mut self, path: &Path, cx: &mut Context<Self>) {
        self.card = None;
        if path == self.path {
            return cx.notify();
        }
        if !self.save(cx) {
            return;
        }
        match book::read(path) {
            Ok(board) => self.put(path.into(), board),
            Err(Closed::Newer) => return self.say("这张画布是新版插件存的，更新后才能打开", cx),
            Err(Closed::Unreadable) => return self.say("这张画布读不了，文件留着没动", cx),
        }
        cx.notify();
    }

    fn new_board(&mut self, cx: &mut Context<Self>) {
        self.card = None;
        if self.save(cx) {
            let path = self.book().fresh();
            self.put(path, Board::new(Graph::default()));
            cx.notify();
        }
    }

    /// Takes this canvas away, and shows the next one.
    fn delete_board(&mut self, cx: &mut Context<Self>) {
        self.card = None;
        if self.queue.has(&self.path) {
            return self.say("这张画布还有图在画，画完或停止后再删", cx);
        }
        self.dirty = false;
        if self.path.exists() && std::fs::remove_file(&self.path).is_err() {
            return self.say("没删掉，稍后再试", cx);
        }
        let all = self.book().list();
        let next = all
            .iter()
            .find_map(|l| Some((l, book::read(&l.path).ok()?)));
        match next {
            Some((listed, board)) => self.put(listed.path.clone(), board),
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
        // Without its folder the plug-in is gone, which `look` sees.
        if !kept && !self.warned && self.place.folder.is_dir() {
            self.warned = true;
            self.say("画布没存下来：看看磁盘是不是满了", cx);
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
        if let Some(field) = self.typing.take().and_then(|id| self.fields.get(&id)) {
            // From here on the canvas takes it back.
            field.update(cx, |f, _| f.forget());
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
        self.large = self.large.filter(|id| graph.node(*id).is_some());
        for (id, field) in &self.fields {
            if let Some(text) = graph.text(*id) {
                if field.read(cx).text() != text {
                    field.update(cx, |f, cx| f.set(text, cx));
                }
            }
        }
        self.changed(cx);
    }

    // The boxes.

    /// Each text that is in sight has a field, whose letters are as large as the rest.
    fn make_fields(&mut self, ids: &[Id], window: &mut Window, cx: &mut Context<Self>) {
        for id in ids {
            let Some(text) = self.board.graph.text(*id) else {
                continue;
            };
            if !self.fields.contains_key(id) {
                let hint = match self.board.graph.is_words(*id) {
                    true => "写提示词，接到一个或几个「生成」",
                    false => "想画什么；接了图就写要改什么",
                };
                let field = cx.new(|cx| {
                    let mut field = Field::new(hint, 13., Some(20.), cx);
                    field.set(text, cx);
                    field
                });
                let id = *id;
                cx.subscribe_in(&field, window, move |desk, _, said, window, cx| {
                    desk.typed(id, said, window, cx);
                })
                .detach();
                let focus = field.focus_handle(cx);
                cx.on_focus_out(&focus, window, |desk, _, _, cx| desk.end_typing(cx))
                    .detach();
                self.fields.insert(id, field);
            }
            let k = self.view.k;
            self.fields[id].update(cx, |f, _| f.scale(13. * k, 20. * k));
        }
        let graph = &self.board.graph;
        self.fields.retain(|id, _| graph.node(*id).is_some());
    }

    fn typed(&mut self, id: Id, said: &Said, window: &mut Window, cx: &mut Context<Self>) {
        match said {
            Said::Changed => {
                let Some(text) = self.fields.get(&id).map(|f| f.read(cx).text().to_string()) else {
                    return;
                };
                if self.typing != Some(id) {
                    self.keep(cx);
                    self.typing = Some(id);
                }
                if let Some(own) = self.board.graph.text_mut(id) {
                    *own = text;
                }
                self.changed(cx);
            }
            Said::Files(paths) => {
                let to = self.board.graph.draw(id).map(|_| id);
                self.add_files(paths.clone(), to, None, cx);
            }
            Said::Full => self.say("太长了，放不下", cx),
            Said::Enter => window.focus(&self.focus, cx),
        }
    }

    /// Whether what is typed goes into a text.
    fn writes(&self, window: &Window, cx: &gpui::App) -> bool {
        let mut fields = self.fields.values();
        fields.any(|f| f.focus_handle(cx).is_focused(window))
    }

    fn write_in(&mut self, id: Id, window: &mut Window, cx: &mut Context<Self>) {
        self.make_fields(&[id], window, cx);
        if let Some(field) = self.fields.get(&id) {
            window.focus(&field.focus_handle(cx), cx);
        }
    }

    fn pick(&mut self, id: Id) {
        self.picked = vec![id];
        self.link = None;
        self.board.graph.raise(id);
    }

    fn new_words() -> Kind {
        let (w, h) = WORDS;
        Kind::Words {
            text: String::new(),
            w,
            h,
        }
    }

    /// The size a box will have.
    fn size_of(kind: &Kind) -> (f32, f32) {
        let mut one = Board::new(Graph::default());
        let id = one.graph.add(0., 0., kind.clone());
        let node = one.graph.node(id);
        node.map_or(WORDS, |n| layout::size(&one, n))
    }

    /// A new box with its corner there, where it is the one that is picked. It is one step with the link `with` that.
    fn add(
        &mut self,
        kind: Kind,
        (x, y): (f32, f32),
        with: Option<(Id, Socket)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Id {
        self.keep(cx);
        let id = self.board.graph.add(x, y, kind);
        let linked = match with {
            Some((from, Socket::Out)) => self.board.graph.link(from, id),
            Some((to, _)) => self.board.graph.link(id, to),
            None => Ok(()),
        };
        self.pick(id);
        if self.board.graph.text(id).is_some() {
            self.write_in(id, window, cx);
        }
        self.changed(cx);
        if let Err(why) = linked {
            self.say(why, cx);
        }
        id
    }

    /// Into the middle of what is in sight, where there is room.
    fn add_here(&mut self, kind: Kind, window: &mut Window, cx: &mut Context<Self>) {
        let size = Self::size_of(&kind);
        let (x, y) = self.view.world((self.room.0 / 2., self.room.1 / 2.));
        let at = (x - size.0 / 2., y - size.1 / 2.);
        let at = layout::free(&self.board, at, size);
        let id = self.add(kind, at, None, window, cx);
        self.reveal(id);
    }

    /// A drawing beside a box, which goes on from it.
    fn go_on(&mut self, from: Id, window: &mut Window, cx: &mut Context<Self>) {
        let graph = &self.board.graph;
        let Some(node) = graph.node(from) else { return };
        let draw = match &node.kind {
            // As that one was made, but only one of it.
            Kind::Draw(draw) => Draw {
                text: String::new(),
                count: 1,
                ..draw.clone()
            },
            _ => self.usual(),
        };
        let (x, y) = (node.x + layout::size(&self.board, node).0 + BESIDE, node.y);
        let kind = Kind::Draw(draw);
        let at = layout::free(&self.board, (x, y), Self::size_of(&kind));
        self.large = None;
        let id = self.add(kind, at, Some((from, Socket::Out)), window, cx);
        self.reveal(id);
    }

    /// Moves the canvas until the box is in sight.
    fn reveal(&mut self, id: Id) {
        let Some(node) = self.board.graph.node(id) else {
            return;
        };
        let a = layout::area(&self.board, node);
        let (left, top) = self.view.screen((a.x, a.y));
        let (right, bottom) = self.view.screen((a.x + a.w, a.y + a.h));
        let by = |low: f32, high: f32, least: f32, most: f32| match () {
            () if low < least => low - least,
            () if high > most => (high - most).min(low - least),
            () => 0.,
        };
        let before = self.view;
        self.view.x += by(left, right, 24., self.room.0 - 24.) / self.view.k;
        self.view.y += by(top, bottom, 64., self.room.1 - 72.) / self.view.k;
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

    fn set(&mut self, id: Id, how: impl FnOnce(&mut Draw), cx: &mut Context<Self>) {
        self.card = None;
        self.keep(cx);
        if let Some(draw) = self.board.graph.draw_mut(id) {
            how(draw);
        }
        self.changed(cx);
    }

    /// Another one of the pictures of a drawing is the one that counts.
    fn turn(&mut self, id: Id, on: bool, cx: &mut Context<Self>) {
        if let Some(r) = self.board.results.get_mut(&id) {
            let last = r.all.len().saturating_sub(1);
            r.at = if on {
                (r.at + 1).min(last)
            } else {
                r.at.saturating_sub(1)
            };
            self.changed(cx);
        }
    }

    // Pictures from elsewhere.

    fn choose_files(&mut self, id: Id, cx: &mut Context<Self>) {
        self.card = None;
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |desk, cx| {
            if let Ok(Ok(Some(paths))) = paths.await {
                let _ = desk.update(cx, |d, cx| d.add_files(paths, Some(id), None, cx));
            }
        })
        .detach();
    }

    /// Pictures become boxes of their own, or the picture of the box `to`; those for a drawing are linked with it.
    fn add_files(
        &mut self,
        paths: Vec<PathBuf>,
        to: Option<Id>,
        at: Option<(f32, f32)>,
        cx: &mut Context<Self>,
    ) {
        let read = move || {
            let one = |path: PathBuf| {
                let name = path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into();
                let large = |m: std::fs::Metadata| m.len() > crate::MAX_REFERENCE_BYTES;
                if std::fs::metadata(&path).is_ok_and(large) {
                    return (name, Err(crate::TOO_LARGE.to_string()));
                }
                let bytes = std::fs::read(&path).map_err(|_| "读不了这个文件".to_string());
                (name, bytes)
            };
            paths.into_iter().map(one).collect()
        };
        self.add_pictures(read, to, at, cx);
    }

    fn add_pictures(
        &mut self,
        read: impl FnOnce() -> Vec<(String, Result<Vec<u8>, String>)> + Send + 'static,
        to: Option<Id>,
        at: Option<(f32, f32)>,
        cx: &mut Context<Self>,
    ) {
        let (book, path) = (self.book().clone(), self.path.clone());
        let work = cx.background_executor().spawn(async move {
            let keep = |(name, bytes): (String, Result<Vec<u8>, String>)| {
                let given = bytes.and_then(|bytes| {
                    let size = book::usable(&bytes)?;
                    let file = book.put(&bytes).map_err(|_| "图片存不下来")?;
                    let name = name.clone();
                    Ok(Given {
                        file: Some(file),
                        name,
                        size,
                    })
                });
                given.map_err(|why| format!("{name}：{why}"))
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
        all: Vec<Result<Given, String>>,
        to: Option<Id>,
        at: Option<(f32, f32)>,
        cx: &mut Context<Self>,
    ) {
        let (good, bad): (Vec<_>, Vec<_>) = all.into_iter().partition(Result::is_ok);
        let mut why = bad.into_iter().filter_map(Result::err).next();
        let mut good = good.into_iter().filter_map(Result::ok).peekable();
        if good.peek().is_some() {
            self.keep(cx);
            // The first one is for a box that has room for one.
            if let Some(Kind::Picture(own)) = to
                .and_then(|to| self.board.graph.node_mut(to))
                .map(|n| &mut n.kind)
            {
                *own = good.next().unwrap_or_default();
            }
            let draw = to.filter(|to| self.board.graph.draw(*to).is_some());
            let (mut x, mut y) = match (draw.and_then(|d| self.board.graph.node(d)), at) {
                (Some(node), _) => (node.x - BESIDE - layout::PICTURE, node.y),
                (_, Some(at)) => at,
                _ => {
                    let (x, y) = self.view.world((self.room.0 / 2., self.room.1 / 2.));
                    (x - layout::PICTURE / 2., y - 80.)
                }
            };
            self.picked = to.filter(|_| draw.is_none()).into_iter().collect();
            for given in good {
                let kind = Kind::Picture(given);
                (x, y) = layout::free(&self.board, (x, y), Self::size_of(&kind));
                let id = self.board.graph.add(x, y, kind);
                self.picked.push(id);
                if let Some(Err(said)) = draw.map(|draw| self.board.graph.link(id, draw)) {
                    why = why.or(Some(said.into()));
                }
            }
            self.changed(cx);
        }
        if let Some(why) = why {
            self.say(why, cx);
        }
    }

    /// What was copied elsewhere: pictures, or words.
    fn paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(held) = cx.read_from_clipboard() else {
            return;
        };
        let to = match self.picked[..] {
            [id] if !self.board.graph.is_words(id) => Some(id),
            _ => None,
        };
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
                        vec![(
                            "粘贴的图片".to_string(),
                            bytes.ok_or_else(|| "读不了".to_string()),
                        )]
                    };
                    return self.add_pictures(read, to, None, cx);
                }
                ClipboardEntry::String(_) => {}
            }
        }
        if let Some(text) = held.text().filter(|t| !t.trim().is_empty()) {
            let (w, h) = WORDS;
            self.add_here(Kind::Words { text, w, h }, window, cx);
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

    fn draw(&mut self, id: Id, window: &mut Window, cx: &mut Context<Self>) {
        let plan = self.plan(id);
        for id in &plan {
            if let Some(why) = self.board.graph.lacks(*id) {
                self.pick(*id);
                self.reveal(*id);
                self.write_in(*id, window, cx);
                return self.say(why, cx);
            }
        }
        self.start(&plan, cx);
    }

    fn draw_all(&mut self, cx: &mut Context<Self>) {
        let plan = self.plan_all();
        if plan.is_empty() {
            return self.say("没有要画的：都画好了，或还没写提示词", cx);
        }
        self.start(&plan, cx);
    }

    fn start(&mut self, plan: &[Id], cx: &mut Context<Self>) {
        self.end_typing(cx);
        // It may have changed since the last look.
        if let Some(handed) = self.ways.shared.load() {
            self.handed = handed;
        }
        for id in plan {
            let Some(draw) = self.board.graph.draw(*id) else {
                continue;
            };
            if let Err(why) = self.handed.auth(draw.lane) {
                return self.say(format!("{why}，先在 AI 生图面板里设置"), cx);
            }
        }
        for id in plan {
            self.failed.remove(&(self.path.clone(), *id));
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
            self.tick = Some(cx.spawn(async move |desk, cx| loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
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
        for id in self.board.results.keys().copied().chain(self.ids()) {
            let asked = |b: super::queue::Busy| b.asked > 0 || b.waits.is_some();
            if self.queue.busy(&self.path, id).is_some_and(asked) {
                let key = (self.path.clone(), id);
                self.since.entry(key).or_insert_with(Instant::now);
            }
        }
    }

    fn ids(&self) -> Vec<Id> {
        self.board.graph.nodes.iter().map(|n| n.id).collect()
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        let gone = self.queue.stop();
        self.mark_since();
        let rest = match self.queue.len() {
            0 => String::new(),
            n => format!("；{n} 张已经送出，画好仍会存下"),
        };
        self.say(format!("停了 {gone} 张{rest}"), cx);
        self.leave_if_done(cx);
    }

    fn hear(&mut self, news: News, cx: &mut Context<Self>) {
        match news {
            News::Waits(job, seconds) => self.queue.waits(job, Some(seconds)),
            News::Goes(job) => self.queue.waits(job, None),
            News::Done(job, done) => {
                let done = *done;
                let file = done.as_ref().ok().map(|d| d.0.file.clone());
                if let Some(over) = self.queue.over(job, file.as_deref()) {
                    let key = |id| (over.board.clone(), id);
                    for id in &over.lost {
                        let why = "前面的图没画成，这张没有画".to_string();
                        self.failed.insert(key(*id), why);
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
                        Err(why) if why == STOPPED => {}
                        Err(why) => {
                            self.failed.insert(key(over.node), why);
                        }
                    }
                }
                self.pump(cx);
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
                self.say("画布没存下来：看看磁盘是不是满了", cx);
            }
        }
    }

    // The pictures made.

    fn made(&self, id: Id) -> Option<&book::Made> {
        self.board.results.get(&id).and_then(Results::now)
    }

    fn show_file(&mut self, id: Id, cx: &mut Context<Self>) {
        self.card = None;
        let path = self.made(id).and_then(|m| m.path.clone());
        match path.filter(|p| p.is_file()) {
            Some(path) => cx.reveal_path(&path),
            None => self.say("文件已经不在那里了；右键「存到下载」可以再存一份", cx),
        }
        cx.notify();
    }

    fn save_again(&mut self, id: Id, cx: &mut Context<Self>) {
        self.card = None;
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
            return self.say("没存成：看看磁盘是不是满了", cx);
        };
        if let Some(r) = self.board.results.get_mut(&id) {
            if let Some(m) = r.all.iter_mut().find(|m| m.file == made.file) {
                m.path = Some(path);
            }
        }
        self.changed(cx);
        self.say("已存到「下载」", cx);
    }

    fn copy_picture(&mut self, id: Id, cx: &mut Context<Self>) {
        self.card = None;
        let name = self.board.picture(id).map(String::from);
        let bytes = name.and_then(|n| std::fs::read(self.book().picture(&n)).ok());
        let Some(bytes) = bytes else {
            return self.say("没复制成：图片读不了", cx);
        };
        let format = match crate::api::Format::of(&bytes) {
            Some(crate::api::Format::Jpeg) => gpui::ImageFormat::Jpeg,
            Some(crate::api::Format::Webp) => gpui::ImageFormat::Webp,
            _ => gpui::ImageFormat::Png,
        };
        let picture = gpui::Image::from_bytes(format, bytes);
        cx.write_to_clipboard(ClipboardItem::new_image(&picture));
        self.say("已复制图片", cx);
    }

    // Leaving.

    /// The panel is where one signs in.
    fn go_to_panel(&mut self, cx: &mut Context<Self>) {
        if beside::summon(&self.host, &self.place) {
            self.say("在 FinalTools 里打开「AI 生图」，在那里登录或填密钥", cx);
        } else {
            self.say("打开 FinalTools 的「AI 生图」，在那里登录或填密钥", cx);
        }
    }

    fn can_pay(&self, lane: Lane) -> bool {
        self.handed.auth(lane).is_ok()
    }

    /// Whether the window may go now. If pictures are on their way it asks.
    fn may_close(&mut self, cx: &mut Context<Self>) -> bool {
        self.end_typing(cx);
        if !self.queue.is_empty() && !self.asks {
            self.asks = true;
            self.card = None;
            cx.notify();
            return false;
        }
        // Once it was said that it cannot be saved, it may be closed all the same.
        let known = self.warned;
        self.save(cx) || known || !self.place.folder.is_dir()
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
            cx.quit();
        }
    }
}
