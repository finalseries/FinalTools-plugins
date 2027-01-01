//! The window: a picture, what is done to it, and where it goes.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use convert_core::{photo, Failed, Kind};
use gpui::prelude::*;
use gpui::{
    px, App, Bounds, ClipboardEntry, Context, Entity, ExternalPaths, FocusHandle, Focusable,
    KeyDownEvent, PathPromptOptions, Pixels, Point, SharedString, Subscription, Task, Window,
};
use lang::{tr, trf, Text};
use line_field::{Colors, Field, Said};

use crate::cut;
use crate::letters::Letters;
use crate::look::{Dot, Look, Mark, Rect, Shape, Steps};
use crate::paint::{self, Source};
use crate::{clip, theme};
use hands::Hold;
use stage::{Shown, View};

mod bars;
mod hands;
mod stage;
#[cfg(test)]
mod tests;

const FONT: &str = "Microsoft YaHei UI";
const COLORS: [[u8; 3]; 6] = [
    [0xe8, 0x36, 0x2d],
    [0xff, 0xc8, 0x00],
    [0x18, 0xa9, 0x57],
    [0x29, 0x79, 0xff],
    [0x11, 0x11, 0x11],
    [0xff, 0xff, 0xff],
];
/// What a new file's name has after the original's.
const EDITED: Text = Text::new("-编辑", "-edited");
const WIDTH: Text = Text::new("宽", "Width");
const WORDS: Text = Text::new("图片上的文字", "Text on the image");
const WIDTHS: (f32, f32) = (2., 20.);
const RATIOS: [(Text, Option<f32>); 4] = [
    (Text::new("自由", "Freeform"), None),
    (Text::same("1:1"), Some(1.)),
    (Text::same("4:3"), Some(4. / 3.)),
    (Text::same("16:9"), Some(16. / 9.)),
];
/// Other programs take a picture from the clipboard as a whole, and more of it than this is more than most can hold.
const MOST_COPIED: u64 = 100_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tool {
    Cut,
    Pen,
    Arrow,
    Frame,
    Words,
    Cover,
    Size,
}

/// What is to be opened.
#[derive(Clone)]
pub enum What {
    File(PathBuf),
    /// From the clipboard.
    Bytes(Vec<u8>),
}

/// What waits for an answer, as what was done would be lost.
#[derive(Clone)]
enum Next {
    Close,
    Open(What),
}

enum Card {
    Export,
    Lose(Next),
}

/// A picture that is worked on.
struct Work {
    source: Arc<Source>,
    steps: Steps,
    /// The file, or for what was pasted the folder it goes to.
    place: PathBuf,
    /// When it was pasted.
    pasted: Option<String>,
    /// As it is in a file.
    filed: Look,
    /// As it was when it was last copied, and the number the clipboard had then.
    copied: Option<(Look, u64)>,
    jpeg: bool,
}

impl Work {
    /// The file, or the one it would have been. What was pasted is called that in the language that is shown.
    fn path(&self) -> PathBuf {
        match &self.pasted {
            Some(when) => {
                let name = trf!("截图 {when}.png", "Screenshot {when}.png");
                self.place.join(name)
            }
            None => self.place.clone(),
        }
    }

    fn is_copied(&self) -> bool {
        self.copied.as_ref().is_some_and(|c| c.0 == self.steps.now)
    }

    fn is_filed(&self) -> bool {
        self.steps.now == self.filed
    }
}

/// Words that are being typed.
struct Typing {
    field: Entity<Field>,
    /// Without words as long as they are not there.
    mark: Mark,
    at: Dot,
    turns: u8,
    /// The mark they are of, if they were there before.
    index: Option<usize>,
    color: Rc<Cell<[u8; 3]>>,
    _said: Subscription,
}

/// Something said for a moment.
struct Note {
    /// Asked for each time it is drawn: the language may be another one by then.
    says: Box<dyn Fn() -> SharedString>,
    /// The file it is about.
    file: Option<PathBuf>,
    bad: bool,
    _gone: Task<()>,
}

