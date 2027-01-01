//! One window: the bars, the document in the middle, and what happens to its file.

mod bars;
mod export;
mod menus;
mod signing;
#[cfg(test)]
mod tests;
pub(crate) mod tools;

use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use gpdoc::{DocumentSource, EditorSurface, EditorView};
use gpdoc_plugin::prelude::*;
use gpui::prelude::*;
use gpui::{
    canvas, div, px, rems, App, DispatchPhase, Entity, ExternalPaths, FocusHandle, Focusable, Hsla,
    KeyDownEvent, PathPromptOptions, ScrollDelta, ScrollEvent, SharedString, Subscription, Task,
    Window,
};
use lang::{tr, trf, Spoken, Text};

use crate::app::{self, Shared};
use crate::file::{self, hash, File, Kind, SaveError, Whole};
use crate::md::{self, Source};
use crate::pdf::{Found, Insert, Paper, PdfView, Refused, Told, Typed};
use crate::plain::{Changed, Place, PlainView};
use crate::store::{Body, Draft, Store};
use crate::text::Code;
use crate::word::{self, Editor, Moved, WordView};
use crate::{nodes, rich, theme};

/// Longer Markdown files open as source, which is as quick for any length.
const LONG: usize = 512 << 10;
/// How long after a change it is kept as a draft.
const DRAFT: Duration = Duration::from_secs(5);

/// What a window begins with.
pub enum Begin {
    Start,
    File(PathBuf),
    New(Kind),
    /// A draft and where it is kept.
    Draft(PathBuf, Draft),
}

enum Page {
    Start,
    Rich {
        view: Entity<EditorView>,
        /// The file as it was read: what is not changed is written as it was there.
        source: Box<Source>,
    },
    Plain(Entity<PlainView>),
    Word(Entity<WordView>),
    Pdf(Entity<PdfView>),
}

const OTHER: Text = Text::new(
    "文件已经重新打开过，没有放进去，请再选一次",
    "The file was opened again in the meantime, so nothing was added. Choose it again",
);
const NO_PICTURE: Text = Text::new(
    "这不是能放进来的图片",
    "This isn’t an image that can be added",
);

const CANCEL: Text = Text::new("取消", "Cancel");

/// Where a file that is nowhere yet is offered a place.
fn documents() -> PathBuf {
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from);
    home.unwrap_or_default().join("Documents")
}

/// What a box below the buttons is for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum For {
    Find,
    Link,
    Language,
}

/// The row below the buttons, with a box to type in.
struct Entry {
    what: For,
    field: Entity<PlainView>,
    /// What is put in the place of what is found.
    with: Option<Entity<PlainView>>,
    /// Which of all that were found this is.
    nth: Option<(usize, usize)>,
    matches: Option<rich::Matches>,
}

/// What an answer to a question does.
#[derive(Clone, Copy, PartialEq)]
enum Then {
    Nothing,
    Save,
    SaveAs,
    /// Writes over what another program wrote.
    Over,
    /// Writes over a file that is in the chosen place.
    Replace,
    Utf8,
    Discard,
    /// Puts words over the ones of a PDF that could not be changed.
    Cover,
    /// Throws this one of the drafts away.
    Drop(usize),
}

/// A place to save to, and what was there when it was chosen ([`file::seen`]).
type Target = (PathBuf, Option<u64>);

enum Settlement {
    Idle,
    Finished,
    Blocked,
}

/// How to save, with what the person has agreed to so far.
#[derive(Default)]
struct Order {
    /// Another place than the file's own.
    to: Option<Target>,
    /// Over what another program wrote.
    over: bool,
    utf8: bool,
}

struct Question {
    text: Spoken,
    detail: Option<Text>,
    /// The first is for Enter, the last for Escape.
    answers: Vec<(Text, Then)>,
}

pub struct Desk {
    focus: FocusHandle,
    page: Page,
    file: File,
    kind: Kind,
    /// The revision that is in the file, and the text of it.
    clean: Option<u64>,
    saved: u64,
    status: Spoken,
    /// It is something that went wrong.
    alarm: bool,
    /// It is about the change that is told of next, which does not take it away.
    told: bool,
    question: Option<Question>,
    /// The save the question is about.
    asked: Order,
    /// Closes once it is saved.
    closing: bool,
    entry: Option<Entry>,
    /// What is open below a button, and where.
    menu: Option<(menus::Menu, f32)>,
    /// The rows and columns of a new table under the mouse.
    pick: (usize, usize),
    /// What is drawn on the pad for signatures.
    ink: signing::Ink,
    zoom: f32,
    /// Where the draft is kept, and whether one is.
    place: PathBuf,
    kept: bool,
    keeping: Option<Task<()>>,
    seen: u64,
    /// What listens to the box that is typed in.
    typed: Option<Subscription>,
    watch: Vec<Subscription>,
    /// How many words the document of this revision has.
    count: std::cell::Cell<(u64, usize)>,
    /// For the page a window begins with.
    recent: Vec<PathBuf>,
    drafts: Vec<(PathBuf, Rc<Draft>)>,
}