pub struct Desk {
    focus: FocusHandle,
    /// Where a picture goes that has no file to lie beside.
    pictures: Option<PathBuf>,
    work: Option<Work>,
    /// The one before, if that was only copied. It can be had again until the next one is replaced.
    before: Option<Work>,
    /// The next one, once the one before is there again. Never are there both.
    after: Option<Work>,
    opening: Option<Task<()>>,
    saving: Option<Task<()>>,
    /// What is to be done once that is.
    next: Option<Next>,
    tool: Option<Tool>,
    color: usize,
    width: f32,
    mosaic: bool,
    ratio: usize,
    /// What is to be left of it, in dots of what comes of it. There while that is chosen.
    cut: Option<Rect>,
    picked: Option<usize>,
    hold: Option<Hold>,
    typing: Option<Typing>,
    wide: Entity<Field>,
    card: Option<Card>,
    note: Option<Note>,
    stage: Bounds<Pixels>,
    view: View,
    shown: Shown,
    /// Where the line is on which the width is chosen.
    rail: Rc<Cell<Bounds<Pixels>>>,
    /// The sides of the frame that a press would take.
    over: Option<cut::Sides>,
    _said: Subscription,
}

impl Desk {
    pub fn new(pictures: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Desk {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let me = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            me.update(cx, |d, cx| d.may_close(window, cx))
                .unwrap_or(true)
        });
        // The keys go to the picture again when what they were for is gone, such as words that were typed.
        cx.on_focus_lost(window, |desk, window, cx| window.focus(&desk.focus, cx))
            .detach();
        let colors = || Colors {
            text: theme::text(),
            hint: theme::pale(),
            selection: theme::selection(),
            caret: theme::accent(),
        };
        let wide = cx.new(|cx| Field::new("", WIDTH.s(), 13., colors, cx).named(WIDTH.s()));
        let said = cx.subscribe_in(&wide, window, |desk, _, said, window, cx| match said {
            Said::Enter => desk.widen(window, cx),
            Said::Escape => desk.pick(None, window, cx),
            _ => cx.notify(),
        });
        Desk {
            focus,
            pictures,
            work: None,
            before: None,
            after: None,
            opening: None,
            saving: None,
            next: None,
            tool: None,
            color: 0,
            width: 6.,
            mosaic: false,
            ratio: 0,
            cut: None,
            picked: None,
            hold: None,
            typing: None,
            wide,
            card: None,
            note: None,
            stage: Bounds::default(),
            view: View::default(),
            shown: Shown::default(),
            rail: Rc::default(),
            over: None,
            _said: said,
        }
    }

    /// The language is another one.
    pub fn language(&mut self, cx: &mut Context<Self>) {
        self.wide
            .update(cx, |f, cx| f.rename(WIDTH.s(), WIDTH.s(), cx));
        if let Some(typing) = &self.typing {
            typing.field.update(cx, |f, cx| f.rename("", WORDS.s(), cx));
        }
        cx.notify();
    }

    fn look(&self) -> Option<&Look> {
        self.work.as_ref().map(|w| &w.steps.now)
    }

    /// Something was done that is in no file and on no clipboard.
    fn is_new(&self) -> bool {
        let new = |w: &Work| !w.is_filed() && !w.is_copied();
        self.work.as_ref().is_some_and(new)
    }

    fn say<T: Into<SharedString>>(
        &mut self,
        says: impl Fn() -> T + 'static,
        cx: &mut Context<Self>,
    ) {
        self.tell(says, None, false, cx);
    }

    fn warn<T: Into<SharedString>>(
        &mut self,
        says: impl Fn() -> T + 'static,
        cx: &mut Context<Self>,
    ) {
        self.tell(says, None, true, cx);
    }

    fn tell<T: Into<SharedString>>(
        &mut self,
        says: impl Fn() -> T + 'static,
        file: Option<PathBuf>,
        bad: bool,
        cx: &mut Context<Self>,
    ) {
        let long = Duration::from_millis(if bad || file.is_some() { 6000 } else { 2200 });
        let gone = cx.spawn(async move |desk, cx| {
            cx.background_executor().timer(long).await;
            let _ = desk.update(cx, |desk, cx| {
                desk.note = None;
                cx.notify();
            });
        });
        self.note = Some(Note {
            says: Box::new(move || says().into()),
            file,
            bad,
            _gone: gone,
        });
        cx.notify();
    }

    /// Opens something in place of what is there, once nothing is lost by it.
    pub fn open(&mut self, what: What, window: &mut Window, cx: &mut Context<Self>) {
        if let What::File(path) = &what {
            if convert_core::kind(path) == Some(Kind::Video) {
                return self.warn(
                    || {
                        tr!(
                            "现在还只能改图片，剪视频随后加上",
                            "Only images can be edited for now. Video editing is coming later"
                        )
                    },
                    cx,
                );
            }
        }
        self.hold = None;
        // The last one that was asked for is the one that comes, and none while a question is open about this one.
        self.opening = None;
        self.settle(cx);
        if self.is_new() {
            self.card = Some(Card::Lose(Next::Open(what)));
            return cx.notify();
        }
        self.begin(what, window, cx);
    }

    fn begin(&mut self, what: What, window: &mut Window, cx: &mut Context<Self>) {
        self.card = None;
        let (pasted, place) = match &what {
            What::File(path) => (None, path.clone()),
            What::Bytes(_) => {
                let folder = self.pictures.clone().unwrap_or_default();
                (Some(clip::now()), folder)
            }
        };
        // What was pasted is a picture, whatever the folder is called.
        let name = match pasted {
            Some(_) => place.join("pasted.png"),
            None => place.clone(),
        };
        let read = cx.background_executor().spawn(async move {
            let photo = match what {
                What::File(path) => photo::read(&path),
                What::Bytes(bytes) => photo::of_bytes(bytes),
            }?;
            let size = (photo.width, photo.height);
            let jpeg = photo.lossy && !photo.clear;
            let source = Source::new(size, photo.rgba, photo.clear);
            Ok((Arc::new(source), jpeg, photo.count))
        });
        self.opening = Some(cx.spawn_in(window, async move |desk, cx| {
            let read: Result<_, Failed> = read.await;
            let _ = desk.update_in(cx, |desk, window, cx| {
                desk.opening = None;
                match read {
                    Ok((source, jpeg, count)) => {
                        let look = Look::new(source.size);
                        let was = desk.work.replace(Work {
                            source,
                            steps: Steps::new(look.clone()),
                            place,
                            pasted,
                            filed: look,
                            copied: None,
                            jpeg,
                        });
                        desk.view = View::default();
                        desk.typing = None;
                        desk.pick(None, window, cx);
                        if count > 1 {
                            desk.say(move || trf!(
                                "这个文件里有 {count} 张图，打开的是第一张",
                                "This file has {count} images. The first one is open"
                            ), cx);
                        }
                        desk.after = None;
                        // Something else may be on the clipboard by now, such as this picture.
                        if let Some(was) = was.filter(|w| w.is_copied() && !w.is_filed()) {
                            desk.before = Some(was);
                            desk.say(|| tr!(
                                "上一张只复制过，没有导出。按 Ctrl+Z 可以回去",
                                "The last image was copied but not exported. Press Ctrl+Z to go back to it"
                            ), cx);
                        }
                    }
                    Err(why) => desk.warn(move || cannot_open(&why, &name), cx),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn choose(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(tr!("选择图片", "Choose Image").into()),
        });
        cx.spawn_in(window, async move |desk, cx| {
            if let Ok(Ok(Some(paths))) = paths.await {
                let _ = desk.update_in(cx, |desk, window, cx| desk.dropped(&paths, window, cx));
            }
        })
        .detach();
    }

    fn dropped(&mut self, paths: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        if let Some(path) = paths.first() {
            self.open(What::File(path.clone()), window, cx);
        }
    }

    fn paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let entries = cx.read_from_clipboard().map(|c| c.into_entries());
        let entries: Vec<_> = entries.into_iter().flatten().collect();
        let file = entries.iter().find_map(|e| match e {
            ClipboardEntry::ExternalPaths(all) => all.paths().first().cloned(),
            _ => None,
        });
        let bytes = entries.into_iter().find_map(|e| match e {
            ClipboardEntry::Image(image) => Some(image.bytes().to_vec()),
            _ => None,
        });
        match (file, bytes) {
            (Some(file), _) => self.open(What::File(file), window, cx),
            (_, Some(bytes)) => self.open(What::Bytes(bytes), window, cx),
            _ => self.say(
                || tr!("剪贴板里没有图片", "There’s no image on the clipboard"),
                cx,
            ),
        }
    }

    fn may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.saving.is_some() {
            // The program ends with its window, and would leave half a file.
            self.next = Some(Next::Close);
            return false;
        }
        // Nobody waits for another picture any more, and it is not to come while there is a question about one.
        self.opening = None;
        self.settle(cx);
        // What was copied is nowhere once something else is on the clipboard.
        let number = number(cx);
        let gone = |w: &Option<Work>| {
            w.as_ref().is_some_and(|w| {
                let there = w.copied.as_ref().is_some_and(|c| c.1 == number);
                !w.is_filed() && !(w.is_copied() && there)
            })
        };
        if !gone(&self.work) {
            let on = gone(&self.after);
            if !on && !gone(&self.before) {
                return true;
            }
            // Whoever is asked about it is to see it.
            self.go(on, window, cx);
        }
        self.card = Some(Card::Lose(Next::Close));
        cx.notify();
        false
    }

    /// What was done is not wanted.
    fn lose(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Card::Lose(next)) = self.card.take() else {
            return;
        };
        match next {
            Next::Close => {
                self.work = None;
                if self.may_close(window, cx) {
                    window.remove_window();
                }
            }
            Next::Open(what) => {
                self.typing = None;
                self.begin(what, window, cx);
            }
        }
    }

    /// It is wanted after all, as a file, and then it goes on.
    fn export_first(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Card::Lose(next)) = self.card.take() else {
            return;
        };
        self.save(window, cx);
        self.next = self.saving.is_some().then_some(next);
    }

    /// To the picture before, or to the next one again.
    fn go(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (next, last) = match on {
            true => (self.after.take(), &mut self.before),
            false => (self.before.take(), &mut self.after),
        };
        *last = std::mem::replace(&mut self.work, next);
        self.view = View::default();
        self.note = None;
        self.pick(None, window, cx);
    }

    fn pick(&mut self, tool: Option<Tool>, window: &mut Window, cx: &mut Context<Self>) {
        self.settle(cx);
        window.focus(&self.focus, cx);
        self.tool = tool.filter(|_| self.work.is_some());
        (self.picked, self.hold, self.over) = (None, None, None);
        self.renew(window, cx);
        cx.notify();
    }

    /// What a tool shows of the size of the picture is of how large that is now.
    fn renew(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let size = self.look().map(Look::size);
        self.cut = match (self.tool, size) {
            (Some(Tool::Cut), Some(size)) => {
                let all = cut::largest(size, RATIOS[self.ratio].1);
                self.look().map(|l| l.snapped(all))
            }
            _ => None,
        };
        if let (Some(Tool::Size), Some(size)) = (self.tool, size) {
            self.wide.update(cx, |f, cx| f.set(&size.0.to_string(), cx));
            window.focus(&self.wide.focus_handle(cx), cx);
        }
    }

    /// Nothing is left to be done again to this one, and then comes the next. Not if this one would be lost by it.
    fn can_go_on(&self) -> bool {
        let done = |w: &Work| !w.steps.can().1;
        self.after.is_some() && !self.is_new() && self.work.as_ref().is_some_and(done)
    }

    /// The frame is around all of it.
    fn cuts_nothing(&self) -> bool {
        let both = self.cut.zip(self.look());
        both.is_some_and(|(cut, look)| look.is_all(cut))
    }

    /// The one that is there is not about to go: what is done to it then would be lost.
    fn stays(&mut self) -> Option<&mut Work> {
        self.work.as_mut().filter(|_| self.opening.is_none())
    }

    /// Does something to the picture, which can be undone.
    fn step(&mut self, with: impl FnOnce(&mut Look)) {
        if let Some(work) = self.stays() {
            work.steps.step(with);
        }
    }

    /// Nothing is left that was done to this one, and the one before can be had again.
    fn can_go_back(&self) -> bool {
        let new = |w: &Work| !w.steps.can().0;
        self.before.is_some() && self.work.as_ref().is_some_and(new)
    }

    fn back_or_on(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        if on {
            self.settle(cx);
        } else if self.typing.take().is_some() {
            // The words that are typed are the last thing that was done.
            window.focus(&self.focus, cx);
            return cx.notify();
        }
        let goes = if on {
            self.can_go_on()
        } else {
            self.can_go_back()
        };
        if goes && self.opening.is_none() {
            return self.go(on, window, cx);
        }
        if let Some(work) = self.stays() {
            let done = if on {
                work.steps.redo()
            } else {
                work.steps.undo()
            };
            if done {
                (self.picked, self.hold) = (None, None);
                self.renew(window, cx);
            }
        }
        cx.notify();
    }

    fn finish_cut(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(to) = self.cut.take() {
            self.step(|look| look.cut(to));
            self.view.fits = true;
        }
        self.pick(None, window, cx);
    }

    fn turn(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.step(Look::turn);
        self.view.fits = true;
        self.renew(window, cx);
        cx.notify();
    }

    /// How wide and high it would be as it is typed.
    fn typed_size(&self, cx: &App) -> Option<(u32, u32)> {
        let typed = self.wide.read(cx).text().trim().parse().ok()?;
        let mut look = self.look()?.clone();
        look.widen(typed);
        (typed > 0).then(|| look.size())
    }

    fn widen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.typed_size(cx) {
            Some((to, _)) => self.widen_to(to, window, cx),
            None => self.warn(
                || {
                    tr!(
                        "宽要写成数字，比如 1280",
                        "Enter the width as a number, such as 1280"
                    )
                },
                cx,
            ),
        }
    }

    fn widen_to(&mut self, to: u32, window: &mut Window, cx: &mut Context<Self>) {
        if self.stays().is_none() {
            return;
        }
        self.step(|look| look.widen(to));
        if let Some((w, h)) = self.look().map(Look::size) {
            self.say(
                move || trf!("现在是 {w} × {h}", "The image is now {w} × {h}"),
                cx,
            );
        }
        self.view.fits = true;
        self.renew(window, cx);
    }

    /// Words that are typed become a mark.
    fn settle(&mut self, cx: &mut Context<Self>) {
        let Some(typing) = self.typing.take() else {
            return;
        };
        let text = typing.field.read(cx).text().trim_end().to_string();
        let mark = (!text.trim().is_empty()).then(|| {
            let letters = Arc::new(Letters::of(&text));
            Arc::new(Mark {
                shape: Shape::Words {
                    at: typing.at,
                    text,
                    letters,
                    turns: typing.turns,
                },
                ..typing.mark
            })
        });
        self.step(|look| match (typing.index, mark) {
            (Some(n), Some(mark)) => look.marks[n] = mark,
            (Some(n), None) => drop(look.marks.remove(n)),
            (None, Some(mark)) => look.marks.push(mark),
            (None, None) => {}
        });
        cx.notify();
    }

    /// Begins to type at a place of the picture, or goes on with words that are there.
    fn type_at(
        &mut self,
        at: Dot,
        index: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(look) = self.look() else {
            return;
        };
        let has = index.and_then(|n| match &look.marks[n].shape {
            Shape::Words {
                at, text, turns, ..
            } => Some((*at, text.clone(), *turns, Mark::clone(&look.marks[n]))),
            _ => None,
        });
        let (at, text, turns, mark) = has.unwrap_or_else(|| {
            let mark = Mark {
                shape: Shape::Pen(Vec::new()),
                color: COLORS[self.color],
                width: self.width,
                unit: look.unit(),
            };
            (at, String::new(), (4 - look.turns) % 4, mark)
        });
        let color = Rc::new(Cell::new(mark.color));
        let shown = color.clone();
        let colors = move || {
            let [r, g, b] = shown.get();
            let of = |c: u8| f32::from(c) / 255.;
            let text = gpui::Rgba {
                r: of(r),
                g: of(g),
                b: of(b),
                a: 1.,
            };
            Colors {
                text: text.into(),
                hint: theme::pale(),
                selection: theme::selection(),
                caret: theme::accent(),
            }
        };
        let field = cx.new(|cx| Field::new(&text, "", 20., colors, cx).named(WORDS.s()));
        field.update(cx, |f, cx| f.go_on(cx));
        window.focus(&field.focus_handle(cx), cx);
        let said = cx.subscribe_in(&field, window, |desk, _, said, window, cx| match said {
            Said::Enter => {
                desk.settle(cx);
                window.focus(&desk.focus, cx);
            }
            Said::Escape => {
                desk.typing = None;
                window.focus(&desk.focus, cx);
                cx.notify();
            }
            _ => cx.notify(),
        });
        self.typing = Some(Typing {
            field,
            mark,
            at,
            turns,
            index,
            color,
            _said: said,
        });
        cx.notify();
    }

    /// The mark whose colour and width are chosen below, if it is not the next one.
    fn chosen(&self) -> Option<&Mark> {
        if let Some(typing) = &self.typing {
            return Some(&typing.mark);
        }
        let mark = self.look()?.marks.get(self.picked?)?;
        mark.has_color().then_some(&**mark)
    }

    /// Changes the chosen mark. `again` is for what goes on with the last change.
    fn change(&mut self, again: bool, with: impl FnOnce(&mut Mark)) {
        if let Some(typing) = &mut self.typing {
            with(&mut typing.mark);
            typing.color.set(typing.mark.color);
        } else if let (Some(n), Some(work)) = (self.picked, self.stays()) {
            let change = |look: &mut Look| {
                if let Some(mark) = look.marks.get_mut(n) {
                    with(Arc::make_mut(mark));
                }
            };
            match again {
                true => work.steps.amend(change),
                false => work.steps.step(change),
            }
        }
    }

    fn remove(&mut self, cx: &mut Context<Self>) {
        if let Some(n) = self.picked.take() {
            self.step(|look| drop(look.marks.remove(n)));
            cx.notify();
        }
    }

    /// Everything is as it is to be kept.
    fn ready(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<(Arc<Source>, Look)> {
        self.settle(cx);
        window.focus(&self.focus, cx);
        if self.saving.is_some() || self.opening.is_some() {
            return None;
        }
        // The size that is said above is that of the frame, and nobody wants what is beside it in the file.
        if self.cut.is_some() && !self.cuts_nothing() {
            self.finish_cut(window, cx);
        }
        let work = self.work.as_ref()?;
        Some((work.source.clone(), work.steps.now.clone()))
    }

    /// Writes it beside the original.
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.card = None;
        let (Some((source, look)), Some(work)) = (self.ready(window, cx), &self.work) else {
            return cx.notify();
        };
        if work.pasted.is_some() && self.pictures.is_none() {
            return self.warn(|| tr!("找不到「图片」文件夹，没有存。可以先复制", "Not saved, because the Pictures folder couldn’t be found. Copy the image instead"), cx);
        }
        let (path, jpeg) = (work.path(), work.jpeg);
        let more = if work.pasted.is_some() {
            ""
        } else {
            EDITED.s()
        };
        let (of, kept) = (source.clone(), look.clone());
        let made = cx.background_executor().spawn(async move {
            let dots = paint::whole_picture(&source, &look);
            let file = photo::coded(&dots, look.size(), source.clear, jpeg)?;
            drop(dots);
            photo::beside(&path, more, &file, jpeg)
        });
        self.saving = Some(cx.spawn_in(window, async move |desk, cx| {
            let made: Result<PathBuf, Failed> = made.await;
            let _ = desk.update_in(cx, |desk, window, cx| {
                desk.saving = None;
                match made {
                    Ok(file) => {
                        if let Some(work) = desk.of(&of) {
                            work.filed = kept;
                        }
                        let name = file.file_name().unwrap_or_default();
                        let name = name.to_string_lossy().into_owned();
                        let says = move || trf!("已存成「{name}」", "Saved as “{name}”");
                        desk.tell(says, Some(file), false, cx);
                    }
                    Err(why) => desk.warn(move || cannot_save(&why), cx),
                }
                desk.go_on(window, cx);
            });
        }));
        cx.notify();
    }

    /// Goes on with what waited for a file, if there is one now.
    fn go_on(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let failed = self.note.as_ref().is_some_and(|n| n.bad);
        match self.next.take().filter(|_| !failed) {
            Some(Next::Close) if self.may_close(window, cx) => window.remove_window(),
            Some(Next::Open(what)) => self.open(what, window, cx),
            _ => {}
        }
    }

    /// What is done to this picture: another one may be there meanwhile.
    fn of(&mut self, source: &Arc<Source>) -> Option<&mut Work> {
        let all = [&mut self.work, &mut self.before, &mut self.after];
        let mut all = all.into_iter().flatten();
        all.find(|w| Arc::ptr_eq(&w.source, source))
    }

    fn copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((source, look)) = self.ready(window, cx) else {
            return cx.notify();
        };
        let (w, h) = look.size();
        if u64::from(w) * u64::from(h) > MOST_COPIED {
            return self.warn(
                || {
                    tr!(
                        "这张图太大，别的程序贴不进去，请用导出",
                        "This image is too large to paste into other apps. Export it instead"
                    )
                },
                cx,
            );
        }
        let (of, kept) = (source.clone(), look.clone());
        let made = cx.background_executor().spawn(async move {
            let dots = paint::whole_picture(&source, &look);
            let png = photo::coded(&dots, look.size(), source.clear, false)?;
            Ok((png, clip::dib(&dots, look.size())))
        });
        self.saving = Some(cx.spawn_in(window, async move |desk, cx| {
            let made: Result<_, Failed> = made.await;
            let _ = desk.update_in(cx, |desk, window, cx| {
                desk.saving = None;
                match made.map(|(png, dib)| put(&png, &dib, window, cx)) {
                    Ok(Ok(())) => {
                        let number = number(cx);
                        if let Some(work) = desk.of(&of) {
                            work.copied = Some((kept, number));
                        }
                        desk.say(
                            || {
                                tr!(
                                    "已复制，可以直接贴到聊天里",
                                    "Copied. You can paste it into a chat"
                                )
                            },
                            cx,
                        );
                    }
                    Ok(Err(why)) => desk.warn(move || cannot_copy(why), cx),
                    Err(why) => desk.warn(move || cannot_save(&why), cx),
                }
                desk.go_on(window, cx);
            });
        }));
        cx.notify();
    }

    fn show_export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.work.is_none() {
            return;
        }
        self.settle(cx);
        window.focus(&self.focus, cx);
        self.card = match self.card {
            Some(Card::Export) => None,
            _ => Some(Card::Export),
        };
        cx.notify();
    }

    fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        let (ctrl, shift) = (k.modifiers.control, k.modifiers.shift);
        if k.modifiers.alt || k.modifiers.platform {
            return;
        }
        if let Some(Card::Lose(_)) = self.card {
            match k.key.as_str() {
                "escape" => self.card = None,
                "enter" => self.export_first(window, cx),
                _ => return,
            }
            cx.stop_propagation();
            return cx.notify();
        }
        // While the hand does something, only it does.
        if self.hold.is_some() && k.key != "escape" {
            return;
        }
        match (ctrl, k.key.as_str()) {
            (true, "z") if shift => self.back_or_on(true, window, cx),
            (true, "z") => self.back_or_on(false, window, cx),
            (true, "y") => self.back_or_on(true, window, cx),
            (true, "c") => self.copy(window, cx),
            (true, "v") => self.paste(window, cx),
            (true, "s") => self.show_export(window, cx),
            (true, "o") => self.choose(window, cx),
            (true, "0") => {
                self.view.fits = true;
                cx.notify();
            }
            (false, "enter") if matches!(self.card, Some(Card::Export)) => self.save(window, cx),
            (false, "enter") if self.cut.is_some() => self.finish_cut(window, cx),
            (false, "delete" | "backspace") => self.remove(cx),
            (false, "escape") => {
                if self.card.take().is_none() {
                    match self.hold.take() {
                        Some(hold) => self.let_go(hold),
                        None => self.pick(None, window, cx),
                    }
                }
                cx.notify();
            }
            _ => return,
        }
        cx.stop_propagation();
    }
}

impl Focusable for Desk {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// An error has the number Windows gave it, if it gave one.
fn put(png: &[u8], dib: &[u8], window: &Window, cx: &mut App) -> Result<(), Option<u32>> {
    // Tests have a clipboard of their own.
    if cfg!(test) {
        let image = gpui::Image::from_bytes(gpui::ImageFormat::Png, png.to_vec());
        cx.write_to_clipboard(gpui::ClipboardItem::new_image(&image));
        return Ok(());
    }
    let window = clip::window(window).ok_or(None)?;
    clip::put(window, png, dib).map_err(|why| Some(why.code().0 as u32))
}

/// Another one each time something else is on the clipboard.
fn number(cx: &App) -> u64 {
    if !cfg!(test) {
        return clip::number().into();
    }
    let first = cx
        .read_from_clipboard()
        .and_then(|c| c.into_entries().next());
    match first {
        Some(ClipboardEntry::Image(image)) => image.id(),
        _ => 0,
    }
}

/// Why a file cannot be used. What Windows says of it is in Windows' language, so only its number is shown.
fn reason(why: &std::io::Error) -> String {
    use std::io::ErrorKind;
    /// Another program has it open: `ERROR_SHARING_VIOLATION`.
    const IN_USE: i32 = 32;
    match (why.kind(), why.raw_os_error()) {
        (_, Some(IN_USE)) => tr!("文件正被别的程序占用", "another app is using it").into(),
        (ErrorKind::PermissionDenied, _) => tr!("没有权限", "you don’t have permission").into(),
        (ErrorKind::NotFound, _) => tr!("找不到它", "it can’t be found").into(),
        (ErrorKind::StorageFull, _) => tr!("磁盘满了", "the disk is full").into(),
        (_, Some(number)) => trf!("Windows 错误 {number}", "Windows error {number}"),
        _ => tr!("出了意外的错误", "something unexpected went wrong").into(),
    }
}

fn cannot_open(why: &Failed, path: &Path) -> String {
    match why {
        Failed::Moves => tr!("会动的图片还不能在这里改", "Animated images can’t be edited here yet").into(),
        Failed::TooLarge => tr!("这张图太大，打不开", "This image is too large to open").into(),
        Failed::Damaged => tr!("这张图坏了，打不开", "This image is damaged and can’t be opened").into(),
        Failed::File(why) => trf!("读不了这个文件：{}", "Couldn’t read this file: {}", reason(why)),
        _ if convert_core::kind(path) == Some(Kind::Picture) => {
            tr!("Windows 打不开这种图片，可能要先在微软商店安装对应的扩展", "Windows can’t open this kind of image. You might need an extension from Microsoft Store").into()
        }
        _ => tr!("这不是图片，打不开", "This isn’t an image, so it can’t be opened").into(),
    }
}

/// What Windows says of it is in Windows' language too.
fn cannot_copy(why: Option<u32>) -> String {
    /// Another program has it: `ERROR_ACCESS_DENIED`.
    const TAKEN: u32 = 0x8007_0005;
    match why {
        Some(TAKEN) => tr!(
            "剪贴板用不了：正被别的程序占用",
            "The clipboard isn’t available: another app is using it"
        )
        .into(),
        Some(number) => trf!(
            "剪贴板用不了：Windows 错误 0x{number:08X}",
            "The clipboard isn’t available: Windows error 0x{number:08X}"
        ),
        None => tr!("剪贴板用不了", "The clipboard isn’t available").into(),
    }
}

fn cannot_save(why: &Failed) -> String {
    match why {
        Failed::TooLarge => tr!(
            "图片太大，存不成这种格式",
            "This image is too large for this format"
        )
        .into(),
        Failed::File(why) => trf!("没有存成：{}", "Couldn’t save the image: {}", reason(why)),
        why => trf!("没有存成：{why}", "Couldn’t save the image: {why}"),
    }
}

/// Where in the window something is that is said in pixels.
fn pair(at: Point<Pixels>) -> (f32, f32) {
    (f32::from(at.x), f32::from(at.y))
}

fn place(at: Rect) -> Bounds<Pixels> {
    Bounds::from_corners(
        gpui::point(px(at.left), px(at.top)),
        gpui::point(px(at.right), px(at.bottom)),
    )
}