impl Desk {
    pub fn new(begin: Begin, window: &mut Window, cx: &mut Context<Self>) -> Desk {
        let focus = cx.focus_handle();
        let me = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            let may = me.update(cx, |desk, cx| desk.may_close(window, cx));
            may.unwrap_or(true)
        });
        let active = cx.observe_window_activation(window, |desk, window, cx| {
            if window.is_window_active() {
                desk.look(window, cx);
            }
        });
        let store = &cx.global::<Shared>().store;
        let mut desk = Desk {
            focus,
            page: Page::Start,
            file: File::new(Kind::Markdown),
            kind: Kind::Markdown,
            clean: None,
            saved: hash(b""),
            status: Spoken::default(),
            alarm: false,
            told: false,
            question: None,
            asked: Order::default(),
            closing: false,
            entry: None,
            menu: None,
            pick: (0, 0),
            ink: signing::Ink::default(),
            zoom: store.zoom(),
            place: store.place(),
            kept: false,
            keeping: None,
            seen: 0,
            typed: None,
            watch: vec![active],
            count: Default::default(),
            recent: Vec::new(),
            drafts: Vec::new(),
        };
        desk.begin(begin, window, cx);
        desk
    }

    fn begin(&mut self, begin: Begin, window: &mut Window, cx: &mut Context<Self>) {
        match begin {
            Begin::Start => self.home(cx),
            Begin::File(path) => {
                if !self.load(&path, window, cx) {
                    self.home(cx);
                }
            }
            Begin::New(kind) => {
                self.file = File::new(kind);
                self.kind = kind;
                match kind {
                    Kind::Word => {
                        let editor = Editor::open(word::pack::new().into());
                        if let Ok(editor) = editor {
                            self.show_word(editor, true, window, cx);
                        }
                    }
                    _ => self.show("", kind == Kind::Markdown, true, window, cx),
                }
            }
            Begin::Draft(place, draft) => self.resume(&place, draft, window, cx),
        }
        self.focus_page(window, cx);
    }

    fn home(&mut self, cx: &mut Context<Self>) {
        let store = &cx.global::<Shared>().store;
        self.recent = store.recent();
        self.drafts = store
            .left()
            .into_iter()
            .map(|(place, draft)| (place, Rc::new(draft)))
            .collect();
        cx.notify();
    }

    pub fn path(&self) -> Option<&Path> {
        self.file.path.as_deref()
    }

    fn say(&mut self, what: impl Into<Spoken>) {
        self.status = what.into();
        self.alarm = false;
    }

    fn warn(&mut self, what: impl Into<Spoken>) {
        self.status = what.into();
        self.alarm = true;
    }

    fn focus_page(&self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.page {
            Page::Start => window.focus(&self.focus, cx),
            Page::Rich { view, .. } => view.update(cx, |v, cx| v.focus_in(window, cx)),
            Page::Plain(view) => {
                let focus = view.focus_handle(cx);
                window.focus(&focus, cx);
            }
            Page::Word(view) => {
                let focus = view.focus_handle(cx);
                window.focus(&focus, cx);
            }
            // The keys stay with what is typed on a page.
            Page::Pdf(view) if view.read(cx).typing() => {}
            Page::Pdf(view) => {
                let focus = view.focus_handle(cx);
                window.focus(&focus, cx);
            }
        }
    }

    fn revision(&self, cx: &App) -> u64 {
        match &self.page {
            Page::Start => 0,
            Page::Rich { view, .. } => view.read(cx).editor().revision(),
            Page::Plain(view) => view.read(cx).buffer.revision(),
            Page::Word(view) => view.read(cx).editor.revision(),
            Page::Pdf(view) => view.read(cx).paper.revision(),
        }
    }

    fn dirty(&self, cx: &App) -> bool {
        let typing = matches!(&self.page, Page::Pdf(view) if view.read(cx).unsettled(cx));
        !matches!(self.page, Page::Start) && self.clean != Some(self.revision(cx)) || typing
    }

    /// As [`Desk::dirty`], but typed and taken back it is no change.
    fn differs(&self, cx: &App) -> bool {
        let same = |text: &str| hash(text.as_bytes()) == self.saved;
        self.dirty(cx) && !(self.kind.text() && self.text(cx).is_ok_and(|(text, _)| same(&text)))
    }

    /// The document as it would be in the file: a text, or the bytes of another kind of file. With it the beginnings of
    /// the paragraphs that lose a mark there.
    fn whole(&self, cx: &App) -> Result<(Body, Vec<String>), Spoken> {
        if let Page::Word(view) = &self.page {
            let bytes = view.read(cx).editor.write()?;
            return Ok((Body::Bytes(bytes.into()), Vec::new()));
        }
        if let Page::Pdf(view) = &self.page {
            let bytes = view.read(cx).paper.write()?;
            return Ok((Body::Bytes(bytes.into()), Vec::new()));
        }
        match self.text(cx) {
            Ok((text, lost)) => Ok((Body::Text(text), lost)),
            Err(where_) => Err(Spoken::of(|| {
                trf!(
                    "没有保存：Markdown 写不出“{where_}”这一段现在的样子，请改一下它再保存",
                    "Not saved, because Markdown can’t express the part “{where_}” as it is now. Change it, then save"
                )
            })),
        }
    }

    /// A text as it would be in the file, or the beginning of the paragraph that cannot be written.
    fn text(&self, cx: &App) -> Result<(String, Vec<String>), String> {
        match &self.page {
            Page::Start | Page::Word(_) | Page::Pdf(_) => Ok(Default::default()),
            Page::Plain(view) => Ok((view.read(cx).buffer.text(), Vec::new())),
            Page::Rich { view, source } => {
                let blocks = view.read(cx).editor().document().blocks();
                let done = md::write(source, nodes::from_nodes(blocks)).map_err(|e| e.0)?;
                Ok((done.text, done.lost))
            }
        }
    }

    /// Puts a text on the screen. `clean` says that it is what the file has.
    fn show(
        &mut self,
        text: &str,
        rich: bool,
        clean: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.entry = None;
        if !rich || !self.show_rich(text, None, window, cx) {
            let mono = self.kind == Kind::Markdown;
            let (zoom, locked) = (self.zoom, self.file.locked.is_some());
            let view = cx.new(|cx| {
                let mut view = PlainView::new(text, mono, cx);
                view.locked = locked;
                view.set_zoom(zoom, cx);
                view
            });
            let watch = cx.subscribe_in(&view, window, |desk, _, _: &Changed, window, cx| {
                desk.touched(window, cx);
            });
            self.watch.truncate(1);
            self.watch.push(watch);
            self.page = Page::Plain(view);
        }
        self.seen = self.revision(cx);
        self.clean = clean.then_some(self.seen);
        if clean {
            self.saved = hash(text.as_bytes());
        }
        self.name(window, cx);
        cx.notify();
    }

    fn show_word(
        &mut self,
        editor: Editor,
        clean: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.entry = None;
        let (zoom, locked) = (self.zoom, self.file.locked.is_some());
        let view = cx.new(|cx| {
            let mut view = WordView::new(editor, cx);
            view.locked = locked;
            view.set_zoom(zoom, cx);
            view
        });
        self.watch.truncate(1);
        self.watch.push(
            cx.subscribe_in(&view, window, |desk, _, _: &Changed, window, cx| {
                desk.touched(window, cx);
            }),
        );
        // The buttons show what the caret is in.
        self.watch
            .push(cx.subscribe(&view, |_, _, _: &Moved, cx| cx.notify()));
        self.watch.push(
            cx.subscribe(&view, |desk, _, _: &crate::word::view::PartFailed, cx| {
                desk.warn(Text::new(
                    "无法更新 Word 文件中的相关内容，修改未完成",
                    "Couldn’t update the related parts of the Word document, so the change wasn’t made"
                ));
                cx.notify();
            }),
        );
        self.page = Page::Word(view);
        self.count = Default::default();
        self.seen = self.revision(cx);
        self.clean = clean.then_some(self.seen);
        self.name(window, cx);
        cx.notify();
    }

    fn show_pdf(&mut self, paper: Paper, clean: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.entry = None;
        // A narrow window is for the page itself.
        let panel = cx.global::<Shared>().store.on("pages")
            && paper.leaves().len() > 1
            && window.viewport_size().width >= px(840.);
        let view = cx.new(|cx| {
            let mut view = PdfView::new(paper, cx);
            view.panel = panel;
            view
        });
        self.watch.truncate(1);
        let more = [
            cx.subscribe_in(&view, window, |desk, _, _: &Changed, window, cx| {
                desk.touched(window, cx);
            }),
            cx.subscribe_in(&view, window, |desk, _, _: &Typed, window, cx| {
                // What the line below says of typing stays.
                desk.told = true;
                desk.touched(window, cx);
            }),
            cx.subscribe(&view, |_, _, _: &Moved, cx| cx.notify()),
            cx.subscribe(&view, |desk, _, told: &Told, cx| {
                desk.status = told.what.clone();
                desk.alarm = told.alarm;
                cx.notify();
            }),
            cx.subscribe(&view, |desk, _, found: &Found, cx| {
                desk.found(found.0);
                cx.notify();
            }),
            cx.subscribe_in(&view, window, |desk, _, _: &Insert, window, cx| {
                desk.ask_pages(window, cx);
            }),
            cx.subscribe_in(&view, window, |desk, _, why: &Refused, window, cx| {
                desk.ask(
                    why.0.clone(),
                    Some(Text::new(
                        "可以在原处盖一块底色，再写上新的字。看上去是改好了，但原来的字还在文件里，能被搜到或复制出来。",
                        "You can cover the old text with a background color and write the new text on top. It looks changed, but the old text is still in the file, where it can be found and copied."
                    )),
                    vec![(Text::new("盖住再写", "Cover and Write"), Then::Cover), (Text::new(
                        "回去改",
                        "Keep Editing"
                    ), Then::Nothing)],
                    window,
                    cx,
                );
            }),
        ];
        self.watch.extend(more);
        self.page = Page::Pdf(view);
        self.seen = self.revision(cx);
        self.clean = clean.then_some(self.seen);
        self.name(window, cx);
        cx.notify();
    }

    /// The view of a Word or PDF file, which is another one when the file is read again.
    fn shown(&self) -> Option<gpui::EntityId> {
        match &self.page {
            Page::Word(view) => Some(view.entity_id()),
            Page::Pdf(view) => Some(view.entity_id()),
            _ => None,
        }
    }

    /// Asks for another PDF, whose pages come after the one that is looked at.
    fn ask_pages(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Page::Pdf(view) = &self.page else {
            return;
        };
        let (view, after) = (view.clone(), view.read(cx).here_id());
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(tr!("插入 PDF", "Insert PDF").into()),
        });
        cx.spawn_in(window, async move |desk, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let read = async move { File::load(&path).map(|f| f.1) };
            let read = cx.background_executor().spawn(read).await;
            let _ = desk.update(cx, |desk, cx| {
                match read {
                    // The person may have gone on meanwhile.
                    Ok(_) if desk.shown() != Some(view.entity_id()) => desk.warn(OTHER),
                    Ok(bytes) => view.update(cx, |v, cx| v.insert(after, &bytes, cx)),
                    Err(why) => desk.warn(Spoken::of(|| {
                        trf!("插入不了：{why}", "Couldn’t insert the PDF. {why}")
                    })),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Only a successful edit needs a deferred write, after the view's change notification.
    fn settle(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Settlement {
        let Page::Pdf(view) = &self.page else {
            return Settlement::Idle;
        };
        let typing = view.read(cx).typing();
        if !view.update(cx, |v, cx| v.settled(cx)) {
            self.closing = false;
            return Settlement::Blocked;
        }
        if typing {
            self.focus_page(window, cx);
            Settlement::Finished
        } else {
            Settlement::Idle
        }
    }

    /// Changes the Word document.
    fn word(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Editor)) {
        if let Page::Word(view) = &self.page {
            view.update(cx, |v, cx| v.edit(cx, change));
        }
    }

    /// Lays a text out as a document. `tree` is one that Markdown could not say. False when the document would not have
    /// all that the text says.
    fn show_rich(
        &mut self,
        text: &str,
        tree: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let source = Source::new(text);
        let folder = self.path().and_then(Path::parent);
        let mut blocks = nodes::to_nodes(&source.blocks, folder);
        if blocks.last().is_none_or(|n| &*n.kind != "paragraph") {
            // A place to go on after a table or a block of code.
            blocks.push(Node::textblock("paragraph", ""));
        }
        let begin = tree.map_or(DocumentSource::Blocks(blocks), DocumentSource::Json);
        let Ok(view) = rich::open(begin, cx) else {
            return false;
        };
        if tree.is_none() {
            let shown = nodes::from_nodes(view.read(cx).editor().document().blocks());
            if md::canon(shown) != md::canon(source.blocks.clone()) {
                return false;
            }
        }
        let watch = cx.observe_in(&view, window, |desk, _, window, cx| {
            if desk.seen != desk.revision(cx) {
                desk.touched(window, cx);
            }
            // The buttons show what the caret is in.
            cx.notify();
        });
        self.watch.truncate(1);
        self.watch.push(watch);
        let source = Box::new(source);
        self.page = Page::Rich { view, source };
        true
    }

    /// Reads a file. False when it cannot be.
    fn load(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.menu = None;
        let kind = Kind::of(path);
        let done = match kind {
            Kind::Word => self.load_word(path, window, cx),
            Kind::Pdf => self.load_pdf(path, window, cx),
            _ => self.load_text(path, kind, window, cx),
        };
        if let Err(why) = &done {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            self.warn(Spoken::of(|| {
                trf!("打不开“{name}”：{why}", "Couldn’t open “{name}”. {why}")
            }));
            cx.notify();
            return false;
        }
        cx.global::<Shared>().store.opened(path);
        true
    }

    /// Says why a file may only be looked at.
    fn say_locked(&mut self) {
        self.say(self.file.locked.map_or(Spoken::default(), |why| {
            Spoken::of(|| {
                trf!(
                    "{why}，只能查看，可以另存一份",
                    "{why}. You can only view it, but you can save a copy"
                )
            })
        }));
    }

    fn load_word(
        &mut self,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), Spoken> {
        let (mut file, bytes) = File::load(path)?;
        let editor = Editor::open(bytes.into())?;
        let signed = editor.signed();
        file.locked = signed.then_some(Text::new(
            "文件有数字签名，改了签名就失效",
            "This file has a digital signature, which any change would break",
        ));
        self.kind = Kind::Word;
        self.file = file;
        self.say_locked();
        self.show_word(editor, true, window, cx);
        Ok(())
    }

    fn load_pdf(
        &mut self,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), Spoken> {
        let (mut file, bytes) = File::load(path)?;
        let paper = Paper::open(bytes)?;
        file.locked = paper.locked;
        self.kind = Kind::Pdf;
        self.file = file;
        self.say_locked();
        self.show_pdf(paper, true, window, cx);
        Ok(())
    }

    fn load_text(
        &mut self,
        path: &Path,
        kind: Kind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), Spoken> {
        let (file, text) = File::open(path)?;
        self.kind = kind;
        let rich = kind == Kind::Markdown && file.locked.is_none();
        let long = text.len() > LONG;
        self.file = file;
        self.say_locked();
        self.show(&text, rich && !long, true, window, cx);
        if rich && matches!(self.page, Page::Plain(_)) {
            let why = if long {
                Text::new("文件很长", "This file is very long")
            } else {
                Text::new(
                    "有排版视图显示不全的写法",
                    "The formatted view can’t show everything in this file",
                )
            };
            self.say(Spoken::of(|| {
                trf!("{why}，用源码打开", "{why}, so it opened as source")
            }));
        }
        Ok(())
    }

    fn resume(&mut self, place: &Path, draft: Draft, window: &mut Window, cx: &mut Context<Self>) {
        self.kind = draft.kind;
        self.file = match &draft.path {
            Some(path) => File::resume(path, draft.known, draft.kind),
            None => File::new(draft.kind),
        };
        let shown = match &draft.body {
            Body::Text(text) => {
                let rich = self.kind == Kind::Markdown && text.len() <= LONG;
                self.show(text, rich, false, window, cx);
                true
            }
            Body::Tree(tree) => {
                let text = self.path().and_then(|p| Some(File::open(p).ok()?.1));
                let text = text.unwrap_or_default();
                let shown = self.show_rich(&text, Some(tree), window, cx);
                self.seen = self.revision(cx);
                self.clean = None;
                self.name(window, cx);
                shown
            }
            Body::File(whole) => self.resume_file(whole, window, cx),
            Body::Bytes(_) => false,
        };
        if !shown {
            self.warn(Text::new("这份草稿打不开", "This draft can’t be opened"));
            return self.home(cx);
        }
        self.saved = 0;
        if let (Page::Pdf(view), false) = (&self.page, draft.typing.is_null()) {
            view.update(cx, |v, cx| v.go_on(&draft.typing, window, cx));
        }
        self.say(Text::new(
            "恢复了没有保存的修改，还没有写进文件",
            "Your unsaved changes are back. They aren’t in the file yet",
        ));
        if self.keep_latest(cx) && self.kept {
            Store::unkeep(place);
        }
    }

    fn resume_file(&mut self, whole: &Path, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Ok(bytes) = std::fs::read(whole) else {
            return false;
        };
        if self.kind == Kind::Pdf {
            let Ok(paper) = Paper::open(bytes) else {
                return false;
            };
            self.show_pdf(paper, false, window, cx);
            return true;
        }
        let Ok(editor) = Editor::open(bytes.into()) else {
            return false;
        };
        self.show_word(editor, false, window, cx);
        true
    }

    /// The name in the title bar.
    fn name(&self, window: &mut Window, cx: &App) {
        let title = match self.page {
            Page::Start => tr!("文件编辑器", "File Editor").into(),
            _ => {
                let mark = if self.dirty(cx) { "● " } else { "" };
                trf!(
                    "{mark}{} - 文件编辑器",
                    "{mark}{} - File Editor",
                    self.file.name()
                )
            }
        };
        window.set_window_title(&title);
    }

    /// Something was typed.
    fn touched(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.seen = self.revision(cx);
        if !self.alarm && !std::mem::take(&mut self.told) {
            self.status = Spoken::default();
        }
        self.name(window, cx);
        if self.keeping.is_none() {
            // A large file is written less often.
            let size = match &self.page {
                Page::Pdf(view) => view.read(cx).paper.size(),
                _ => 0,
            };
            let wait = DRAFT + Duration::from_micros(size as u64 / 5);
            self.keeping = Some(cx.spawn(async move |desk, cx| {
                cx.background_executor().timer(wait).await;
                let _ = desk.update(cx, |desk, cx| {
                    desk.keeping = None;
                    desk.keep(cx);
                });
            }));
        }
        cx.notify();
    }

    /// Keeps what is not saved as a draft.
    pub fn keep(&mut self, cx: &mut Context<Self>) {
        self.keep_latest(cx);
    }

    /// `kept` may still refer to a previous draft when this attempt fails.
    pub(crate) fn keep_latest(&mut self, cx: &mut Context<Self>) -> bool {
        const FAILED: Text = Text::new(
            "最新修改没有存成草稿",
            "Your latest changes weren’t kept as a draft",
        );
        if let Err(why) = self.write_draft(cx) {
            self.warn(Spoken::of(|| trf!("{FAILED}：{why}", "{FAILED}. {why}")));
            cx.notify();
            return false;
        }
        // Both in one language, whichever is in use.
        let failed = || self.status.starts_with(FAILED.s());
        if self.alarm && lang::with(lang::Lang::Zh, failed) {
            self.say(Spoken::default());
            cx.notify();
        }
        true
    }

    fn write_draft(&mut self, cx: &App) -> Result<(), Spoken> {
        if !self.dirty(cx) {
            self.unkeep();
            return Ok(());
        }
        let body = match self.whole(cx) {
            Ok((Body::Text(text), _)) if hash(text.as_bytes()) == self.saved => {
                self.unkeep();
                return Ok(());
            }
            Ok((body, _)) => body,
            Err(why) => match &self.page {
                Page::Rich { view, .. } => {
                    let root = view.read(cx).editor().document().root().to_json();
                    Body::Tree(root.to_string())
                }
                _ => return Err(why),
            },
        };
        // Beside the file and not in it: the person has not said yet that it is to be there.
        let typing = match &self.page {
            Page::Pdf(view) => view.read(cx).pending(cx),
            _ => Default::default(),
        };
        let draft = Draft {
            typing,
            path: self.file.path.clone(),
            known: self.file.known(),
            kind: self.kind,
            body,
        };
        if !cx.global::<Shared>().store.keep(&self.place, &draft) {
            return Err(Text::new(
                "写不进草稿文件夹，请手动保存文件",
                "The drafts folder can’t be written to, so save the file yourself",
            )
            .into());
        }
        self.kept = true;
        Ok(())
    }

    fn unkeep(&mut self) {
        if std::mem::take(&mut self.kept) {
            Store::unkeep(&self.place);
        }
    }

    /// Looks whether another program wrote the file.
    fn look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.page, Page::Start) || !self.file.changed() {
            return;
        }
        if self.differs(cx) {
            self.warn(Text::new(
                "别的程序改了这个文件；保存时会先问您",
                "Another app changed this file. You’ll be asked before it’s saved",
            ));
            return cx.notify();
        }
        let source = matches!(self.page, Page::Plain(_)) && self.kind == Kind::Markdown;
        let Some(path) = self.file.path.clone() else {
            return;
        };
        if self.load(&path, window, cx) {
            if source && matches!(self.page, Page::Rich { .. }) {
                self.turn(window, cx);
            }
            self.say(Text::new(
                "别的程序改了这个文件，已重新读取",
                "Another app changed this file, so it was opened again",
            ));
            self.focus_page(window, cx);
        }
    }

    pub fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.write(Order::default(), window, cx);
    }

    fn write(&mut self, order: Order, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.page, Page::Start) {
            return;
        }
        match self.settle(window, cx) {
            Settlement::Blocked => return,
            Settlement::Finished => {
                return cx.defer_in(window, |desk, window, cx| desk.write(order, window, cx));
            }
            Settlement::Idle => {}
        }
        let (body, lost) = match self.whole(cx) {
            Ok(whole) => whole,
            Err(why) => {
                self.closing = false;
                self.warn(why);
                return cx.notify();
            }
        };
        let whole = match &body {
            Body::Text(text) => Whole::Text(text),
            Body::Bytes(bytes) => Whole::Bytes(bytes),
            _ => return,
        };
        let backups = cx.global::<Shared>().store.backups();
        let code = self.file.form.code;
        if order.utf8 {
            self.file.form.code = Code::Utf8;
        }
        let locked = self.file.locked;
        let done = match &order.to {
            Some((to, there)) => self.file.save_as(to, *there, whole, &backups),
            None => self.file.save(whole, &backups, order.over),
        };
        if done.is_err() {
            self.file.form.code = code;
        }
        match done {
            Ok(()) => {
                if let Whole::Text(text) = whole {
                    self.saved = hash(text.as_bytes());
                } else {
                    // Another place does not make it one that can be changed.
                    self.file.locked = locked;
                }
                self.wrote(&lost, window, cx)
            }
            Err(SaveError::NeedsPath) => self.ask_place(order.utf8, window, cx),
            Err(SaveError::Changed) if order.to.is_some() => self.ask_over(order, window, cx),
            Err(SaveError::Changed) => {
                self.asked = order;
                self.ask(
                    Spoken::of(|| trf!(
                        "“{}”刚被别的程序改过",
                        "Another app just changed “{}”",
                        self.file.name()
                    )),
                    Some(Text::new(
                        "覆盖会丢掉那边的修改。那一份会先留在备份文件夹里。",
                        "If you replace it, those changes are gone from the file. That version goes to the backups folder first."
                    )),
                    vec![
                        (Text::new("另存一份", "Save a Copy"), Then::SaveAs),
                        (Text::new("覆盖", "Replace"), Then::Over),
                        (CANCEL, Then::Nothing),
                    ],
                    window,
                    cx,
                );
            }
            Err(SaveError::Unknown(c)) => {
                self.asked = order;
                self.ask(
                    Spoken::of(|| {
                        trf!(
                            "这个文件的编码写不了“{c}”",
                            "This file’s encoding has no “{c}”"
                        )
                    }),
                    Some(Text::new(
                        "改用 UTF-8 保存就能写，现在的程序几乎都认得它。",
                        "UTF-8 does, and almost every app can read it.",
                    )),
                    vec![
                        (Text::new("用 UTF-8 保存", "Save as UTF-8"), Then::Utf8),
                        (CANCEL, Then::Nothing),
                    ],
                    window,
                    cx,
                );
            }
            Err(SaveError::Failed(why)) => {
                self.closing = false;
                self.warn(why);
            }
        }
        cx.notify();
    }

    fn wrote(&mut self, lost: &[String], window: &mut Window, cx: &mut Context<Self>) {
        self.clean = Some(self.revision(cx));
        self.unkeep();
        match lost {
            [] => self.say(Text::new("已保存", "Saved")),
            [one, ..] => self.warn(Spoken::of(|| trf!(
                zh: (
                    "已保存。“{one}”等 {} 处有格式在 Markdown 里写不出来，文件里没有它",
                    lost.len()
                ),
                en: (
                    "Saved, without some formatting that Markdown can’t express. It’s in {}, starting with “{one}”",
                    lang::count(lost.len(), "place", "places")
                )
            ))),
        }
        if let Page::Plain(view) = &self.page {
            view.update(cx, |v, _| v.locked = false);
        }
        if let Some(path) = &self.file.path {
            cx.global::<Shared>().store.opened(path);
        }
        self.name(window, cx);
        if self.closing {
            window.remove_window();
        }
    }

    /// Asks for a place in the system's own window, and saves there.
    fn ask_place(&mut self, utf8: bool, window: &mut Window, cx: &mut Context<Self>) {
        let end = self.kind.end();
        let (folder, name) = match self.path() {
            Some(path) => (path.parent().unwrap_or(path).to_owned(), self.file.name()),
            None => (documents(), trf!("未命名.{end}", "Untitled.{end}")),
        };
        let path = cx.prompt_for_new_path(&folder, Some(&name));
        cx.spawn_in(window, async move |desk, cx| {
            let path = path.await;
            let _ = desk.update_in(cx, |desk, window, cx| match path {
                Ok(Ok(Some(mut path))) => {
                    // The system asked about the name as it was typed.
                    let mut other = false;
                    // By another name neither other programs nor this one would know what it is.
                    let odd = desk.odd(&path);
                    if path.extension().is_none() || odd {
                        let mut name = path.file_name().unwrap_or_default().to_owned();
                        name.push(format!(".{end}"));
                        path.set_file_name(name);
                        other = path.exists();
                    }
                    if app::with_file(&path, cx)
                        .is_some_and(|w| w.window_id() != window.window_handle().window_id())
                    {
                        desk.closing = false;
                        desk.warn(Text::new(
                            "这个文件正在另一个窗口里打开，没有保存",
                            "Not saved, because this file is open in another window",
                        ));
                        return cx.notify();
                    }
                    if other {
                        let order = Order {
                            to: Some((path, None)),
                            over: false,
                            utf8,
                        };
                        return desk.ask_over(order, window, cx);
                    }
                    let there = file::seen(&path);
                    let order = Order {
                        to: Some((path, there)),
                        over: false,
                        utf8,
                    };
                    desk.write(order, window, cx);
                }
                _ => desk.closing = false,
            });
        })
        .detach();
    }

    /// Whether a name says that the file is of another kind than it will be.
    fn odd(&self, path: &Path) -> bool {
        let kind = Kind::of(path);
        kind != self.kind && !(kind.text() && self.kind.text())
    }

    /// Asks whether a file goes that the person has not said so of yet.
    fn ask_over(&mut self, mut order: Order, window: &mut Window, cx: &mut Context<Self>) {
        let Some((path, there)) = &mut order.to else {
            return;
        };
        *there = file::seen(path);
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let text = Spoken::of(|| trf!("“{name}”已经存在", "“{name}” already exists"));
        self.asked = order;
        self.ask(
            text,
            Some(Text::new(
                "覆盖后，原来的那一份会留在备份文件夹里。",
                "If you replace it, the old version stays in the backups folder.",
            )),
            vec![
                (Text::new("换个名字", "Choose Another Name"), Then::SaveAs),
                (Text::new("覆盖", "Replace"), Then::Replace),
                (CANCEL, Then::Nothing),
            ],
            window,
            cx,
        );
    }

    fn ask(
        &mut self,
        text: Spoken,
        detail: Option<Text>,
        answers: Vec<(Text, Then)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.question = Some(Question {
            text,
            detail,
            answers,
        });
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn answer(&mut self, then: Then, window: &mut Window, cx: &mut Context<Self>) {
        self.question = None;
        self.focus_page(window, cx);
        cx.notify();
        let mut order = std::mem::take(&mut self.asked);
        match then {
            Then::Nothing => {
                self.closing = false;
                if let Page::Pdf(view) = &self.page {
                    view.update(cx, |v, cx| v.uncover(window, cx));
                }
            }
            Then::Cover => {
                if let Page::Pdf(view) = &self.page {
                    view.update(cx, |v, cx| {
                        v.cover(cx);
                        if v.refused() {
                            v.uncover(window, cx);
                        }
                    });
                }
            }
            Then::Drop(nth) => {
                if let Some((place, _)) = self.drafts.get(nth) {
                    Store::unkeep(place);
                }
                self.home(cx);
            }
            Then::Save => self.save(window, cx),
            Then::SaveAs => self.ask_place(order.utf8, window, cx),
            Then::Over => {
                order.over = true;
                self.write(order, window, cx);
            }
            Then::Replace => self.write(order, window, cx),
            Then::Utf8 => {
                order.utf8 = true;
                self.write(order, window, cx);
            }
            Then::Discard => {
                self.unkeep();
                // The timer would write it again.
                self.keeping = None;
                self.clean = Some(self.revision(cx));
                window.remove_window();
            }
        }
    }

    fn may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if matches!(self.settle(window, cx), Settlement::Blocked) {
            return false;
        }
        if !self.differs(cx) {
            self.unkeep();
            self.keeping = None;
            return true;
        }
        self.closing = true;
        self.ask(
            Spoken::of(|| {
                trf!(
                    "要保存对“{}”的修改吗？",
                    "Do you want to save the changes to “{}”?",
                    self.file.name()
                )
            }),
            None,
            vec![
                (Text::new("保存", "Save"), Then::Save),
                (Text::new("不保存", "Don’t Save"), Then::Discard),
                (CANCEL, Then::Nothing),
            ],
            window,
            cx,
        );
        false
    }

    /// Opens something: here when there is nothing here yet, else in another window.
    fn open(&mut self, begin: Begin, window: &mut Window, cx: &mut Context<Self>) {
        if let Begin::File(path) = &begin {
            if self.path() == Some(path) {
                return;
            }
            if let Some(other) = app::with_file(path, cx) {
                let _ = other.update(cx, |_, window, _| window.activate_window());
                return;
            }
        }
        let empty = self.path().is_none() && !self.dirty(cx);
        if empty {
            self.begin(begin, window, cx);
        } else {
            app::open(begin, cx);
        }
    }

    fn ask_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: None,
        });
        cx.spawn_in(window, async move |desk, cx| {
            if let Ok(Ok(Some(paths))) = paths.await {
                let _ = desk.update_in(cx, |desk, window, cx| desk.open_all(paths, window, cx));
            }
        })
        .detach();
    }

    fn open_all(&mut self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        for path in paths.into_iter().take(20) {
            self.open(Begin::File(path), window, cx);
        }
    }

    /// Files were dropped on the window. A picture goes into a document that can have one.
    fn dropped(&mut self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let picture = |path: &Path| {
            let end = path.extension().unwrap_or_default().to_string_lossy();
            word::view::format(&format!("x.{end}")).is_some()
        };
        match &*paths {
            [path] if self.free(cx) && picture(path) && !matches!(self.page, Page::Plain(_)) => {
                self.picture(path, window, cx);
                self.focus_page(window, cx);
            }
            _ => self.open_all(paths, window, cx),
        }
    }

    /// From the document to its source, or back.
    fn turn(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.file.locked.is_some() {
            return;
        }
        let clean = !self.dirty(cx);
        let text = match self.text(cx) {
            Ok((text, _)) => text,
            Err(where_) => {
                self.warn(Spoken::of(|| {
                    trf!(
                        "Markdown 写不出“{where_}”这一段现在的样子，请先改一下它",
                        "Markdown can’t express the part “{where_}” as it is now. Change it first"
                    )
                }));
                return cx.notify();
            }
        };
        let saved = self.saved;
        match &self.page {
            Page::Start | Page::Word(_) | Page::Pdf(_) => return,
            Page::Rich { view, .. } => {
                // The caret goes to the beginning of the same block.
                let editor = view.read(cx).editor();
                let at = editor.selection().bounds(editor.document()).start;
                let nth = editor.document().resolve(at).map_or(0, |at| at.index(0));
                let before = &editor.document().blocks()[..nth];
                let nth = md::canon(nodes::from_nodes(before)).len();
                let spans = Source::new(&text).blocks;
                let at = spans.get(nth).map_or(text.len(), |b| b.span.0.start);
                self.show(&text, false, clean, window, cx);
                if let Page::Plain(view) = &self.page {
                    let line = text[..at].matches('\n').count();
                    view.update(cx, |v, cx| v.go_to(Place { line, at: 0 }, cx));
                }
            }
            Page::Plain(view) => {
                let caret = view.read(cx).buffer.caret;
                let lines = text.split_inclusive('\n').take(caret.line);
                let at = lines.map(str::len).sum::<usize>() + caret.at;
                self.show(&text, true, clean, window, cx);
                let Page::Rich { view, source } = &self.page else {
                    self.warn(Text::new(
                        "有排版视图显示不全的写法，只能看源码",
                        "The formatted view can’t show everything in this file, so only the source is available"
                    ));
                    return self.focus_page(window, cx);
                };
                let nth = source
                    .blocks
                    .iter()
                    .take_while(|b| b.span.0.end <= at)
                    .count();
                view.update(cx, |v, cx| {
                    let blocks = v.editor().document().blocks();
                    let start: usize = blocks.iter().take(nth).map(Node::size).sum();
                    // Into the first place for text there.
                    let to = (start..start + 8).find_map(|at| {
                        let at = DocPos(at);
                        let place = v.editor().document().resolve(at).ok()?;
                        place.parent().inline_content().then_some(at)
                    });
                    if let Some(to) = to {
                        let _ = v.select_document(Selection::caret(to), window, cx);
                    }
                });
            }
        }
        self.saved = saved;
        self.focus_page(window, cx);
    }

    /// Runs a command of the document's.
    fn run(&mut self, command: impl Command, window: &mut Window, cx: &mut Context<Self>) {
        if let Page::Rich { view, .. } = &self.page {
            view.update(cx, |v, cx| {
                let _ = v.run(command, window, cx);
                v.focus_in(window, cx);
            });
        }
    }

    fn undo(&mut self, redo: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_page(window, cx);
        match &self.page {
            Page::Start => {}
            Page::Rich { .. } => rich::press(if redo { "Redo" } else { "Undo" }, window, cx),
            Page::Plain(view) => {
                view.update(cx, |v, cx| if redo { v.redo(cx) } else { v.undo(cx) })
            }
            Page::Word(view) => view.update(cx, |v, cx| v.back(redo, cx)),
            Page::Pdf(view) => view.update(cx, |v, cx| v.back(redo, cx)),
        }
    }

    /// How large the document is shown.
    fn zoom(&self, cx: &App) -> f32 {
        match &self.page {
            Page::Pdf(view) => view.read(cx).zoom(),
            _ => self.zoom,
        }
    }

    /// Larger or smaller by a step; none is back to the usual size, which for a PDF is that of the window.
    fn step_zoom(&mut self, up: Option<bool>, cx: &mut Context<Self>) {
        if let Page::Pdf(view) = &self.page {
            view.update(cx, |v, cx| {
                let zoom = up.map(|up| v.zoom() * if up { 1.15 } else { 1. / 1.15 });
                v.set_zoom(zoom, cx);
            });
            return cx.notify();
        }
        self.set_zoom(
            up.map_or(1., |up| self.zoom + if up { 0.1 } else { -0.1 }),
            cx,
        );
    }

    fn set_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        let zoom = ((zoom * 10.).round() / 10.).clamp(0.5, 3.);
        if zoom == self.zoom {
            return;
        }
        self.zoom = zoom;
        cx.global::<Shared>().store.set_zoom(zoom);
        match &self.page {
            Page::Plain(view) => view.update(cx, |v, cx| v.set_zoom(zoom, cx)),
            Page::Word(view) => view.update(cx, |v, cx| v.set_zoom(zoom, cx)),
            _ => {}
        }
        cx.notify();
    }

    /// FinalTools went dark or light.
    pub fn retint(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        app::dress(window);
        match &self.page {
            Page::Start => {}
            // The colours of words are part of how they were laid out.
            Page::Rich { view, .. } => view.update(cx, |_, cx| cx.notify()),
            Page::Plain(view) => view.update(cx, |v, cx| v.redraw(cx)),
            Page::Word(view) => view.update(cx, |_, cx| cx.notify()),
            Page::Pdf(view) => view.update(cx, |_, cx| cx.notify()),
        }
        window.refresh();
        cx.notify();
    }

    /// The interface is in another language.
    pub fn reword(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.name(window, cx);
        // It has the tools there was no room for, which are others now.
        if matches!(self.menu, Some((menus::Menu::More(_), _))) {
            self.menu = None;
        }
        match &self.page {
            Page::Start => {}
            Page::Rich { view, .. } => view.update(cx, |_, cx| cx.notify()),
            Page::Plain(view) => view.update(cx, |_, cx| cx.notify()),
            Page::Word(view) => view.update(cx, |v, cx| v.reword(cx)),
            Page::Pdf(view) => view.update(cx, |_, cx| cx.notify()),
        }
        window.refresh();
        cx.notify();
    }

    /// What is selected, to look for it. Text of more than one line is none.
    fn chosen(&self, cx: &mut Context<Self>) -> String {
        let text = match &self.page {
            Page::Start => String::new(),
            Page::Rich { view, .. } => {
                let editor = view.read(cx).editor();
                let range = editor.selection().bounds(editor.document());
                let root = editor.document().root();
                let text = root.text_between(range.start.0, range.end.0, "\n", "");
                text.unwrap_or_default()
            }
            Page::Plain(view) => view.read(cx).buffer.selected(),
            Page::Word(view) => view.read(cx).editor.selected_text(),
            Page::Pdf(view) => return view.update(cx, |v, _| v.selected()).replace('\n', " "),
        };
        if text.contains(['\n', '\u{fffc}']) {
            return String::new();
        }
        text
    }

    /// Opens the box for one of its uses.
    fn enter(&mut self, what: For, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        let text = match (&self.page, what) {
            (Page::Start, _) => return,
            (_, For::Find) => self.chosen(cx),
            (Page::Rich { view, .. }, For::Link) => {
                rich::link_at(view.read(cx).editor()).unwrap_or_default()
            }
            (Page::Word(view), For::Link) if !view.read(cx).locked => {
                let link = view.read(cx).editor.link();
                link.map(|l| l.1).unwrap_or_default()
            }
            (Page::Rich { view, .. }, For::Language) => {
                let editor = view.read(cx).editor();
                match rich::attr_around(editor, "codeBlock", "language") {
                    Some((_, language)) => language,
                    None => return,
                }
            }
            _ => return,
        };
        let field = cx.new(|cx| PlainView::field(&text, cx));
        let focus = field.focus_handle(cx);
        window.focus(&focus, cx);
        self.typed = (what == For::Find).then(|| {
            // What is found is marked while it is typed.
            cx.subscribe(&field, |desk, field, _: &Changed, cx| {
                let what = field.read(cx).buffer.text().to_lowercase();
                desk.mark(what, cx);
                if let Some(entry) = &mut desk.entry {
                    entry.nth = None;
                    entry.matches = None;
                }
                cx.notify();
            })
        });
        self.entry = Some(Entry {
            what,
            field,
            with: None,
            nth: None,
            matches: None,
        });
        if what == For::Find {
            self.mark(text.to_lowercase(), cx);
        }
        cx.notify();
    }

    /// Whether what is found can be replaced.
    fn replaces(&self, cx: &App) -> bool {
        self.free(cx) && !matches!(self.page, Page::Pdf(_))
    }

    /// Opens the boxes to find something and to put something else there.
    fn enter_replace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.replaces(cx) {
            return;
        }
        if !self.entry.as_ref().is_some_and(|e| e.what == For::Find) {
            self.enter(For::Find, window, cx);
        }
        let with = cx.new(|cx| PlainView::field("", cx));
        if let Some(entry) = &mut self.entry {
            if entry.with.is_none() {
                if !entry.field.read(cx).buffer.text().is_empty() {
                    let focus = with.focus_handle(cx);
                    window.focus(&focus, cx);
                }
                entry.with = Some(with);
            }
        }
        cx.notify();
    }

    fn mark(&mut self, what: String, cx: &mut Context<Self>) {
        match &self.page {
            Page::Plain(view) => view.update(cx, |v, cx| {
                v.finding = what;
                cx.notify();
            }),
            Page::Word(view) => view.update(cx, |v, cx| {
                v.finding = what;
                cx.notify();
            }),
            Page::Pdf(view) => view.update(cx, |v, cx| {
                v.finding = what;
                cx.notify();
            }),
            _ => {}
        }
    }

    fn leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.entry.take().is_some() {
            self.mark(String::new(), cx);
            self.focus_page(window, cx);
            cx.notify();
        }
    }

    /// Enter in the box, with or without Shift.
    fn entered(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = &self.entry else {
            return;
        };
        let what = entry.what;
        let text = entry.field.read(cx).buffer.text();
        if what == For::Find {
            return self.find(&text.to_lowercase(), !back, window, cx);
        }
        let text = text.trim().to_owned();
        let done = match (&self.page, what) {
            (Page::Word(view), For::Link) => view.update(cx, |v, cx| {
                v.edit(cx, |e| e.set_link(&text)).unwrap_or(false)
            }),
            (Page::Rich { view, .. }, For::Link) => {
                view.update(cx, |v, cx| link(v, text, window, cx))
            }
            (Page::Rich { view, .. }, _) => view.update(cx, |v, cx| {
                let editor = v.editor();
                let Some((at, _)) = rich::attr_around(editor, "codeBlock", "language") else {
                    return true;
                };
                let language = if text.is_empty() {
                    Value::Null
                } else {
                    text.into()
                };
                let mut tx = editor.transaction();
                tx.push(Step::set_node_attribute(at, "language", language));
                v.apply_node_view(tx, window, cx).is_ok()
            }),
            _ => return,
        };
        if done {
            self.leave(window, cx);
        } else {
            self.warn(Text::new(
                "这个地址不能做链接",
                "This address can’t be a link",
            ));
            cx.notify();
        }
    }

    fn find(&mut self, what: &str, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if what.is_empty() {
            return;
        }
        let nth = match &self.page {
            Page::Start => return,
            Page::Plain(view) => view.update(cx, |v, cx| {
                v.finding = what.into();
                v.find(forward, cx)
            }),
            Page::Word(view) => view.update(cx, |v, cx| {
                v.finding = what.into();
                v.find(forward, cx)
            }),
            Page::Rich { view, .. } => view.update(cx, |v, cx| {
                let cache = &mut self.entry.as_mut()?.matches;
                let (hit, nth, all) = rich::find(v.editor(), cx.entity_id(), what, forward, cache)?;
                v.select_document(hit, window, cx).ok()?;
                Some((nth, all))
            }),
            Page::Pdf(view) => {
                let found = view.update(cx, |v, cx| {
                    v.finding = what.into();
                    v.find(forward, cx)
                });
                let Some(found) = found else {
                    self.say(Text::new("正在找…", "Searching…"));
                    return cx.notify();
                };
                found
            }
        };
        self.found(nth);
        cx.notify();
    }

    fn found(&mut self, nth: Option<(usize, usize)>) {
        if nth.is_some() {
            self.say(Spoken::default());
        } else {
            self.warn(Text::new("没有找到", "Not found"));
        }
        if let Some(entry) = &mut self.entry {
            entry.nth = nth.or(Some((0, 0)));
        }
    }

    /// Puts what the second box says in the place of what is found: here, or everywhere.
    fn replace(&mut self, all: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Entry {
            field,
            with: Some(with),
            ..
        }) = &self.entry
        else {
            return;
        };
        let what = field.read(cx).buffer.text().to_lowercase();
        let with = with.read(cx).buffer.text();
        if what.is_empty() || !self.replaces(cx) {
            return;
        }
        if all {
            let count = match &self.page {
                Page::Plain(view) => view.update(cx, |v, cx| v.replace_all(&what, &with, cx)),
                Page::Word(view) => view.update(cx, |v, cx| {
                    let done = v.edit(cx, |e| e.replace_all(&what, &with));
                    done.unwrap_or(0)
                }),
                Page::Rich { view, .. } => view.update(cx, |v, cx| {
                    rich::replace(v, &rich::all(v.editor(), &what), &with, window, cx)
                }),
                Page::Start | Page::Pdf(_) => return,
            };
            match count {
                0 => self.warn(Text::new("没有找到", "Not found")),
                n => {
                    self.say(Spoken::of(|| {
                        trf!(
                            zh: ("已替换 {n} 处，Ctrl+Z 可以一次撤销"),
                            en: (
                                "Replaced {}. Undo it all with Ctrl+Z",
                                lang::count(n, "match", "matches")
                            )
                        )
                    }));
                    self.told = true;
                }
            }
            if let Some(entry) = &mut self.entry {
                entry.nth = None;
            }
            return cx.notify();
        }
        if self.chosen(cx).to_lowercase() == what {
            match &self.page {
                Page::Plain(view) => {
                    let mut nth = None;
                    view.update(cx, |v, cx| {
                        v.edit(cx, |b| nth = b.replace_next(&what, &with));
                        v.finding = what;
                    });
                    self.found(nth);
                    return cx.notify();
                }
                Page::Word(view) => {
                    view.update(cx, |v, cx| v.edit(cx, |e| e.replace(&what, &with)));
                }
                Page::Rich { view, .. } => view.update(cx, |v, cx| {
                    let editor = v.editor();
                    let range = editor.selection().bounds(editor.document());
                    let here = [(range.start.0, range.end.0)];
                    rich::replace(v, &here, &with, window, cx);
                }),
                Page::Start | Page::Pdf(_) => return,
            }
        }
        if let Page::Word(view) = &self.page {
            // It went on to the next already; only which one that is has to be known.
            let nth = view.read(cx).nth();
            if nth.is_some() {
                if let Some(entry) = &mut self.entry {
                    entry.nth = nth;
                }
                return cx.notify();
            }
        }
        self.find(&what, true, window, cx);
    }

    /// Asks for a picture in the system's own window, and puts it in.
    fn ask_picture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(tr!("选择图片", "Choose Image").into()),
        });
        cx.spawn_in(window, async move |desk, cx| {
            if let Ok(Ok(Some(paths))) = paths.await {
                let _ = desk.update_in(cx, |desk, window, cx| {
                    if let Some(path) = paths.first() {
                        desk.picture(path, window, cx);
                        desk.focus_page(window, cx);
                    }
                });
            }
        })
        .detach();
    }

    fn picture(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let done = match &self.page {
            Page::Word(_) | Page::Pdf(_) => {
                let place = |desk: &Desk, cx: &App| match &desk.page {
                    Page::Word(view) => {
                        let editor = &view.read(cx).editor;
                        Some((editor.revision(), editor.selection()))
                    }
                    _ => None,
                };
                let was = place(self, cx);
                return self.read_picture(path.into(), window, cx, move |desk, bytes, cx| {
                    let now = place(desk, cx);
                    let done = match &desk.page {
                        // Where the caret was has moved with what was typed since.
                        Page::Word(_) if now.as_ref().map(|n| n.0) != was.as_ref().map(|w| w.0) => {
                            return desk.warn(Text::new(
                                "读图片时文档改过了，没有放进去，请再选一次",
                                "The document changed while the image was being read, so it wasn’t added. Choose it again"
                            ));
                        }
                        Page::Word(view) => view.update(cx, |v, cx| {
                            if let Some((_, (a, b))) = was {
                                v.editor.go(a, false);
                                v.editor.go(b, true);
                            }
                            v.insert_picture(&bytes, cx)
                        }),
                        Page::Pdf(view) => view.update(cx, |v, cx| v.hold(&bytes, false, cx)),
                        _ => true,
                    };
                    if !done {
                        desk.warn(NO_PICTURE);
                    }
                });
            }
            Page::Rich { view, .. } => {
                let folder = self.path().and_then(Path::parent);
                let node = nodes::picture(path, folder);
                node.is_some_and(|node| {
                    view.update(cx, |v, cx| {
                        let editor = v.editor();
                        let range = editor.selection().bounds(editor.document());
                        let after = DocPos(range.start.0 + node.size());
                        let mut tx = editor.transaction();
                        tx.push(Edit::ReplaceInline {
                            range,
                            nodes: vec![node],
                        });
                        tx.select(Selection::caret(after));
                        v.apply_node_view(tx, window, cx).is_ok()
                    })
                })
            }
            _ => return,
        };
        if !done {
            self.warn(NO_PICTURE);
        }
        cx.notify();
    }

    /// Reads a picture without holding up the window, and does something with it.
    fn read_picture(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Desk, Vec<u8>, &mut Context<Desk>) + 'static,
    ) {
        let view = self.shown();
        cx.spawn_in(window, async move |desk, cx| {
            let read = async move { crate::photo::load(&path) };
            let read = cx.background_executor().spawn(read).await;
            let _ = desk.update_in(cx, |desk, window, cx| {
                match read {
                    Ok(_) if desk.shown() != view => desk.warn(OTHER),
                    Ok(bytes) => then(desk, bytes, cx),
                    Err(why) => desk.warn(why),
                }
                desk.focus_page(window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn insert_table(
        &mut self,
        rows: usize,
        columns: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Page::Word(view) = &self.page {
            return view.update(cx, |v, cx| {
                let room = v.room();
                v.edit(cx, |e| e.insert_table(rows, columns, room));
            });
        }
        let (Some(rows), Some(columns)) = (NonZeroUsize::new(rows), NonZeroUsize::new(columns))
        else {
            return;
        };
        let table = gpdoc_plugin_table::Insert {
            rows,
            columns,
            with_header_row: true,
        };
        self.run(table, window, cx);
    }

    fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        let (ctrl, shift) = (k.modifiers.control, k.modifiers.shift);
        let key = k.key.as_str();
        if let Some(question) = &self.question {
            let then = match key {
                "enter" => question.answers.first(),
                "escape" => question.answers.last(),
                _ => None,
            };
            if let Some((_, then)) = then.copied() {
                self.answer(then, window, cx);
            }
            return cx.stop_propagation();
        }
        if k.modifiers.alt || k.modifiers.platform {
            return;
        }
        if self.menu.is_some() {
            // The document behind a menu gets no keys.
            if key == "escape" {
                self.menu = None;
                self.focus_page(window, cx);
                cx.notify();
            }
            return cx.stop_propagation();
        }
        if let Some(Entry {
            what, field, with, ..
        }) = &self.entry
        {
            let has = |field: &Entity<PlainView>| {
                field.focus_handle(cx).is_focused(window) && !field.read(cx).composing()
            };
            let within = has(field);
            let other = with.as_ref().is_some_and(has);
            match key {
                "enter" if within => self.entered(shift, window, cx),
                "enter" if other => self.replace(ctrl, window, cx),
                "tab" if within || other => {
                    let to = if within { with.as_ref() } else { Some(field) };
                    if let Some(focus) = to.map(|f| f.focus_handle(cx)) {
                        window.focus(&focus, cx);
                    }
                }
                "escape" if within || other || *what == For::Find => self.leave(window, cx),
                "f3" => self.entered(shift, window, cx),
                _ if ctrl => return self.shortcut(key, shift, window, cx),
                _ => return,
            }
            return cx.stop_propagation();
        }
        if ctrl {
            self.shortcut(key, shift, window, cx);
        }
    }

    fn shortcut(&mut self, key: &str, shift: bool, window: &mut Window, cx: &mut Context<Self>) {
        match (key, shift) {
            ("s", false) => self.save(window, cx),
            ("s", true) if !matches!(self.page, Page::Start) => self.ask_place(false, window, cx),
            ("o", false) => self.ask_file(window, cx),
            ("n", false) => {
                // Another one of what is open here; a PDF is not begun from nothing.
                let kind = match self.kind {
                    Kind::Pdf => Kind::Markdown,
                    kind => kind,
                };
                self.open(Begin::New(kind), window, cx);
            }
            ("n", true) => self.open(Begin::New(Kind::Text), window, cx),
            ("f", false) => self.enter(For::Find, window, cx),
            ("h", false) => self.enter_replace(window, cx),
            ("k", false) => self.enter(For::Link, window, cx),
            ("/", false) if self.kind == Kind::Markdown => self.turn(window, cx),
            ("w", false) => {
                if self.may_close(window, cx) {
                    window.remove_window();
                }
            }
            ("=" | "+", _) => self.step_zoom(Some(true), cx),
            ("-", false) => self.step_zoom(Some(false), cx),
            ("0", false) => self.step_zoom(None, cx),
            ("\\", false) if self.kind == Kind::Pdf => self.toggle_pages(cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    /// Shows the pages beside a PDF, or puts them away.
    fn toggle_pages(&mut self, cx: &mut Context<Self>) {
        if let Page::Pdf(view) = &self.page {
            let on = view.update(cx, |v, cx| {
                v.panel = !v.panel;
                cx.notify();
                v.panel
            });
            cx.global::<Shared>().store.set("pages", on.into());
            cx.notify();
        }
    }

    fn copy(&mut self, cut: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Page::Rich { view, .. } = &self.page else {
            return;
        };
        let copied = view.update(cx, |v, cx| rich::copy(v, cx));
        if copied && cut {
            rich::press("Backspace", window, cx);
        }
    }

    fn body(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        match &self.page {
            Page::Start => self.start_page(cx).into_any_element(),
            Page::Plain(view) => div()
                .size_full()
                .pt(px(10.))
                .child(view.clone())
                .into_any_element(),
            Page::Word(view) => div()
                .size_full()
                .relative()
                .overflow_hidden()
                .child(view.clone())
                .children(self.table_strip(cx))
                .into_any_element(),
            Page::Pdf(view) => div()
                .size_full()
                .relative()
                .overflow_hidden()
                .child(view.clone())
                .children(self.paper_strip(cx))
                .into_any_element(),
            Page::Rich { view, .. } => EditorSurface::new(view)
                .layout(|page| {
                    let page = page
                        .max_w(rems(48.))
                        .px(rems(2.2))
                        .pt(rems(1.6))
                        .pb(rems(8.));
                    div().w_full().flex().justify_center().child(page)
                })
                .into_any_element(),
        }
    }
}

/// Makes the selection a link, or puts the address in where nothing is selected. No address takes the link away.
fn link(
    view: &mut EditorView,
    to: String,
    window: &mut Window,
    cx: &mut Context<EditorView>,
) -> bool {
    use gpdoc_plugin_link::{Set, Unset};
    if to.is_empty() {
        let _ = view.run(Unset, window, cx);
        return true;
    }
    let editor = view.editor();
    let range = editor.selection().bounds(editor.document());
    if !range.is_empty() || rich::link_at(editor).is_some() {
        if range.is_empty() {
            rich::select_link(view, window, cx);
        }
        return matches!(
            view.run(Set::new(to), window, cx),
            Ok(CommandOutcome::Applied(_))
        );
    }
    let end = DocPos(range.start.0 + to.encode_utf16().count());
    let mark = Mark::new("link", [("href".into(), Value::String(to.clone()))].into());
    let marks = vec![mark];
    let mut tx = editor.transaction();
    tx.push(Edit::ReplaceInline {
        range,
        nodes: vec![TextRun { text: to, marks }.into()],
    });
    tx.select(Selection::caret(end));
    view.apply_node_view(tx, window, cx).is_ok()
}

impl Render for Desk {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The document is measured in these, the bars are not.
        window.set_rem_size(px(16. * self.zoom));
        let me = cx.weak_entity();
        // Before the document takes the wheel for itself.
        let wheel = canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                window.on_mouse_event(move |e: &ScrollEvent, phase, _, cx| {
                    if phase != DispatchPhase::Capture || !e.modifiers.control {
                        return;
                    }
                    let y = match e.delta {
                        ScrollDelta::Pixels(p) => f32::from(p.y),
                        ScrollDelta::Lines(l) => l.y,
                    };
                    cx.stop_propagation();
                    let _ = me.update(cx, |desk, cx| desk.step_zoom(Some(y > 0.), cx));
                });
            },
        );
        let body = self.body(cx);
        div()
            .id("desk")
            .track_focus(&self.focus)
            .key_context("desk")
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(theme::paper())
            .text_color(theme::text())
            .font_family("Microsoft YaHei UI")
            .text_size(rems(1.))
            .line_height(gpui::relative(1.7))
            .capture_key_down(cx.listener(Self::key))
            .on_action(cx.listener(|d, _: &rich::Copy, window, cx| d.copy(false, window, cx)))
            .on_action(cx.listener(|d, _: &rich::Cut, window, cx| d.copy(true, window, cx)))
            .on_drop(cx.listener(|desk, paths: &ExternalPaths, window, cx| {
                desk.dropped(paths.paths().to_vec(), window, cx);
            }))
            .children(self.tools(window, cx))
            .children(self.entry_bar(window, cx))
            .child(div().flex_1().min_h_0().w_full().child(body))
            .children(self.status_bar(cx))
            .child(wheel.absolute().size_0())
            .children(self.menu_box(window, cx))
            .children(self.question_box(cx))
    }
}
