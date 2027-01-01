//! The open document: the caret, what may be done to the text, and undo.

use lang::{tr, trf, Spoken, Text};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use super::cut::{self, Pos};
use super::model::*;
use super::pack::{self, Now, Pack, Parts};
use super::styles::{Align, Lists, Look, Set, Styles, PAR, RUN};
use super::xml::{self, El, Node};

/// Steps of undo that are kept. What two of them share is there once.
const STEPS: usize = 500;
/// Typed without a pause as long as this is one step.
const PAUSE: Duration = Duration::from_millis(900);

/// All of the document that can change.
#[derive(Clone)]
struct State {
    blocks: Rc<Blocks>,
    parts: Rc<Parts>,
    revision: u64,
}

struct Step {
    state: State,
    anchor: Pos,
    caret: Pos,
}

pub struct Editor {
    counts: std::cell::RefCell<Vec<(std::rc::Weak<Block>, usize)>>,
    pack: Pack,
    tree: Tree,
    now: State,
    styles: Rc<Styles>,
    lists: Rc<Lists>,
    /// How far apart the stops of tabs are when a paragraph names none.
    tab: i32,
    pub caret: Pos,
    /// Where the selection began.
    pub anchor: Pos,
    /// The look of what is typed next, when it was chosen with nothing selected.
    pending: Option<Rc<El>>,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// Where typing would go on in the same step.
    typing: Option<(Pos, Instant)>,
    revisions: u64,
    pub part_failed: bool,
}

/// What was copied, to put it in again with all it had.
#[derive(Clone)]
pub struct Clip {
    pub text: String,
    blocks: Blocks,
    /// Relations and lists are of one document, as it was then.
    of: u64,
    parts: Rc<Parts>,
    lists: Rc<Lists>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heading {
    Text,
    Title,
    Level(u8),
}

impl Heading {
    /// 0 is plain text.
    pub fn of(n: u8) -> Heading {
        match n {
            0 => Heading::Text,
            n => Heading::Level(n),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    Above,
    Below,
    Left,
    Right,
}

/// What the buttons show about the place of the caret.
#[derive(Clone, Debug, Default)]
pub struct Here {
    pub look: Look,
    pub set: Set,
    pub style: String,
    pub list: Option<bool>,
    pub table: bool,
    pub link: Option<String>,
}

pub fn style_name(name: &str) -> String {
    let low = name.to_ascii_lowercase();
    match &*low {
        "normal" => tr!("正文", "Normal").into(),
        "title" => tr!("大标题", "Title").into(),
        "subtitle" => tr!("副标题", "Subtitle").into(),
        "list paragraph" => tr!("列表段落", "List Paragraph").into(),
        "no spacing" => tr!("无间隔", "No Spacing").into(),
        "quote" => tr!("引用", "Quote").into(),
        "caption" => tr!("题注", "Caption").into(),
        "body text" => tr!("正文文本", "Body Text").into(),
        "header" => tr!("页眉", "Header").into(),
        "footer" => tr!("页脚", "Footer").into(),
        _ => match low.strip_prefix("heading ") {
            Some(n) => trf!("标题 {n}", "Heading {n}"),
            None => match low.strip_prefix("toc ") {
                Some(n) if n != "heading" => trf!("目录 {n}", "TOC {n}"),
                _ => name.into(),
            },
        },
    }
}

/// Counts as Word does: each Chinese character, and each word of others.
pub fn count(text: &str) -> usize {
    let (mut n, mut word) = (0, false);
    for c in text.chars() {
        // One language: the marks that count as characters.
        let wide = matches!(c as u32, 0x2E80..=0x9FFF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF | 0xFF00..=0xFFEF | 0x20000..=0x3FFFF)
            || "，。、；：？！“”‘’（）《》【】…—·".contains(c);
        if wide {
            n += 1;
            word = false;
        } else if c.is_whitespace() || c == '\u{FFFC}' {
            word = false;
        } else if !std::mem::replace(&mut word, true) {
            n += 1;
        }
    }
    n
}

fn low(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

impl Editor {
    pub fn open(bytes: Rc<[u8]>) -> Result<Editor, Spoken> {
        let pack = Pack::open(bytes)?;
        let parts = Parts::new();
        let main = pack::text(&pack, &parts, &pack.main).ok_or(Text::new(
            "不是完整的 Word 文件",
            "This isn’t a complete Word document",
        ))?;
        let tree = Tree::read(&main).ok_or(Text::new(
            "这份文件的写法认不出来，请用 Word 打开",
            "This document is written in a way that can’t be read here. Open it in Word",
        ))?;
        let mut own = Editor {
            counts: Default::default(),
            now: State {
                blocks: tree.blocks.clone(),
                parts: Rc::new(parts),
                revision: 0,
            },
            pack,
            tree,
            styles: Rc::default(),
            lists: Rc::default(),
            tab: 720,
            caret: Pos::default(),
            anchor: Pos::default(),
            pending: None,
            undo: Vec::new(),
            redo: Vec::new(),
            typing: None,
            revisions: 0,
            part_failed: false,
        };
        own.reread();
        let settings = pack::kind(&own.pack, &own.now.parts, "settings");
        let settings = settings.and_then(|name| pack::text(&own.pack, &own.now.parts, &name));
        let settings = settings.as_deref().and_then(super::xml::root);
        let tab = settings.and_then(|s| s.find("w:defaultTabStop")?.number("w:val"));
        own.tab = tab.unwrap_or(720).clamp(60, 14400);
        own.start();
        Ok(own)
    }

    /// Reads the styles and lists again, after their parts changed.
    fn reread(&mut self) {
        let part = |kind| {
            let name = pack::kind(&self.pack, &self.now.parts, kind)?;
            pack::text(&self.pack, &self.now.parts, &name)
        };
        self.styles = Rc::new(Styles::read(
            part("styles").as_deref(),
            part("theme").as_deref(),
        ));
        self.lists = Rc::new(Lists::read(part("numbering").as_deref()));
    }

    pub fn signed(&self) -> bool {
        self.pack.signed
    }

    pub fn blocks(&self) -> &Rc<Blocks> {
        &self.now.blocks
    }

    pub fn styles(&self) -> &Rc<Styles> {
        &self.styles
    }

    pub fn lists(&self) -> &Rc<Lists> {
        &self.lists
    }

    /// The `w:sectPr` of the last section: the paper and its margins.
    pub fn page(&self) -> &El {
        &self.tree.page
    }

    pub fn tab(&self) -> i32 {
        self.tab
    }

    pub fn revision(&self) -> u64 {
        self.now.revision
    }

    /// The whole file as it is now.
    pub fn write(&self) -> Result<Vec<u8>, Spoken> {
        let mut parts = (*self.now.parts).clone();
        let tree = Tree {
            blocks: self.now.blocks.clone(),
            ..self.tree.clone()
        };
        let text = tree.write();
        // What is written has to be read as what is on the screen.
        let again = Tree::read(&text).ok_or(Text::new(
            "写出来的内容读不回来，没有保存",
            "Not saved, because the document couldn’t be read back",
        ))?;
        let words = |blocks: &Blocks| {
            let paths = cut::paths(blocks);
            let all = paths.iter().filter_map(|p| cut::par(blocks, p));
            all.map(Par::text).collect::<Vec<_>>()
        };
        if words(&again.blocks) != words(&self.now.blocks) {
            return Err(Text::new(
                "写出来的内容和屏幕上的不一样，没有保存",
                "Not saved, because what was written doesn’t match what you see",
            )
            .into());
        }
        parts.insert(self.pack.main.clone(), text.into_bytes().into());
        let out = self.pack.write(&parts).ok_or(Text::new(
            "写不成 Word 文件",
            "Couldn’t make a Word document",
        ))?;
        Pack::open(out.as_slice().into())?;
        Ok(out)
    }

    /// A file inside the document, such as a picture, by the relation that leads to it.
    pub fn media(&self, rel: &str) -> Option<(String, Rc<[u8]>)> {
        let name = pack::inside(&self.pack, &self.now.parts, rel)?;
        let bytes = pack::bytes(&self.pack, &self.now.parts, &name)?;
        Some((name, bytes))
    }

    pub fn media_reader(&self) -> impl FnMut(&str) -> Option<Vec<u8>> + '_ {
        pack::media_reader(&self.pack, &self.now.parts)
    }

    /// Where a link leads.
    pub fn address(&self, rel: &str) -> Option<String> {
        pack::target(&self.pack, &self.now.parts, rel)
    }

    pub fn targets(&self) -> pack::Targets<'_> {
        pack::Targets::new(&self.pack, &self.now.parts)
    }

    pub fn par(&self, path: &[usize]) -> Option<&Par> {
        cut::par(&self.now.blocks, path)
    }

    fn len(&self, path: &[usize]) -> usize {
        self.par(path).map_or(0, Par::len)
    }

    /// The words of the document, a line for each paragraph.
    pub fn text(&self) -> String {
        let paths = cut::paths(&self.now.blocks);
        let all = paths.iter().filter_map(|p| self.par(p));
        all.map(|p| p.text() + "\n").collect()
    }

    /// The status bar needs a new count after each edit. Keep one subtotal per
    /// top-level block, for the lifetime of this document only.
    pub fn word_count(&self) -> usize {
        // text() separates paragraphs with newlines. Runs within one
        // paragraph, however, can be parts of the same word.
        fn subtotal(block: &Rc<Block>) -> usize {
            if let Block::Par(par) = &**block {
                return count(&par.text());
            }
            let mut sum = 0;
            cut::visit(std::slice::from_ref(block), |_, par| {
                sum += count(&par.text())
            });
            sum
        }

        let blocks = self.blocks();
        let mut counts = self.counts.borrow_mut();
        counts.resize_with(blocks.len(), Default::default);
        if counts.capacity() > 4 * counts.len() + 64 {
            counts.shrink_to_fit();
        }
        let mut total = 0;
        for (block, (known, n)) in blocks.iter().zip(counts.iter_mut()) {
            // A Weak keeps the address reserved. Rc::make_mut clones the block
            // or detaches its weak references before changing any of its text.
            if known.as_ptr() != Rc::as_ptr(block) {
                *n = subtotal(block);
                *known = Rc::downgrade(block);
            }
            total += *n;
        }
        total
    }

    // ---- undo ----

    /// Keeps the document as it is, to come back to. All changes go through here.
    fn step(&mut self) {
        self.undo.push(Step {
            state: self.now.clone(),
            anchor: self.anchor.clone(),
            caret: self.caret.clone(),
        });
        if self.undo.len() > STEPS {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.typing = None;
        self.changed();
    }

    fn changed(&mut self) {
        self.revisions += 1;
        self.now.revision = self.revisions;
    }

    pub fn back(&mut self, redo: bool) -> bool {
        let from = if redo { &mut self.redo } else { &mut self.undo };
        let Some(step) = from.pop() else {
            return false;
        };
        let old = Step {
            state: std::mem::replace(&mut self.now, step.state),
            anchor: std::mem::replace(&mut self.anchor, step.anchor),
            caret: std::mem::replace(&mut self.caret, step.caret),
        };
        let other = !Rc::ptr_eq(&old.state.parts, &self.now.parts);
        let to = if redo { &mut self.undo } else { &mut self.redo };
        to.push(old);
        self.typing = None;
        self.pending = None;
        if other {
            self.reread();
        }
        true
    }

    fn blocks_mut(&mut self) -> &mut Blocks {
        Rc::make_mut(&mut self.now.blocks)
    }

    /// Changes other parts of the file than the document.
    fn parts<T>(
        &mut self,
        before: impl FnOnce(&mut Self),
        change: impl FnOnce(&mut Now) -> Option<T>,
    ) -> Option<T> {
        let mut parts = (*self.now.parts).clone();
        let Some(done) = change(&mut Now {
            pack: &self.pack,
            parts: &mut parts,
        }) else {
            self.part_failed = true;
            return None;
        };
        // A failed edit must leave the revision and undo/redo history alone.
        // A paste already has a step covering all of its parts.
        before(self);
        self.now.parts = Rc::new(parts);
        self.reread();
        Some(done)
    }

    // ---- the caret ----

    fn start(&mut self) {
        let first = cut::paths(&self.now.blocks).into_iter().next();
        self.caret = Pos::new(&first.unwrap_or_default(), 0);
        self.anchor = self.caret.clone();
    }

    pub fn selection(&self) -> (Pos, Pos) {
        let (a, b) = (self.anchor.clone(), self.caret.clone());
        if a <= b {
            (a, b)
        } else {
            (b, a)
        }
    }

    pub fn selected(&self) -> bool {
        self.anchor != self.caret
    }

    /// The paragraphs of the selection, with where in them it begins and ends.
    pub fn spans(&self) -> Vec<(Vec<usize>, usize, usize)> {
        let (a, b) = self.selection();
        if a.path == b.path {
            return vec![(a.path, a.at, b.at)];
        }
        // Paths are ordered by top-level block first. Restore that index after
        // walking just the slice, then trim nested paths at either end.
        let blocks = self.now.blocks.as_slice();
        let (start, blocks) = match (a.path.first(), b.path.first()) {
            (Some(&i), Some(&j)) if j < blocks.len() => (i, &blocks[i..=j]),
            _ => (0, blocks),
        };
        let mut paths = cut::paths(blocks);
        if start != 0 {
            for path in &mut paths {
                path[0] += start;
            }
        }
        let within = paths.into_iter().filter(|p| *p >= a.path && *p <= b.path);
        within
            .map(|p| {
                let from = if p == a.path { a.at } else { 0 };
                let to = if p == b.path { b.at } else { self.len(&p) };
                (p, from, to)
            })
            .collect()
    }

    pub fn selected_text(&self) -> String {
        let mut out = String::new();
        let mut last: Option<Vec<usize>> = None;
        for (path, a, b) in self.spans() {
            if let Some(last) = last {
                // Cells of one row are parted by a tab, as other programs do.
                let cell = |p: &[usize]| cut::table(&self.now.blocks, p);
                let beside = matches!((cell(&last), cell(&path)),
                    (Some((a, _, r, c)), Some((b, _, s, d))) if a == b && r == s && c != d
                );
                out.push(if beside { '\t' } else { '\n' });
            }
            let text = self.par(&path).map(Par::text).unwrap_or_default();
            out.extend(
                text.chars()
                    .skip(a)
                    .take(b - a)
                    .filter(|c| *c != '\u{FFFC}'),
            );
            last = Some(path);
        }
        out
    }

    pub fn go(&mut self, mut to: Pos, extend: bool) {
        let Some(par) = self.par(&to.path) else {
            return;
        };
        to.at = to.at.min(par.len());
        self.caret = to;
        if !extend {
            self.anchor = self.caret.clone();
        }
        self.pending = None;
        self.typing = None;
    }

    /// One place on or back. Without `extend` a selection ends at that side.
    pub fn sideways(&mut self, on: bool, word: bool, extend: bool) {
        if self.selected() && !extend && !word {
            let (a, b) = self.selection();
            return self.go(if on { b } else { a }, false);
        }
        let to = self.beside(&self.caret, on, word);
        self.go(to, extend);
    }

    fn beside(&self, from: &Pos, on: bool, word: bool) -> Pos {
        let par = self.par(&from.path);
        let len = par.map_or(0, Par::len);
        if on && from.at < len || !on && from.at > 0 {
            if !word {
                return Pos::new(&from.path, if on { from.at + 1 } else { from.at - 1 });
            }
            let text = par.map(Par::text).unwrap_or_default();
            return Pos::new(&from.path, next_word(&text, from.at, on));
        }
        let next = |i: usize| i.checked_add_signed(if on { 1 } else { -1 });
        if let [i] = from.path[..] {
            if par.is_none() {
                return from.clone();
            }
            let Some(j) = next(i).filter(|&j| j < self.now.blocks.len()) else {
                return from.clone();
            };
            if let Some(par) = self.par(&[j]) {
                return Pos::new(&[j], if on { 0 } else { par.len() });
            }
        }
        let paths = cut::paths(&self.now.blocks);
        let Some(i) = paths.iter().position(|p| *p == from.path) else {
            return from.clone();
        };
        match next(i).and_then(|i| paths.get(i)) {
            Some(path) => Pos::new(path, if on { 0 } else { self.len(path) }),
            None => from.clone(),
        }
    }

    pub fn edge(&mut self, end: bool, extend: bool) {
        let i = if end {
            self.now.blocks.len().saturating_sub(1)
        } else {
            0
        };
        if self.par(&[i]).is_some() {
            return self.go(Pos::new(&[i], if end { usize::MAX } else { 0 }), extend);
        }
        let paths = cut::paths(&self.now.blocks);
        let path = if end { paths.last() } else { paths.first() };
        if let Some(path) = path {
            let at = if end { self.len(path) } else { 0 };
            self.go(Pos::new(path, at), extend);
        }
    }

    pub fn select_all(&mut self) {
        self.edge(false, false);
        self.edge(true, true);
    }

    pub fn select_word(&mut self, at: Pos) {
        let text = self.par(&at.path).map(Par::text).unwrap_or_default();
        let chars: Vec<char> = text.chars().collect();
        let kind = |c: char| (c.is_alphanumeric(), wide(c));
        let own = chars
            .get(at.at)
            .or(at.at.checked_sub(1).and_then(|i| chars.get(i)));
        let Some(own) = own.map(|c| kind(*c)) else {
            return self.go(at, false);
        };
        let mut from = at.at.min(chars.len());
        let mut to = from;
        while from > 0 && kind(chars[from - 1]) == own {
            from -= 1;
        }
        while to < chars.len() && kind(chars[to]) == own {
            to += 1;
        }
        self.go(Pos::new(&at.path, from), false);
        self.go(Pos::new(&at.path, to), true);
    }

    pub fn select_par(&mut self, at: Pos) {
        self.go(Pos::new(&at.path, 0), false);
        self.go(Pos::new(&at.path, usize::MAX), true);
    }

    // ---- text ----

    /// Takes the selection out. The caller has made the step.
    fn take(&mut self) {
        let (a, b) = self.selection();
        if a == b {
            return;
        }
        let mut gone = Vec::new();
        let blocks = self.blocks_mut();
        let before = cut::par_mut(blocks, &a.path).map(|p| p.marks(a.at));
        cut::remove(blocks, (&a.path, a.at), (&b.path, b.at), &mut gone);
        let emptied = cut::emptied(&gone);
        let left = cut::orphans(gone);
        if let Some(par) = cut::par_mut(blocks, &a.path) {
            if !left.is_empty() {
                par.restore(a.at, left, &before.unwrap_or_default());
                par.hollow_all(&emptied);
            }
            par.tidy();
        }
        self.caret = a.clone();
        self.anchor = a;
    }

    pub fn insert(&mut self, text: &str) {
        self.insert_at(text, Instant::now());
    }

    fn insert_at(&mut self, text: &str, time: Instant) {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let mut lines = text.split('\n');
        let first = lines.next().unwrap_or_default();
        let goes_on = self.typing.take().is_some_and(|(at, last)| {
            at == self.caret && !self.selected() && time.duration_since(last) < PAUSE
        });
        if goes_on && self.pending.is_none() {
            self.changed();
        } else {
            self.step();
        }
        self.take();
        self.put(first);
        let mut one = true;
        for line in lines {
            one = false;
            self.part();
            self.put(line);
        }
        self.anchor = self.caret.clone();
        if one {
            self.typing = Some((self.caret.clone(), time));
        }
    }

    /// Text without line ends, where the caret is.
    fn put(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let pending = self.pending.take();
        let (path, at) = (self.caret.path.clone(), self.caret.at);
        let Some(par) = cut::par_mut(self.blocks_mut(), &path) else {
            return;
        };
        let (look, within) = par.typed(at);
        let look = pending.unwrap_or(look);
        let mut items = Vec::new();
        for (i, piece) in text.split('\t').enumerate() {
            let mut add = |what| {
                items.push(Item {
                    what,
                    look: look.clone(),
                    within: within.clone(),
                });
            };
            if i > 0 {
                add(What::Tab);
            }
            // As it is written it would be lost.
            let piece: String = piece.chars().filter(|c| !c.is_control()).collect();
            if !piece.is_empty() {
                add(What::Text(piece));
            }
        }
        let len: usize = items.iter().map(|i| i.what.len()).sum();
        let slot = par.slot(at);
        par.items.splice(slot..slot, items);
        par.tidy();
        self.caret.at += len;
    }

    /// Parts the paragraph at the caret, which goes into the new one.
    fn part(&mut self) {
        let (path, at) = (self.caret.path.clone(), self.caret.at);
        let styles = self.styles.clone();
        let blocks = self.blocks_mut();
        let Some(par) = cut::par_mut(blocks, &path) else {
            return;
        };
        let (look, _) = par.typed(at);
        let ends = at >= par.len();
        let slot = par.slot(at);
        let mut new = Par::new(par.props.clone());
        new.items = par.items.split_off(slot);
        if par.section().is_some() {
            // The section ends where it did.
            Rc::make_mut(&mut par.props).remove("w:sectPr");
        }
        let props = Rc::make_mut(&mut new.props);
        props.remove("w:pageBreakBefore");
        if ends {
            let style = props.val("w:pStyle");
            let style = style.and_then(|id| styles.get(&id));
            // After a heading comes text.
            let next = style.and_then(|s| Some((s, s.next.as_deref()?)));
            match next {
                Some((style, next)) if next != style.id => {
                    let section = props.find("w:sectPr").cloned();
                    *props = El::new("w:pPr");
                    if let Some(section) = section {
                        props.put(section, PAR);
                    }
                    if styles.default_par() != Some(next) {
                        props.put(El::new("w:pStyle").with("w:val", next), PAR);
                    }
                }
                _ => {
                    // What is typed in the empty paragraph looks like what was before it.
                    let mut mark = El::new("w:rPr");
                    mark.kids = look.kids.clone();
                    if mark.kids.is_empty() {
                        props.remove("w:rPr");
                    } else {
                        props.put(mark, PAR);
                    }
                }
            }
        }
        let last = path.len() - 1;
        if let Some(all) = cut::siblings(blocks, &path) {
            all.insert(path[last] + 1, Rc::new(Block::Par(new)));
        }
        self.caret.path[last] += 1;
        self.caret.at = 0;
        self.anchor = self.caret.clone();
    }

    pub fn enter(&mut self) {
        let empty = !self.selected() && self.len(&self.caret.path) == 0;
        if empty && self.here_list().is_some() {
            return self.set_list(None);
        }
        self.step();
        self.take();
        self.part();
    }

    pub fn line_break(&mut self) {
        self.step();
        self.object(What::Break(El::new("w:br")));
    }

    pub fn page_break(&mut self) {
        self.step();
        self.object(What::Break(El::new("w:br").with("w:type", "page")));
    }

    fn object(&mut self, what: What) {
        self.take();
        let (path, at) = (self.caret.path.clone(), self.caret.at);
        if let Some(par) = cut::par_mut(self.blocks_mut(), &path) {
            let (look, within) = par.typed(at);
            let slot = par.slot(at);
            par.items.insert(slot, Item { what, look, within });
            self.caret.at += 1;
        }
        self.anchor = self.caret.clone();
    }

    /// Backspace or Delete, of a character or a word.
    pub fn delete(&mut self, on: bool, word: bool) {
        if self.selected() {
            self.step();
            return self.take();
        }
        let from = self.caret.clone();
        let edge = if on {
            from.at >= self.len(&from.path)
        } else {
            from.at == 0
        };
        if !edge {
            let to = self.beside(&from, on, word);
            self.step();
            self.anchor = to;
            return self.take();
        }
        if !on && self.here_list().is_some() {
            return self.set_list(None);
        }
        // Only with a paragraph beside it: a table does not go by one key.
        let last = from.path.len() - 1;
        let i = from.path[last];
        let Some(first) = (if on { Some(i) } else { i.checked_sub(1) }) else {
            return;
        };
        let mut path = from.path.clone();
        path[last] = first;
        let other = {
            let mut next = path.clone();
            next[last] += 1;
            next
        };
        if self.par(&path).is_none() || self.par(&other).is_none() {
            // An empty paragraph beside a table can go.
            if self.len(&from.path) == 0 && self.par(&from.path).is_some() {
                self.drop_empty(on);
            }
            return;
        }
        let at = self.len(&path);
        self.step();
        if let Some(all) = cut::siblings(self.blocks_mut(), &path) {
            cut::join(all, first);
        }
        self.caret = Pos::new(&path, at);
        self.anchor = self.caret.clone();
    }

    fn drop_empty(&mut self, on: bool) {
        let from = self.caret.clone();
        let last = from.path.len() - 1;
        let i = from.path[last];
        let to = self.beside(&from, on, false);
        let marks = self
            .par(&from.path)
            .is_some_and(|p| !p.items.is_empty() || p.section().is_some());
        let Some(all) = cut::among(&self.now.blocks, &from.path) else {
            return;
        };
        // A cell and the document end with a paragraph, and two tables without one between them are one to Word.
        let table = |b: Option<&Rc<Block>>| matches!(b.map(|b| &**b), Some(Block::Table(_)));
        let before = i.checked_sub(1).and_then(|k| all.get(k));
        let needed = i + 1 >= all.len() || table(before) && table(all.get(i + 1));
        if needed || marks {
            return;
        }
        self.step();
        if let Some(all) = cut::siblings(self.blocks_mut(), &from.path) {
            all.remove(i);
        }
        let mut to = to;
        if on && to.path.len() > last && to.path[..last] == from.path[..last] {
            to.path[last] -= 1;
        }
        self.caret = to;
        self.anchor = self.caret.clone();
    }

    // ---- copying ----

    pub fn copy(&self) -> Option<Clip> {
        if !self.selected() {
            return None;
        }
        let (a, b) = self.selection();
        Some(Clip {
            text: self.selected_text(),
            blocks: cut::slice(&self.now.blocks, (&a.path, a.at), (&b.path, b.at)),
            of: self.id(),
            parts: self.now.parts.clone(),
            lists: self.lists.clone(),
        })
    }

    /// What was copied, ready to be in the document a second time: links and drawings of its own, and what they lead to
    /// put back if that was undone in the meantime.
    fn again(&mut self, clip: &Clip) -> Blocks {
        let mut blocks = clip.blocks.clone();
        let mut items = Vec::new();
        blocks.iter().for_each(|b| cut::pieces(b, &mut items));
        let picture = |i: &Item| match &i.what {
            What::Object(o) => o.picture.as_ref().map(|p| (p.rel.clone(), true)),
            _ => None,
        };
        let link = |i: &Item| {
            i.within.iter().find_map(|w| match &w.kind {
                Within::Link { rel, .. } => Some((rel.clone()?, false)),
                _ => None,
            })
        };
        let used = items.iter().flat_map(|i| [picture(i), link(i)]).flatten();
        let other = !Rc::ptr_eq(&clip.parts, &self.now.parts);
        // None is for what cannot be had any more.
        let mut moved: HashMap<String, Option<String>> = HashMap::new();
        for (rel, picture) in used.filter(|_| other) {
            if moved.contains_key(&rel) {
                continue;
            }
            let lead = |parts: &Parts| {
                let to = pack::target(&self.pack, parts, &rel)?;
                let bytes = picture
                    .then(|| pack::inside(&self.pack, parts, &rel))
                    .flatten()
                    .and_then(|part| pack::bytes(&self.pack, parts, &part));
                Some((to, bytes))
            };
            let (old, new) = (lead(&clip.parts), lead(&self.now.parts));
            let to = if old == new {
                old.map(|_| rel.clone())
            } else {
                old.and_then(|(to, bytes)| match bytes {
                    Some(bytes) => {
                        let end = to.rsplit('.').next()?.to_owned();
                        self.parts(|_| {}, |now| now.picture(&bytes, &end))
                    }
                    None => {
                        let kind = if picture { "image" } else { "hyperlink" };
                        self.parts(|_| {}, |now| now.relate(kind, &to, true))
                    }
                })
            };
            moved.insert(rel, to);
        }
        let drawn = |i: &Item| matches!(&i.what, What::Object(o) if o.xml.contains("docPr"));
        let mut free = if items.iter().any(drawn) {
            self.free_ids()
        } else {
            Ids::default()
        };
        let mut wraps: HashMap<*const Wrap, Option<Rc<Wrap>>> = HashMap::new();
        let (styles, lists) = (self.styles.clone(), self.lists.clone());
        cut::each_par(&mut blocks, &mut |par| {
            if other {
                let list = par.props.find("w:numPr").and_then(|n| n.find("w:numId"));
                let list = list.and_then(|n| n.number("w:val")).filter(|n| *n != 0);
                let lost = |id: i32| {
                    lists.level((id, 0)).is_none() || lists.bullet(id) != clip.lists.bullet(id)
                };
                let style = par.props.val("w:pStyle");
                let (list, style) = (
                    list.is_some_and(lost),
                    style.is_some_and(|s| styles.get(&s).is_none()),
                );
                let names = [(list, "w:numPr"), (style, "w:pStyle")];
                for (_, name) in names.iter().filter(|n| n.0) {
                    Rc::make_mut(&mut par.props).remove(name);
                }
            }
            par.items.retain_mut(|item| {
                let new = |wrap: &Rc<Wrap>| {
                    let mut new = (**wrap).clone();
                    if let Within::Link { rel: Some(rel), .. } = &mut new.kind {
                        if let Some(to) = moved.get(rel) {
                            let to = to.clone()?;
                            let mut el = xml::element(&(new.open + &new.close), 0)?.0;
                            el.set("r:id", &to);
                            (new.open, *rel) = (String::new(), to);
                            el.open(&mut new.open, false);
                        }
                    }
                    Some(Rc::new(new))
                };
                item.within = std::mem::take(&mut item.within)
                    .iter()
                    .filter_map(|w| {
                        let own = wraps.entry(Rc::as_ptr(w)).or_insert_with(|| new(w));
                        own.clone()
                    })
                    .collect();
                let What::Object(object) = &mut item.what else {
                    return true;
                };
                let rel = object.picture.as_ref().map(|p| &p.rel);
                let rel = rel.and_then(|r| Some((r.clone(), moved.get(r)?.clone())));
                if matches!(rel, Some((_, None))) {
                    return false;
                }
                let rel = rel.and_then(|(old, new)| Some((old, new?)));
                if rel.is_none() && !object.xml.contains("docPr") {
                    return true;
                }
                if let Some((mut el, _)) = xml::element(&object.xml, 0) {
                    renumber(&mut el, &mut free, rel.as_ref());
                    let mut new = (**object).clone();
                    new.xml = el.xml();
                    if let (Some(picture), Some((_, to))) = (&mut new.picture, rel) {
                        picture.rel = to;
                    }
                    *object = Rc::new(new);
                }
                true
            });
        });
        blocks
    }

    /// Which document this is, while the program runs.
    fn id(&self) -> u64 {
        Rc::as_ptr(&self.tree.head) as *const u8 as u64
    }

    pub fn paste(&mut self, clip: &Clip) {
        if clip.of != self.id() || clip.blocks.is_empty() {
            return self.insert(&clip.text);
        }
        self.step();
        self.take();
        let (path, at) = (self.caret.path.clone(), self.caret.at);
        let blocks = self.again(clip);
        if let [one] = &blocks[..] {
            if let Block::Par(new) = &**one {
                if let Some(par) = cut::par_mut(self.blocks_mut(), &path) {
                    // It is within what is on both sides, and there is no link in a link.
                    let (_, around) = par.typed(at);
                    let linked = around.iter().any(|w| matches!(w.kind, Within::Link { .. }));
                    let items = new.items.iter().cloned().map(|mut item| {
                        let own = item.within.drain(..).filter(|_| !linked);
                        item.within = around.iter().cloned().chain(own).collect();
                        item
                    });
                    let slot = par.slot(at);
                    par.items.splice(slot..slot, items.collect::<Vec<_>>());
                    par.tidy();
                }
                self.caret.at += new.len();
                self.anchor = self.caret.clone();
                return;
            }
        }
        self.part();
        let last = path.len() - 1;
        let first = path[last] + 1;
        let Some(all) = cut::siblings(self.blocks_mut(), &path) else {
            return;
        };
        let end = first + blocks.len();
        all.splice(first..first, blocks);
        // The last goes together with what was after the caret, the first with what was before it.
        let len = match &*all[end - 1] {
            Block::Par(par) => Some(par.len()),
            _ => None,
        };
        let mut caret = Pos::new(&path, 0);
        match len {
            Some(len) => {
                cut::join(all, end - 1);
                caret.path[last] = end - 1;
                caret.at = len;
            }
            None => caret.path[last] = end,
        }
        if matches!(&*all[first], Block::Par(_)) {
            cut::join(all, first - 1);
            caret.path[last] -= 1;
        }
        self.caret = caret;
        self.anchor = self.caret.clone();
    }

    // ---- looks ----

    /// Changes the properties of the runs that are selected, or of what is typed next.
    pub fn format(&mut self, change: impl Fn(&mut El)) {
        if !self.selected() {
            let (path, at) = (self.caret.path.clone(), self.caret.at);
            let Some(mut par) = self.par(&path).cloned() else {
                return;
            };
            let look = self.pending.take().unwrap_or_else(|| par.typed(at).0);
            let mut look = (*look).clone();
            change(&mut look);
            if par.len() == 0 {
                // It stays with the paragraph when nothing is typed.
                self.step();
                if let Some(par) = cut::par_mut(self.blocks_mut(), &path) {
                    mark(par, &change);
                }
            }
            self.pending = Some(Rc::new(look));
            return;
        }
        self.step();
        for (path, a, b) in self.spans() {
            let Some(par) = cut::par_mut(self.blocks_mut(), &path) else {
                continue;
            };
            if a == 0 && b >= par.len() {
                mark(par, &change);
            }
            wear(par, a, b, &change);
        }
    }

    /// Turns a property on, or off when all that is selected has it.
    fn toggle(&mut self, name: &'static str, complex: &'static str, on: fn(&Look) -> bool) {
        let all = self.looks().iter().all(on);
        self.format(|e| {
            for name in [name, complex] {
                if !name.is_empty() {
                    let new = El::new(name);
                    e.put(if all { new.with("w:val", "0") } else { new }, RUN);
                }
            }
        });
    }

    pub fn bold(&mut self) {
        self.toggle("w:b", "w:bCs", |l| l.bold);
    }

    pub fn italic(&mut self) {
        self.toggle("w:i", "w:iCs", |l| l.italic);
    }

    pub fn strike(&mut self) {
        self.toggle("w:strike", "", |l| l.strike);
    }

    pub fn underline(&mut self) {
        let all = self.looks().iter().all(|l| l.underline);
        let kind = if all { "none" } else { "single" };
        self.format(|e| e.put(El::new("w:u").with("w:val", kind), RUN));
    }

    pub fn shift(&mut self, up: bool) {
        let own = if up { 1 } else { -1 };
        let all = self.looks().iter().all(|l| l.shift == own);
        let kind = match (all, up) {
            (true, _) => "baseline",
            (_, true) => "superscript",
            _ => "subscript",
        };
        self.format(|e| e.put(El::new("w:vertAlign").with("w:val", kind), RUN));
    }

    pub fn font(&mut self, name: &str) {
        // A Chinese font has Latin letters as well; a Latin one has no Chinese.
        let chinese = name.chars().any(wide) || latin_name_of_chinese(name);
        self.format(|e| {
            let mut fonts = e.find("w:rFonts").cloned().unwrap_or(El::new("w:rFonts"));
            let mut set = |plain: &str, theme: &str| {
                fonts.unset(theme);
                fonts.set(plain, name);
            };
            set("w:ascii", "w:asciiTheme");
            set("w:hAnsi", "w:hAnsiTheme");
            if chinese {
                set("w:eastAsia", "w:eastAsiaTheme");
                fonts.unset("w:hint");
            }
            e.put(fonts, RUN);
        });
    }

    pub fn size(&mut self, half: u32) {
        let half = half.clamp(2, 3276).to_string();
        self.format(|e| {
            e.put(El::new("w:sz").with("w:val", &half), RUN);
            e.put(El::new("w:szCs").with("w:val", &half), RUN);
        });
    }

    pub fn color(&mut self, color: Option<u32>) {
        let value = color.map_or("auto".into(), |c| format!("{c:06X}"));
        self.format(|e| e.put(El::new("w:color").with("w:val", &value), RUN));
    }

    pub fn highlight(&mut self, name: Option<&str>) {
        let name = name.unwrap_or("none");
        self.format(|e| e.put(El::new("w:highlight").with("w:val", name), RUN));
    }

    pub fn plain(&mut self) {
        self.format(|e| e.kids.clear());
    }

    /// The look of each stretch that is selected, or of what would be typed.
    fn looks(&self) -> Vec<Look> {
        if !self.selected() {
            return vec![self.look_here()];
        }
        let mut out = Vec::new();
        for (path, a, b) in self.spans() {
            let Some(par) = self.par(&path) else { continue };
            let base = self.styles.base(&par.props, &[]);
            let mut at = 0;
            for item in &par.items {
                let len = item.what.len();
                if len > 0 && at < b && at + len > a {
                    out.push(self.styles.look(&base, &item.look));
                }
                at += len;
            }
        }
        if out.is_empty() {
            out.push(self.look_here());
        }
        out
    }

    /// The properties and the look of what would be typed at the caret.
    pub fn typed_look(&self) -> (Rc<El>, Look) {
        let Some(mut par) = self.par(&self.caret.path).cloned() else {
            return Default::default();
        };
        let base = self.styles.base(&par.props, &[]);
        let run = match &self.pending {
            Some(run) => run.clone(),
            None => par.typed(self.selection().0.at).0,
        };
        let look = self.styles.look(&base, &run);
        (run, look)
    }

    fn look_here(&self) -> Look {
        self.typed_look().1
    }

    fn here_list(&self) -> Option<(i32, usize)> {
        let par = self.par(&self.caret.path)?;
        self.styles.set(&par.props, &[], &self.lists).list
    }

    pub fn here(&self) -> Here {
        let Some(par) = self.par(&self.caret.path) else {
            return Here::default();
        };
        let set = self.styles.set(&par.props, &[], &self.lists);
        let looks = self.looks();
        let mut look = looks[0].clone();
        // A button is on when all that is selected has it.
        look.bold = looks.iter().all(|l| l.bold);
        look.italic = looks.iter().all(|l| l.italic);
        look.underline = looks.iter().all(|l| l.underline);
        look.strike = looks.iter().all(|l| l.strike);
        let style = set.style.as_deref().and_then(|id| self.styles.get(id));
        Here {
            style: style.map_or(tr!("正文", "Normal").into(), |s| style_name(&s.name)),
            list: set.list.map(|l| self.lists.bullet(l.0)),
            table: cut::table(&self.now.blocks, &self.caret.path).is_some(),
            link: self.link().map(|l| l.1),
            look,
            set,
        }
    }

    // ---- paragraphs ----

    fn layout(&mut self, change: impl Fn(&mut El)) {
        self.step();
        self.layout_on(change);
    }

    fn layout_on(&mut self, change: impl Fn(&mut El)) {
        for (path, ..) in self.spans() {
            if let Some(par) = cut::par_mut(self.blocks_mut(), &path) {
                change(Rc::make_mut(&mut par.props));
            }
        }
    }

    pub fn align(&mut self, align: Align) {
        let value = match align {
            Align::Left => "left",
            Align::Center => "center",
            Align::Right => "right",
            Align::Justify => "both",
        };
        self.layout(|e| e.put(El::new("w:jc").with("w:val", value), PAR));
    }

    /// The space between lines, in 240ths of one.
    pub fn spacing(&mut self, line: i32) {
        self.layout(|e| {
            let mut new = e.find("w:spacing").cloned().unwrap_or(El::new("w:spacing"));
            new.set("w:line", &line.to_string());
            new.set("w:lineRule", "auto");
            e.put(new, PAR);
        });
    }

    /// Two characters before the first line, as Chinese text has them, or none.
    pub fn first_line(&mut self) {
        let on = !self.here().set.first_chars.is_positive();
        self.layout(|e| {
            let mut new = e.find("w:ind").cloned().unwrap_or(El::new("w:ind"));
            for name in ["w:hanging", "w:hangingChars"] {
                new.unset(name);
            }
            new.set("w:firstLineChars", if on { "200" } else { "0" });
            new.set("w:firstLine", if on { "420" } else { "0" });
            e.put(new, PAR);
        });
    }

    /// Moves paragraphs in or out: in a list by a level, else by two characters.
    pub fn indent(&mut self, on: bool) {
        self.step();
        let (styles, lists) = (self.styles.clone(), self.lists.clone());
        for (path, ..) in self.spans() {
            let Some(par) = cut::par_mut(self.blocks_mut(), &path) else {
                continue;
            };
            let set = styles.set(&par.props, &[], &lists);
            let props = Rc::make_mut(&mut par.props);
            if let Some((id, level)) = set.list {
                let level = if on {
                    (level + 1).min(8)
                } else {
                    level.saturating_sub(1)
                };
                props.put(num(id, level), PAR);
                continue;
            }
            let mut new = props.find("w:ind").cloned().unwrap_or(El::new("w:ind"));
            let left = set.left.max(set.left_chars * 21 / 10) + if on { 420 } else { -420 };
            for name in ["w:leftChars", "w:start", "w:startChars"] {
                new.unset(name);
            }
            new.set("w:left", &left.max(0).to_string());
            props.put(new, PAR);
        }
    }

    pub fn in_list(&self) -> bool {
        self.here_list().is_some()
    }

    pub fn heading(&mut self, heading: Heading) {
        let name = match heading {
            Heading::Text => "Normal".into(),
            Heading::Title => "Title".into(),
            Heading::Level(n) => format!("heading {n}"),
        };
        let id = match self.styles.named(&name).map(|s| s.id.clone()) {
            Some(id) => id,
            None if heading == Heading::Text => String::new(),
            None => {
                let Some(id) = self.add_style(&name) else {
                    return;
                };
                self.wear_style(&id);
                return;
            }
        };
        self.style(&id);
    }

    /// Adds one of the styles a new document has to one that lacks it.
    fn add_style(&mut self, name: &str) -> Option<String> {
        let new = include_str!("new/styles.xml");
        let all = xml::root(new)?;
        let mut style = all
            .els()
            .find(|e| e.val("w:name").as_deref() == Some(name))?
            .clone();
        let mut id = style.attr("w:styleId")?;
        while self.styles.get(&id).is_some() {
            id.push('1');
        }
        style.set("w:styleId", &id);
        match self.styles.default_par() {
            Some(normal) => {
                style.put(El::new("w:basedOn").with("w:val", normal), &[]);
                style.put(El::new("w:next").with("w:val", normal), &[]);
            }
            None => {
                style.remove("w:basedOn");
                style.remove("w:next");
            }
        }
        let empty =
            "<w:styles xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"/>";
        let mime = "application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml";
        self.parts(Self::step, |now| {
            let part = now.need("styles", mime, empty)?;
            now.edit(&part, empty, |root| root.kids.push(Node::El(style)))
        })?;
        Some(id)
    }

    /// Gives the paragraphs a style. No name is the one paragraphs have without any.
    pub fn style(&mut self, id: &str) {
        self.step();
        self.wear_style(id);
    }

    fn wear_style(&mut self, id: &str) {
        let default = self.styles.default_par() == Some(id) || id.is_empty();
        for (path, ..) in self.spans() {
            let Some(par) = cut::par_mut(self.blocks_mut(), &path) else {
                continue;
            };
            let props = Rc::make_mut(&mut par.props);
            if default {
                props.remove("w:pStyle");
            } else {
                props.put(El::new("w:pStyle").with("w:val", id), PAR);
            }
            // Many files set the font and size of every word, and the style would not show.
            let len = par.len();
            let bare = |e: &mut El| {
                for name in ["w:rFonts", "w:sz", "w:szCs", "w:b", "w:bCs", "w:color"] {
                    e.remove(name);
                }
            };
            mark(par, &bare);
            wear(par, 0, len, &bare);
        }
        self.pending = None;
    }

    /// Makes the paragraphs a list with dots or numbers, or no list.
    pub fn set_list(&mut self, bullets: Option<bool>) {
        let same = bullets.is_some() && self.here().list == bullets;
        let Some(bullets) = bullets.filter(|_| !same) else {
            self.step();
            let (styles, lists) = (self.styles.clone(), self.lists.clone());
            return self.layout_on(|e| {
                e.remove("w:numPr");
                // The indent was the list's.
                e.remove("w:ind");
                if styles.set(e, &[], &lists).list.is_some() {
                    e.put(num(0, 0), PAR);
                }
            });
        };
        if let Some(id) = self.start_list(bullets, Self::step) {
            self.apply_list(id);
        }
    }

    fn apply_list(&mut self, id: i32) {
        self.layout_on(|e| {
            e.put(num(id, 0), PAR);
            e.remove("w:ind");
        });
    }

    /// The list of the same kind the paragraph before is in, to go on with.
    fn near(&self, bullets: bool) -> Option<i32> {
        let (first, _) = self.selection();
        let paths = cut::paths(&self.now.blocks);
        let i = paths.iter().position(|p| *p == first.path)?;
        let of = |path: &Vec<usize>| {
            let par = self.par(path)?;
            let list = self.styles.set(&par.props, &[], &self.lists).list?;
            (self.lists.bullet(list.0) == bullets).then_some(list.0)
        };
        let before = i.checked_sub(1).and_then(|i| of(&paths[i]));
        before.or_else(|| {
            // Dots are all the same.
            let mut all = paths.iter().filter(|_| bullets);
            all.find_map(of)
        })
    }

    fn start_list(&mut self, bullets: bool, before: impl FnOnce(&mut Self)) -> Option<i32> {
        if let Some(id) = self.near(bullets) {
            before(self);
            return Some(id);
        }
        let (kind, id) = self.lists.free();
        let mut new = El::new("w:abstractNum").with("w:abstractNumId", &kind.to_string());
        new.kids.push(Node::El(
            El::new("w:multiLevelType").with("w:val", "hybridMultilevel"),
        ));
        for level in 0..9usize {
            let (format, text) = if bullets {
                ("bullet", ["•", "◦", "▪"][level % 3].to_owned())
            } else {
                let format = ["decimal", "lowerLetter", "lowerRoman"][level % 3];
                (format, format!("%{}.", level + 1))
            };
            let ind = El::new("w:ind")
                .with("w:left", &(420 * (level + 1)).to_string())
                .with("w:hanging", "420");
            new.kids.push(Node::El(
                El::new("w:lvl")
                    .with("w:ilvl", &level.to_string())
                    .child(El::new("w:start").with("w:val", "1"))
                    .child(El::new("w:numFmt").with("w:val", format))
                    .child(El::new("w:lvlText").with("w:val", &text))
                    .child(El::new("w:lvlJc").with("w:val", "left"))
                    .child(El::new("w:pPr").child(ind)),
            ));
        }
        let list = El::new("w:num").with("w:numId", &id.to_string());
        let list = list.child(El::new("w:abstractNumId").with("w:val", &kind.to_string()));
        let empty = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:numbering xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"/>";
        let mime = "application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml";
        self.parts(before, |now| {
            let part = now.need("numbering", mime, empty)?;
            now.edit(&part, empty, |root| {
                // All kinds of lists come before all lists.
                let is = |k: &Node| matches!(k, Node::El(e) if e.name == "w:num");
                let at = root.kids.iter().position(is).unwrap_or(root.kids.len());
                root.kids.insert(at, Node::El(new));
                let end = |k: &Node| matches!(k, Node::El(e) if e.name == "w:numIdMacAtCleanup");
                let at = root.kids.iter().position(end).unwrap_or(root.kids.len());
                root.kids.insert(at, Node::El(list));
            })
        })?;
        Some(id)
    }

    /// `- ` or `1. ` at the beginning of a paragraph makes it a list. True when it did.
    pub fn begin_list(&mut self) -> bool {
        if self.selected() || self.here_list().is_some() {
            return false;
        }
        let text = self
            .par(&self.caret.path)
            .map(Par::text)
            .unwrap_or_default();
        // One language: what may be typed in front of a list.
        let bullets = match &text.chars().take(self.caret.at).collect::<String>()[..] {
            "-" | "*" | "•" => true,
            "1." | "1、" => false,
            _ => return false,
        };
        // Undo gives back what was typed.
        let Some(id) = self.start_list(bullets, |editor| {
            editor.insert(" ");
            editor.step();
        }) else {
            return false;
        };
        self.anchor.at = 0;
        self.take();
        self.apply_list(id);
        true
    }

    // ---- links and pictures ----

    /// The link around the caret: from where to where, and its address.
    pub fn link(&self) -> Option<((usize, usize), String)> {
        let par = self.par(&self.caret.path)?;
        let at = self.selection().0.at;
        // Each link with where it begins and ends. With something else between them two are two.
        let mut all: Vec<(Option<&Rc<Wrap>>, usize, usize)> = Vec::new();
        let mut seen = 0;
        for item in par.items.iter().filter(|i| i.what.len() > 0) {
            let mut around = item.within.iter();
            let link = around.find(|w| matches!(w.kind, Within::Link { .. }));
            let end = seen + item.what.len();
            match all.last_mut() {
                Some(last) if last.0.map(Rc::as_ptr) == link.map(Rc::as_ptr) => last.2 = end,
                _ => all.push((link, seen, end)),
            }
            seen = end;
        }
        let mut links = all.into_iter().filter_map(|(l, a, b)| Some((l?, a, b)));
        let (wrap, from, b) = links.find(|(_, a, b)| (*a..=*b).contains(&at))?;
        let Within::Link { rel, anchor } = &wrap.kind else {
            return None;
        };
        let to = rel
            .as_ref()
            .and_then(|r| pack::target(&self.pack, &self.now.parts, r));
        let to = to.or_else(|| anchor.as_ref().map(|a| format!("#{a}")));
        Some(((from, b), to.unwrap_or_default()))
    }

    /// Whether a link is in what is selected of one paragraph.
    fn has_link(&self) -> bool {
        let (a, b) = self.selection();
        let Some(par) = self.par(&a.path) else {
            return false;
        };
        let mut seen = 0;
        par.items.iter().any(|item| {
            let from = seen;
            seen += item.what.len();
            let is_in = from < b.at && seen > a.at;
            is_in
                && item
                    .within
                    .iter()
                    .any(|w| matches!(w.kind, Within::Link { .. }))
        })
    }

    /// Makes the selection a link, or puts the address in as one. No address takes the link away.
    pub fn set_link(&mut self, to: &str) -> bool {
        let to = to.trim();
        let known = ["http://", "https://", "mailto:", "ftp://", "file:"];
        let is = |k: &&str| to.get(..k.len()).is_some_and(|t| t.eq_ignore_ascii_case(k));
        let to = if to.is_empty() || known.iter().any(is) {
            to.to_owned()
        } else if to.contains('@') && !to.contains('/') {
            format!("mailto:{to}")
        } else if to.contains('.') && !to.contains(char::is_whitespace) {
            format!("https://{to}")
        } else {
            return false;
        };
        if self.selection().0.path != self.selection().1.path {
            return false;
        }
        let old = self.link();
        if to.is_empty() && old.is_none() && !self.has_link() {
            return true;
        }
        let rel = if to.is_empty() {
            self.step();
            None
        } else {
            let Some(rel) = self.parts(Self::step, |now| now.relate("hyperlink", &to, true)) else {
                return false;
            };
            Some(rel)
        };
        if !self.selected() {
            match old {
                Some(((a, b), _)) => {
                    self.anchor.at = a;
                    self.caret.at = b;
                }
                None => {
                    let at = self.caret.at;
                    self.put(&to);
                    self.anchor.at = at;
                }
            }
        }
        let mut wrap = None;
        if let Some(rel) = rel {
            let el = El::new("w:hyperlink").with("r:id", &rel).with(
                "xmlns:r",
                "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
            );
            let mut open = String::new();
            el.open(&mut open, false);
            wrap = Some(Rc::new(Wrap {
                open,
                close: "</w:hyperlink>".into(),
                kind: Within::Link {
                    rel: Some(rel),
                    anchor: None,
                },
            }));
        }
        let (a, b) = self.selection();
        if let Some(par) = cut::par_mut(self.blocks_mut(), &a.path) {
            let from = par.split(a.at);
            let end = par.split(b.at);
            for item in &mut par.items[from..end] {
                let before = item.within.len();
                item.within
                    .retain(|w| !matches!(w.kind, Within::Link { .. }));
                if wrap.is_none() && item.within.len() == before {
                    // It was in no link, so its colour is its own.
                    continue;
                }
                let mut look = (*item.look).clone();
                match &wrap {
                    Some(wrap) => {
                        item.within.insert(0, wrap.clone());
                        look.put(El::new("w:color").with("w:val", "0563C1"), RUN);
                        look.put(El::new("w:u").with("w:val", "single"), RUN);
                    }
                    None => {
                        look.remove("w:color");
                        look.remove("w:u");
                        if look.val("w:rStyle").is_some_and(|s| s.contains("yperlink")) {
                            look.remove("w:rStyle");
                        }
                    }
                }
                item.look = Rc::new(look);
            }
            par.tidy();
        }
        self.anchor = self.caret.clone();
        true
    }

    /// Puts a picture in: `end` is the kind of its file, and the size is in EMU.
    pub fn picture(&mut self, bytes: &[u8], end: &str, size: (i64, i64)) -> bool {
        let Some(rel) = self.parts(Self::step, |now| now.picture(bytes, end)) else {
            return false;
        };
        let id = self.free_ids().take();
        let what = What::Object(Rc::new(Object {
            xml: drawing(&rel, id, size),
            run: true,
            label: Text::new("图片", "Image").into(),
            picture: Some(Picture { rel, size }),
        }));
        self.object(what);
        true
    }

    /// The numbers for drawings that no other one has.
    fn free_ids(&self) -> Ids {
        let mut used = HashSet::new();
        let mut text = String::new();
        self.now.blocks.iter().for_each(|b| b.write(&mut text));
        for (at, _) in text.match_indices("docPr ") {
            let tag = &text[at..text[at..].find('>').map_or(text.len(), |e| at + e)];
            let id = tag.split(" id=\"").nth(1).and_then(|r| r.split('"').next());
            used.extend(id.and_then(|i| i.parse::<u32>().ok()));
        }
        let last = used.iter().max().copied().unwrap_or(0);
        Ids { used, last }
    }

    /// The picture at a place, to show it as selected.
    pub fn picture_at(&self, pos: &Pos) -> Option<Picture> {
        let mut seen = 0;
        for item in &self.par(&pos.path)?.items {
            if let (What::Object(o), true) = (&item.what, seen == pos.at) {
                return o.picture.clone();
            }
            seen += item.what.len();
        }
        None
    }

    /// Makes the picture at a place another size.
    pub fn resize(&mut self, pos: &Pos, size: (i64, i64)) {
        if self.picture_at(pos).is_none() {
            return;
        }
        self.step();
        let Some(par) = cut::par_mut(self.blocks_mut(), &pos.path) else {
            return;
        };
        let i = par.split(pos.at);
        let Some(What::Object(object)) = par.items.get_mut(i).map(|i| &mut i.what) else {
            return;
        };
        let Some((mut el, _)) = xml::element(&object.xml, 0) else {
            return;
        };
        scale(&mut el, size);
        let mut new = (**object).clone();
        new.xml = el.xml();
        if let Some(picture) = &mut new.picture {
            picture.size = size;
        }
        *object = Rc::new(new);
    }

    // ---- tables ----

    pub fn insert_table(&mut self, rows: usize, columns: usize, width: i32) {
        if rows == 0 || columns == 0 {
            return;
        }
        self.step();
        self.take();
        let each = width / columns as i32;
        let line = |name: &str| {
            El::new(name)
                .with("w:val", "single")
                .with("w:sz", "4")
                .with("w:space", "0")
                .with("w:color", "auto")
        };
        let mut borders = El::new("w:tblBorders");
        for side in ["top", "left", "bottom", "right", "insideH", "insideV"] {
            borders = borders.child(line(&format!("w:{side}")));
        }
        let of = |name: &str, w: i32| {
            El::new(name)
                .with("w:w", &w.to_string())
                .with("w:type", "dxa")
        };
        let margins = El::new("w:tblCellMar")
            .child(of("w:left", 108))
            .child(of("w:right", 108));
        let props = El::new("w:tblPr")
            .child(of("w:tblW", each * columns as i32))
            .child(borders)
            .child(El::new("w:tblLayout").with("w:type", "fixed"))
            .child(margins);
        let mut grid = El::new("w:tblGrid");
        for _ in 0..columns {
            grid = grid.child(El::new("w:gridCol").with("w:w", &each.to_string()));
        }
        let cell = Rc::new(Cell {
            props: Rc::new(El::new("w:tcPr").child(of("w:tcW", each))),
            blocks: vec![Rc::new(Block::Par(Par::new(Rc::new(
                El::new("w:pPr").child(El::new("w:spacing").with("w:after", "0")),
            ))))],
            ..Default::default()
        });
        let row = Rc::new(Row {
            cells: vec![cell; columns],
            ..Default::default()
        });
        let table = Table {
            props: Rc::new(props),
            grid: Rc::new(grid),
            rows: vec![row; rows],
            ..Default::default()
        };
        // In an empty paragraph it stands before it, else after the words.
        let path = self.caret.path.clone();
        let last = path.len() - 1;
        let empty = self.len(&path) == 0;
        if !empty {
            self.part();
        }
        let at = self.caret.path[last];
        if let Some(all) = cut::siblings(self.blocks_mut(), &path) {
            all.insert(at, Rc::new(Block::Table(table)));
        }
        self.caret.path.extend([0, 0, 0]);
        self.caret.at = 0;
        self.anchor = self.caret.clone();
    }

    /// To the next or the last cell. After the last one comes a new row.
    pub fn next_cell(&mut self, on: bool) {
        let Some((at, table, r, c)) = cut::table(&self.now.blocks, &self.caret.path) else {
            return;
        };
        let (mut r, mut c) = (r, c);
        loop {
            (r, c) = match on {
                true if c + 1 < table.rows[r].cells.len() => (r, c + 1),
                true if r + 1 < table.rows.len() => (r + 1, 0),
                true => return self.insert_line(Line::Below, true),
                false if c > 0 => (r, c - 1),
                false if r > 0 => (r - 1, table.rows[r - 1].cells.len() - 1),
                false => return,
            };
            if r == 0 || merge(&table.rows[r].cells[c]) != Merge::On {
                break;
            }
        }
        let paths = cut::paths(&table.rows[r].cells[c].blocks);
        if let (Some(first), Some(last)) = (paths.first(), paths.last()) {
            let pos = |path: &[usize], offset| Pos {
                path: [at.as_slice(), &[r, c], path].concat(),
                at: offset,
            };
            self.go(pos(first, 0), false);
            self.go(pos(last, usize::MAX), true);
        }
    }

    /// To a cell, or to the one it is of where cells are one.
    fn go_cell(&mut self, table: &[usize], r: usize, c: usize) {
        let inside = [table, &[r, c, usize::MAX]].concat();
        let seen = cut::table(&self.now.blocks, &inside).and_then(|(_, table, r, c)| {
            let place = grid(table);
            let on = |r: usize, c: usize| merge(&table.rows[r].cells[c]) == Merge::On;
            let first = place[r][c].0;
            let same = |r: usize| Some((r, place[r].iter().position(|p| p.0 == first)?));
            let above = (0..=r).rev().map_while(same).find(|(r, c)| !on(*r, *c));
            let beside = (0..place[r].len()).filter(|c| !on(r, *c));
            above.or_else(|| Some((r, beside.min_by_key(|k| k.abs_diff(c))?)))
        });
        let (r, c) = seen.unwrap_or((r, c));
        let cell = [table, &[r, c]].concat();
        let paths = cut::paths(&self.now.blocks);
        if let Some(first) = paths.into_iter().find(|p| p.starts_with(&cell)) {
            self.go(Pos::new(&first, 0), false);
        }
    }

    pub fn add_line(&mut self, line: Line) {
        self.insert_line(line, false);
    }

    fn insert_line(&mut self, line: Line, append: bool) {
        let Some((at, table, r, c)) = cut::table(&self.now.blocks, &self.caret.path) else {
            return;
        };
        // The last visible cell may be above one or more entirely merged rows.
        let (r, c) = if append {
            (table.rows.len() - 1, 0)
        } else {
            (r, c)
        };
        let place = grid(table);
        let (first, span) = place[r][c];
        self.step();
        let Some(table) = cut::table_mut(self.blocks_mut(), &at) else {
            return;
        };
        let to = match line {
            Line::Above | Line::Below => {
                let to = if line == Line::Below { r + 1 } else { r };
                let next = table.rows.get(to).cloned();
                let mut row = (*table.rows[r]).clone();
                row.src = None;
                row.lead.clear();
                row.tail.clear();
                row.attrs.clear();
                for props in &mut row.props {
                    // A heading is on the first row only.
                    props.remove("w:tblHeader");
                }
                for (c, cell) in row.cells.iter_mut().enumerate() {
                    // Between two cells that are one the new one is of it as well.
                    let below = next.as_ref().zip(place.get(to)).and_then(|(row, at)| {
                        let k = at.iter().position(|p| p.0 == place[r][c].0)?;
                        row.cells.get(k)
                    });
                    let on = below.is_some_and(|b| merge(b) == Merge::On);
                    *cell = Rc::new(blank(cell, on));
                }
                let is_on = |c: &usize| merge(&row.cells[*c]) == Merge::On;
                // One that is of the cell above is not seen.
                let seen = (0..row.cells.len())
                    .filter(|c| !is_on(c))
                    .min_by_key(|n| n.abs_diff(c));
                table.rows.insert(to, Rc::new(row));
                match seen {
                    Some(c) => (to, c),
                    // The cell all of the row goes on with.
                    None => {
                        let begins = |r: &usize| {
                            let k = place[*r].iter().position(|p| p.0 == first)?;
                            (merge(&table.rows[*r].cells[k]) == Merge::Begins).then_some((*r, k))
                        };
                        (0..to).rev().find_map(|r| begins(&r)).unwrap_or((to, c))
                    }
                }
            }
            Line::Left | Line::Right => {
                let edge = if line == Line::Right {
                    first + span
                } else {
                    first
                };
                for (r, places) in place.iter().enumerate() {
                    let row = Rc::make_mut(&mut table.rows[r]);
                    row.src = None;
                    let ends = places.last().map_or(0, |p| p.0 + p.1);
                    let (before, after) = (pad(row, BEFORE), pad(row, AFTER));
                    // Where the row has no cells it gets none.
                    if edge < before {
                        set_pad(row, BEFORE, before + 1);
                        continue;
                    } else if edge > ends {
                        if after > 0 {
                            set_pad(row, AFTER, after + 1);
                        }
                        continue;
                    }
                    let inside = places.iter().position(|(a, n)| *a < edge && edge < a + n);
                    if let Some(k) = inside {
                        let cell = Rc::make_mut(&mut row.cells[k]);
                        set_span(cell, places[k].1 + 1);
                        continue;
                    }
                    let k = places.iter().position(|p| p.0 >= edge);
                    let k = k.unwrap_or(places.len());
                    let like = if line == Line::Right {
                        k.saturating_sub(1)
                    } else {
                        k
                    };
                    let like = &row.cells[like.min(row.cells.len() - 1)];
                    let mut new = blank(like, merge(like) == Merge::On);
                    set_span(&mut new, 1);
                    if merge(like) == Merge::Begins {
                        let kind = El::new("w:vMerge").with("w:val", "restart");
                        Rc::make_mut(&mut new.props).put(kind, CELL);
                    }
                    row.cells.insert(k, Rc::new(new));
                }
                widen(table, edge, line == Line::Right);
                (r, if line == Line::Right { c + 1 } else { c })
            }
        };
        self.go_cell(&at, to.0, to.1);
    }

    /// All paragraphs and the marks in them.
    fn marks(&self) -> Vec<(Vec<usize>, Vec<Item>)> {
        let mut all = Vec::new();
        cut::visit(&self.now.blocks, |path, par| {
            let marks = par.items.iter();
            let marks = marks.filter(|i| matches!(i.what, What::Mark(_)));
            all.push((path.to_vec(), marks.cloned().collect()));
        });
        all
    }

    /// After cells went: halves of marks whose other half is elsewhere go to the nearest words that stayed, and stay in
    /// their order. `moved` says where a paragraph is now.
    fn rescue(
        &mut self,
        old: Vec<(Vec<usize>, Vec<Item>)>,
        moved: impl Fn(&[usize]) -> Option<Vec<usize>>,
    ) {
        let places: Vec<_> = old.iter().map(|(path, _)| moved(path)).collect();
        let marks = old.into_iter().enumerate();
        // Each with the number of its paragraph.
        let marks: Vec<(usize, Item)> = marks
            .flat_map(|(i, (_, marks))| marks.into_iter().map(move |m| (i, m)))
            .collect();
        let gone: Vec<usize> = (0..marks.len())
            .filter(|m| places[marks[*m].0].is_none())
            .collect();
        let items: Vec<Item> = gone.iter().map(|m| marks[*m].1.clone()).collect();
        let stay = cut::stay(&items);
        let all = cut::pairs(marks.iter().map(|m| &m.1));
        // Which marks go where: to the beginning or to the end of a paragraph.
        let mut to: Vec<(usize, Vec<usize>, bool)> = Vec::new();
        let mut put = |m: usize, path: &[usize], end: bool| to.push((m, path.to_vec(), end));
        let place = |m: &usize| places[marks[*m].0].as_deref();
        let mut group = vec![usize::MAX; marks.len()];
        for (n, pieces) in all.iter().enumerate() {
            pieces.iter().for_each(|m| group[*m] = n);
        }
        for (m, _) in gone.into_iter().zip(stay).filter(|x| x.1) {
            let (i, item) = &marks[m];
            let same = all.get(group[m]).map_or(&[][..], |g| g);
            // Where the rest of it is: what comes after that goes back to there, and what comes before goes on to there.
            let before = same.iter().rev().filter(|k| **k < m).find_map(place);
            let after = same.iter().filter(|k| **k > m).find_map(place);
            let lone = matches!(&item.what, What::Mark(m) if matches!(m.kind, Pair::End(_)));
            let ends = before.is_some() || after.is_none() && lone;
            let back = || places[..*i].iter().rev().flatten().next();
            let on = || places[i + 1..].iter().flatten().next();
            let near = if ends { back() } else { on() };
            let near = near.map(|p| &p[..]);
            // The words of a cell may have gone past others.
            let near = match (before, after) {
                (Some(least), _) => Some(near.map_or(least, |p| p.max(least))),
                (None, Some(most)) => Some(near.map_or(most, |p| p.min(most))),
                (None, None) => near,
            };
            match near {
                Some(path) => put(m, path, ends),
                None => match if ends { on() } else { back() } {
                    Some(path) => put(m, path, !ends),
                    None => put(m, &self.caret.path, false),
                },
            }
        }
        // Those that stayed, but where an earlier one of the same went past them.
        let mut past = Vec::new();
        for pieces in &all {
            let mut last: Option<&[usize]> = None;
            for m in pieces {
                match (place(m), last) {
                    (Some(path), Some(last)) if path < last => {
                        put(*m, last, true);
                        past.push((path, &marks[*m].1));
                    }
                    (Some(path), _) => last = Some(path),
                    (None, _) => {}
                }
            }
        }
        for (path, end) in past {
            let What::Mark(end) = &end.what else {
                continue;
            };
            if let Some(par) = cut::par_mut(self.blocks_mut(), path) {
                par.items
                    .retain(|i| !matches!(&i.what, What::Mark(m) if Rc::ptr_eq(m, end)));
            }
        }
        // Those that go to one place are in the order they had.
        to.sort_by_key(|t| t.0);
        let (last, first): (Vec<_>, Vec<_>) = to.into_iter().partition(|t| t.2);
        for (m, path, end) in last.into_iter().chain(first.into_iter().rev()) {
            let mut item = marks[m].1.clone();
            item.within.clear();
            if let Some(par) = cut::par_mut(self.blocks_mut(), &path) {
                let at = if end { par.items.len() } else { 0 };
                par.items.insert(at, item);
            }
        }
    }

    /// Takes the row or the column of the caret out, and the table when it was the last.
    pub fn remove_line(&mut self, row: bool) {
        let marks = self.marks();
        let Some((at, table, r, c)) = cut::table(&self.now.blocks, &self.caret.path) else {
            return;
        };
        let (line, place) = (r, grid(table));
        // Cells whose words are now in the row below, and the cells of each row that went.
        let mut lower = HashMap::new();
        let mut out = vec![Vec::new(); place.len()];
        let (first, span) = place[r][c];
        let columns = place.iter().flatten().map(|p| p.0 + p.1).max().unwrap_or(1);
        if row && table.rows.len() == 1 || !row && span >= columns {
            return self.remove_table();
        }
        self.step();
        let Some(table) = cut::table_mut(self.blocks_mut(), &at) else {
            return;
        };
        if row {
            // What began here goes on below: the first of the rest begins it now.
            for (c, cell) in table.rows[r].clone().cells.iter().enumerate() {
                let Some(places) = place.get(r + 1).filter(|_| merge(cell) == Merge::Begins) else {
                    continue;
                };
                let Some(k) = places.iter().position(|p| p.0 == place[r][c].0) else {
                    continue;
                };
                let next = Rc::make_mut(&mut table.rows[r + 1]);
                if merge(&next.cells[k]) == Merge::On {
                    lower.insert(c, k);
                    next.src = None;
                    let below = Rc::make_mut(&mut next.cells[k]);
                    below.src = None;
                    below.blocks = cell.blocks.clone();
                    let kind = El::new("w:vMerge").with("w:val", "restart");
                    Rc::make_mut(&mut below.props).put(kind, CELL);
                }
            }
            // What stands between the rows stays there.
            let mut lead = Rc::unwrap_or_clone(table.rows.remove(r)).lead;
            match table.rows.get_mut(r) {
                Some(next) if !lead.is_empty() => {
                    let next = Rc::make_mut(next);
                    lead.push_str(&next.lead);
                    next.lead = lead;
                }
                Some(_) => {}
                None => table.tail.insert_str(0, &lead),
            }
        } else {
            let end = first + span;
            for (r, places) in place.iter().enumerate() {
                let row = Rc::make_mut(&mut table.rows[r]);
                row.src = None;
                let over = |a: usize, n: usize| end.min(a + n).saturating_sub(first.max(a));
                let ends = places.last().map_or(0, |p| p.0 + p.1);
                for (name, a) in [(BEFORE, 0), (AFTER, ends)] {
                    let n = pad(row, name);
                    if over(a, n) > 0 {
                        set_pad(row, name, n - over(a, n));
                    }
                }
                for (k, (a, n)) in places.iter().enumerate().rev() {
                    let over = over(*a, *n);
                    if over == *n {
                        out[r].push(k);
                    }
                    if over == *n && row.cells.len() > 1 {
                        let mut lead = Rc::unwrap_or_clone(row.cells.remove(k)).lead;
                        match row.cells.get_mut(k) {
                            Some(next) if !lead.is_empty() => {
                                let next = Rc::make_mut(next);
                                lead.push_str(&next.lead);
                                next.lead = lead;
                            }
                            Some(_) => {}
                            None => row.tail.insert_str(0, &lead),
                        }
                    } else if over == *n {
                        // A row has a cell: an empty one, in a column that it left out until now.
                        row.cells[k] = Rc::new(blank(&row.cells[k], false));
                        set_span(Rc::make_mut(&mut row.cells[k]), 1);
                        for name in [AFTER, BEFORE] {
                            let n = pad(row, name);
                            if n > 0 {
                                set_pad(row, name, n - 1);
                                break;
                            }
                        }
                    } else if over > 0 {
                        set_span(Rc::make_mut(&mut row.cells[k]), (n - over).max(1));
                    }
                }
            }
            let grid = Rc::make_mut(&mut table.grid);
            let mut seen = 0;
            grid.kids.retain(|k| {
                let column = matches!(k, Node::El(e) if e.name == "w:gridCol");
                let out = column && (first..end).contains(&seen);
                seen += usize::from(column);
                !out
            });
        }
        let rows = table.rows.len();
        let r = r.min(rows - 1);
        let c = c.min(table.rows[r].cells.len() - 1);
        self.go_cell(&at, r, c);
        self.rescue(marks, |path| {
            let Some([r, c, inside @ ..]) = path.strip_prefix(&*at) else {
                return Some(path.to_vec());
            };
            let (r, c) = match row {
                true if *r == line => (line, *lower.get(c)?),
                // The words from above are in it now.
                true if *r == line + 1 && lower.values().any(|k| k == c) => return None,
                true => (r - usize::from(*r > line), *c),
                false if out[*r].contains(c) => return None,
                false => (*r, c - out[*r].iter().filter(|k| *k < c).count()),
            };
            Some([at.as_slice(), &[r, c], inside].concat())
        });
    }

    pub fn remove_table(&mut self) {
        let Some((at, ..)) = cut::table(&self.now.blocks, &self.caret.path) else {
            return;
        };
        let marks = self.marks();
        self.step();
        let last = at[at.len() - 1];
        let Some(all) = cut::siblings(self.blocks_mut(), &at) else {
            return;
        };
        all.remove(last);
        cut::close(all);
        let paths = cut::paths(&self.now.blocks);
        let to = paths.iter().find(|p| **p >= at).or(paths.last());
        self.caret = Pos::new(to.map_or(&[], |p| p), 0);
        self.anchor = self.caret.clone();
        self.rescue(marks, |path| {
            let mut path = path.to_vec();
            if path.starts_with(&at) {
                return None;
            }
            // Those after it, among the same blocks, are one further up.
            if path.starts_with(&at[..at.len() - 1]) && path[at.len() - 1] > last {
                path[at.len() - 1] -= 1;
            }
            Some(path)
        });
    }

    // ---- finding ----

    /// All places a text is at, in either case.
    pub fn find_all(&self, what: &str) -> Vec<(Vec<usize>, usize, usize)> {
        let what: Vec<char> = what.chars().map(low).collect();
        let mut out = Vec::new();
        if what.is_empty() {
            return out;
        }
        for path in cut::paths(&self.now.blocks) {
            let text = self.par(&path).map(Par::text).unwrap_or_default();
            let text: Vec<char> = text.chars().map(low).collect();
            let mut at = 0;
            while at + what.len() <= text.len() {
                if text[at..at + what.len()] == what {
                    out.push((path.clone(), at, at + what.len()));
                    at += what.len();
                } else {
                    at += 1;
                }
            }
        }
        out
    }

    /// Selects the next place a text is at. Gives which of all it is, from 1, and how many there are.
    pub fn find(&mut self, what: &str, on: bool) -> Option<(usize, usize)> {
        let all = self.find_all(what);
        let (a, b) = self.selection();
        let place = |f: &(Vec<usize>, usize, usize)| (Pos::new(&f.0, f.1), Pos::new(&f.0, f.2));
        let i = if on {
            all.iter().position(|f| place(f).0 >= b).unwrap_or(0)
        } else {
            let last = all.iter().rposition(|f| place(f).1 <= a);
            last.unwrap_or(all.len().saturating_sub(1))
        };
        let (from, to) = place(all.get(i)?);
        self.go(from, false);
        self.go(to, true);
        Some((i + 1, all.len()))
    }

    /// Puts something else in the place of what is found and selected, and goes on to the next.
    pub fn replace(&mut self, what: &str, with: &str) -> bool {
        let (a, b) = self.selection();
        // With all that stands there: a picture beside the words is no part of them.
        let text = self.par(&a.path).map(Par::text).unwrap_or_default();
        let here = text.chars().skip(a.at).take(b.at.saturating_sub(a.at));
        let found = a != b && a.path == b.path && here.map(low).eq(what.chars().map(low));
        if found {
            self.step();
            self.swap(with);
        }
        self.find(what, true);
        found
    }

    /// The selection becomes a text that looks as its beginning did.
    fn swap(&mut self, with: &str) {
        let (a, _) = self.selection();
        let look = self.par(&a.path).and_then(|p| {
            let mut par = p.clone();
            let i = par.split(a.at);
            par.items.get(i).map(|i| (i.look.clone(), i.within.clone()))
        });
        self.take();
        let Some((look, within)) = look else { return };
        let text: String = with.chars().filter(|c| !c.is_control()).collect();
        let len = text.chars().count();
        if len == 0 {
            return;
        }
        if let Some(par) = cut::par_mut(self.blocks_mut(), &a.path) {
            let slot = par.slot(a.at);
            let what = What::Text(text);
            par.items.insert(slot, Item { what, look, within });
            par.tidy();
        }
        self.caret.at += len;
        self.anchor = self.caret.clone();
    }

    pub fn replace_all(&mut self, what: &str, with: &str) -> usize {
        let all = self.find_all(what);
        if all.is_empty() {
            return 0;
        }
        self.step();
        for hits in all.chunk_by(|a, b| a.0 == b.0).rev() {
            let path = &hits[0].0;
            if hits.len() > 1 && path.len() == 1 {
                let par = cut::par_mut(self.blocks_mut(), path);
                if let Some(at) = par.and_then(|p| replace_in_run(p, hits, with)) {
                    self.caret = Pos::new(path, at);
                    self.anchor = self.caret.clone();
                    continue;
                }
            }
            for (_, a, b) in hits.iter().rev() {
                self.anchor = Pos::new(path, *a);
                self.caret = Pos::new(path, *b);
                self.swap(with);
            }
        }
        all.len()
    }
}

/// Rebuild a single unwrapped text run once. The last swap would leave the caret
/// just after the first replacement.
fn replace_in_run(par: &mut Par, hits: &[(Vec<usize>, usize, usize)], with: &str) -> Option<usize> {
    let [item] = par.items.as_mut_slice() else {
        return None;
    };
    let What::Text(text) = &mut item.what else {
        return None;
    };
    if !item.within.is_empty() {
        return None;
    }
    let with: String = with.chars().filter(|c| !c.is_control()).collect();
    let mut out = String::with_capacity(text.len());
    // find_all gives disjoint ranges in characters, in reading order.
    let mut chars = text.chars();
    let mut at = 0;
    for (_, a, b) in hits {
        out.extend(chars.by_ref().take(a - at));
        chars.by_ref().take(b - a).for_each(drop);
        out.push_str(&with);
        at = *b;
    }
    out.push_str(chars.as_str());
    if out.is_empty() {
        par.items.clear();
    } else {
        *text = out;
    }
    Some(hits[0].1 + with.chars().count())
}

#[test]
fn replace_all_keeps_the_run_and_undoes_as_one_step() {
    let body = "<w:p><w:r><w:rPr><w:b/></w:rPr><w:t>雪🍵aAaAa</w:t></w:r></w:p>";
    let mut editor = Editor::open(super::tests::file(body)).unwrap();
    editor.select_all();
    let before = editor.selection();
    assert_eq!(editor.replace_all("aa", "猫\t&\n<"), 2);
    assert_eq!(editor.text(), "雪🍵猫&<猫&<a\n");
    assert_eq!(editor.caret, Pos::new(&[0], 5));
    assert!(!editor.selected());
    let after = editor.blocks().clone();
    let again = Editor::open(editor.write().unwrap().into()).unwrap();
    assert_eq!(again.text(), editor.text());
    assert!(again.par(&[0]).unwrap().items[0].look.find("w:b").is_some());
    assert!(editor.back(false));
    assert_eq!(editor.selection(), before);
    assert_eq!(editor.text(), "雪🍵aAaAa\n");
    assert!(!editor.back(false));
    assert!(editor.back(true));
    assert_eq!(editor.blocks(), &after);
    assert_eq!(editor.caret, Pos::new(&[0], 5));
    assert!(!editor.selected());
}

#[test]
fn replace_all_matches_individual_swaps_in_mixed_paragraphs() {
    let body = concat!(
        "<w:p><w:r><w:t>abab</w:t></w:r></w:p>",
        "<w:p><w:ins w:id='1'><w:r><w:t>abab</w:t></w:r></w:ins></w:p>",
        "<w:p><w:r><w:rPr><w:i/></w:rPr><w:t>a</w:t></w:r><w:r><w:t>bab</w:t></w:r></w:p>",
        "<w:p><w:r><w:fldChar w:fldCharType='begin'/><w:instrText>PAGE</w:instrText>",
        "<w:fldChar w:fldCharType='separate'/><w:t>abab</w:t><w:fldChar w:fldCharType='end'/></w:r></w:p>",
    );
    let bytes = super::tests::file(body);
    for with in ["\r\n", "ab甲"] {
        let mut editor = Editor::open(bytes.clone()).unwrap();
        let mut expected = Editor::open(bytes.clone()).unwrap();
        for (path, a, b) in expected.find_all("ab").into_iter().rev() {
            expected.anchor = Pos::new(&path, a);
            expected.caret = Pos::new(&path, b);
            expected.swap(with);
        }
        assert_eq!(editor.replace_all("ab", with), 8);
        assert_eq!(editor.blocks(), expected.blocks());
        assert_eq!(editor.selection(), expected.selection());
    }
}

/// The order of the properties of a cell.
const CELL: &[&str] = &[
    "w:cnfStyle",
    "w:tcW",
    "w:gridSpan",
    "w:hMerge",
    "w:vMerge",
    "w:tcBorders",
    "w:shd",
    "w:noWrap",
    "w:tcMar",
    "w:textDirection",
    "w:tcFitText",
    "w:vAlign",
    "w:hideMark",
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Merge {
    No,
    Begins,
    /// It is one with the cell above.
    On,
}

pub fn merge(cell: &Cell) -> Merge {
    match cell.props.find("w:vMerge") {
        None => Merge::No,
        Some(e) if e.attr("w:val").as_deref() == Some("restart") => Merge::Begins,
        Some(_) => Merge::On,
    }
}

/// Which columns the cells of each row take: the first, and how many.
pub fn grid(table: &Table) -> Vec<Vec<(usize, usize)>> {
    let row = |row: &Rc<Row>| {
        let mut at = pad(row, BEFORE);
        let cells = row.cells.iter().map(|c| {
            let span = columns(Some(&c.props), "w:gridSpan").max(1);
            at += span;
            (at - span, span)
        });
        cells.collect()
    };
    table.rows.iter().map(row).collect()
}

/// How many columns a row leaves out before its first cell, and after its last.
const BEFORE: &str = "w:gridBefore";
const AFTER: &str = "w:gridAfter";

fn pad(row: &Row, name: &str) -> usize {
    let props = row.props.iter().find(|p| p.name == "w:trPr");
    columns(props, name)
}

fn columns(props: Option<&El>, name: &str) -> usize {
    let e = props.and_then(|p| p.find(name));
    e.and_then(|e| e.number("w:val")).unwrap_or(0).clamp(0, 100) as usize
}

fn set_pad(row: &mut Row, name: &str, n: usize) {
    let Some(props) = row.props.iter_mut().find(|p| p.name == "w:trPr") else {
        return;
    };
    // The width it has is about other columns now.
    props.remove(if name == BEFORE {
        "w:wBefore"
    } else {
        "w:wAfter"
    });
    if n == 0 {
        props.remove(name);
    } else {
        props.put(El::new(name).with("w:val", &n.to_string()), &[]);
    }
}

fn set_span(cell: &mut Cell, span: usize) {
    cell.src = None;
    let props = Rc::make_mut(&mut cell.props);
    if span == 1 {
        props.remove("w:gridSpan");
    } else {
        props.put(El::new("w:gridSpan").with("w:val", &span.to_string()), CELL);
    }
}

/// An empty cell like another one.
fn blank(like: &Cell, on: bool) -> Cell {
    let first = like.blocks.iter().find_map(|b| match &**b {
        Block::Par(par) => Some(par),
        _ => None,
    });
    let mut par = Par::new(first.map_or_else(cut::empty_props, |p| p.props.clone()));
    // What is typed there looks like what is beside it.
    let look = first.and_then(|p| p.items.iter().find(|i| i.what.len() > 0));
    let props = Rc::make_mut(&mut par.props);
    props.remove("w:sectPr");
    if let Some(look) = look.filter(|l| !l.look.kids.is_empty()) {
        let mut mark = El::new("w:rPr");
        mark.kids = look.look.kids.clone();
        props.put(mark, PAR);
    }
    let mut cell = Cell {
        props: like.props.clone(),
        blocks: vec![Rc::new(Block::Par(par))],
        ..Default::default()
    };
    let props = Rc::make_mut(&mut cell.props);
    props.remove("w:vMerge");
    if on {
        props.put(El::new("w:vMerge"), CELL);
    }
    cell
}

/// Makes room for a new column at `edge`, so that the table is as wide as it was.
fn widen(table: &mut Table, edge: usize, right: bool) {
    let grid = Rc::make_mut(&mut table.grid);
    let mut widths: Vec<i32> = grid
        .els()
        .filter(|e| e.name == "w:gridCol")
        .map(|e| e.number("w:w").unwrap_or(1000))
        .collect();
    let whole: i32 = widths.iter().sum();
    let like = if right { edge.saturating_sub(1) } else { edge };
    let new = widths.get(like).or(widths.last()).copied().unwrap_or(1000);
    widths.insert(edge.min(widths.len()), new);
    let sum: i64 = widths.iter().map(|w| i64::from(*w)).sum();
    for w in &mut widths {
        *w = (i64::from(*w) * i64::from(whole.max(1)) / sum.max(1)) as i32;
    }
    let col = |w: &i32| Node::El(El::new("w:gridCol").with("w:w", &w.to_string()));
    grid.kids = widths.iter().map(col).collect();
    // The cells say how wide they are as well, and Word goes by that.
    let place = self::grid(table);
    for (row, places) in table.rows.iter_mut().zip(place) {
        let row = Rc::make_mut(row);
        for (cell, (a, n)) in row.cells.iter_mut().zip(places) {
            let w: i32 = widths.iter().skip(a).take(n).sum();
            let cell = Rc::make_mut(cell);
            cell.src = None;
            let width = El::new("w:tcW")
                .with("w:w", &w.to_string())
                .with("w:type", "dxa");
            Rc::make_mut(&mut cell.props).put(width, CELL);
        }
    }
}

fn num(id: i32, level: usize) -> El {
    El::new("w:numPr")
        .child(El::new("w:ilvl").with("w:val", &level.to_string()))
        .child(El::new("w:numId").with("w:val", &id.to_string()))
}

/// Changes the look on the mark at the end of a paragraph.
fn mark(par: &mut Par, change: &impl Fn(&mut El)) {
    let props = Rc::make_mut(&mut par.props);
    let mut mark = props.find("w:rPr").cloned().unwrap_or(El::new("w:rPr"));
    change(&mut mark);
    if mark.kids.is_empty() {
        props.remove("w:rPr");
    } else {
        props.put(mark, PAR);
    }
}

fn wear(par: &mut Par, a: usize, b: usize, change: &impl Fn(&mut El)) {
    let from = par.split(a);
    let end = par.split(b);
    // Pieces of one run stay in one run.
    let mut done: HashMap<*const El, Rc<El>> = HashMap::new();
    let mut old = Vec::new();
    for item in par.items.iter_mut().take(end).skip(from) {
        let new = done.entry(Rc::as_ptr(&item.look)).or_insert_with(|| {
            let mut look = (*item.look).clone();
            change(&mut look);
            Rc::new(look)
        });
        // Kept until the end, so that no other is where it was.
        old.push(std::mem::replace(&mut item.look, new.clone()));
    }
    par.tidy();
}

fn wide(c: char) -> bool {
    matches!(c as u32, 0x2E80..=0x9FFF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF | 0xFF00..=0xFFEF | 0x20000..=0x3FFFF)
}

fn latin_name_of_chinese(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let known = [
        "simsun",
        "nsimsun",
        "simhei",
        "kaiti",
        "fangsong",
        "microsoft yahei",
        "dengxian",
        "youyuan",
        "lisu",
        "stsong",
        "stkaiti",
        "stfangsong",
        "stxihei",
        "stzhongsong",
        "microsoft jhenghei",
        "pmingliu",
        "mingliu",
        "source han",
        "noto sans cjk",
        "noto serif cjk",
        "noto sans sc",
    ];
    known.iter().any(|k| name.starts_with(k))
}

#[test]
fn adjacent_paragraphs_and_document_edges() {
    let mut editor = Editor::open(super::tests::file(
        "<w:p/><w:p><w:r><w:t>字🍵</w:t></w:r></w:p><w:p><w:r><w:t>end</w:t></w:r></w:p>",
    ))
    .unwrap();
    editor.go(Pos::new(&[2], 0), false);
    editor.sideways(false, true, true);
    assert_eq!(editor.caret, Pos::new(&[1], 2));
    assert_eq!(editor.spans(), [(vec![1], 2, 2), (vec![2], 0, 0)]);
    editor.sideways(true, false, true);
    assert_eq!(editor.caret, Pos::new(&[2], 0));
    editor.edge(true, false);
    editor.edge(false, true);
    assert_eq!(editor.anchor, Pos::new(&[2], 3));
    assert_eq!(editor.caret, Pos::new(&[0], 0));

    let missing = Pos::new(&[3], 0);
    assert_eq!(editor.beside(&missing, false, false), missing);
    editor.caret = missing;
    assert_eq!(editor.spans(), [(vec![2], 3, 3)]);
}

#[test]
fn reverse_selection_inside_a_table_and_content_control() {
    let mut editor = Editor::open(super::tests::file(
        "<w:p/><w:tbl><w:tr><w:tc><w:p/><w:sdt><w:sdtContent>\
         <w:p><w:r><w:t>ab</w:t></w:r></w:p><w:p><w:r><w:t>cd</w:t></w:r></w:p>\
         </w:sdtContent></w:sdt><w:p/></w:tc></w:tr></w:tbl>",
    ))
    .unwrap();
    editor.edge(true, false);
    assert_eq!(editor.caret, Pos::new(&[1, 0, 0, 2], 0));
    editor.sideways(false, false, false);
    assert_eq!(editor.caret, Pos::new(&[1, 0, 0, 1, 1], 2));
    editor.go(Pos::new(&[1, 0, 0, 1, 0], 1), true);
    assert_eq!(editor.selected_text(), "b\ncd");
    editor.bold();
    assert!(editor.here().look.bold);
    editor.go(Pos::new(&[1, 0, 0, 1, 0], 0), false);
    assert!(!editor.here().look.bold);
}

/// Where the next word begins, or this one or the last.
fn next_word(text: &str, at: usize, on: bool) -> usize {
    let chars: Vec<char> = text.chars().collect();
    let kind = |c: char| match c {
        c if c.is_whitespace() => 0,
        c if wide(c) => 1,
        c if c.is_alphanumeric() || c == '_' => 2,
        _ => 3,
    };
    let mut i = at;
    if on {
        let own = kind(chars[i]);
        while i < chars.len() && kind(chars[i]) == own {
            i += 1;
        }
        while i < chars.len() && kind(chars[i]) == 0 {
            i += 1;
        }
    } else {
        while i > 0 && kind(chars[i - 1]) == 0 {
            i -= 1;
        }
        if i > 0 {
            let own = kind(chars[i - 1]);
            while i > 0 && kind(chars[i - 1]) == own {
                i -= 1;
            }
        }
    }
    i
}

/// A picture in a run, by the relation that leads to it.
pub fn drawing(rel: &str, id: u32, (cx, cy): (i64, i64)) -> String {
    const MAIN: &str = "http://schemas.openxmlformats.org/drawingml/2006";
    let name = trf!("图片 {id}", "Picture {id}");
    format!(
        "<w:drawing><wp:inline xmlns:wp=\"{MAIN}/wordprocessingDrawing\" distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\"><wp:extent cx=\"{cx}\" cy=\"{cy}\"/><wp:docPr id=\"{id}\" name=\"{name}\"/><wp:cNvGraphicFramePr><a:graphicFrameLocks xmlns:a=\"{MAIN}/main\" noChangeAspect=\"1\"/></wp:cNvGraphicFramePr><a:graphic xmlns:a=\"{MAIN}/main\"><a:graphicData uri=\"{MAIN}/picture\"><pic:pic xmlns:pic=\"{MAIN}/picture\"><pic:nvPicPr><pic:cNvPr id=\"{id}\" name=\"{name}\"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" r:embed=\"{rel}\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing>"
    )
}

/// Numbers of drawings.
#[derive(Default)]
struct Ids {
    used: HashSet<u32>,
    /// The highest that was seen, and later the last that was given.
    last: u32,
}

impl Ids {
    /// One that no other drawing has, and that Word takes: it reads them with a sign.
    fn take(&mut self) -> u32 {
        const MOST: u32 = i32::MAX as u32;
        loop {
            self.last = if self.last >= MOST { 1 } else { self.last + 1 };
            if self.used.insert(self.last) {
                return self.last;
            }
        }
    }
}

/// Gives the drawings in an element numbers of their own, and the picture in it another relation.
fn renumber(el: &mut El, free: &mut Ids, rel: Option<&(String, String)>) {
    if el.name == "wp:docPr" {
        el.set("id", &free.take().to_string());
    }
    if let Some((old, new)) = rel {
        for name in ["r:embed", "r:id"] {
            if el.attr(name).as_ref() == Some(old) {
                el.set(name, new);
            }
        }
    }
    for kid in &mut el.kids {
        if let Node::El(kid) = kid {
            renumber(kid, free, rel);
        }
    }
}

/// Changes the size in all places a picture says it.
fn scale(el: &mut El, size: (i64, i64)) {
    for kid in &mut el.kids {
        let Node::El(e) = kid else { continue };
        if e.name == "wp:extent" || e.name == "a:ext" && e.attr("cx").is_some() {
            e.set("cx", &size.0.to_string());
            e.set("cy", &size.1.to_string());
        }
        if e.name == "v:shape" {
            let style = e.attr("style").unwrap_or_default();
            let kept = style.split(';').filter(|s| {
                let name = s.trim().split(':').next().unwrap_or_default();
                !matches!(name, "width" | "height" | "")
            });
            let mut new: Vec<String> = kept.map(Into::into).collect();
            new.push(format!("width:{:.2}pt", size.0 as f64 / 12700.));
            new.push(format!("height:{:.2}pt", size.1 as f64 / 12700.));
            e.set("style", &new.join(";"));
        }
        scale(e, size);
    }
}

/// How often each font is used, for the list of them.
pub fn fonts(editor: &Editor) -> Vec<String> {
    let mut all: BTreeMap<String, usize> = BTreeMap::new();
    for path in cut::paths(editor.blocks()).iter().take(2000) {
        let Some(par) = editor.par(path) else {
            continue;
        };
        let base = editor.styles.base(&par.props, &[]);
        for item in par.items.iter().filter(|i| i.what.len() > 0) {
            let look = editor.styles.look(&base, &item.look);
            *all.entry(look.east).or_default() += item.what.len();
        }
    }
    let mut all: Vec<_> = all.into_iter().collect();
    all.sort_by_key(|f| std::cmp::Reverse(f.1));
    all.into_iter().map(|f| f.0).take(6).collect()
}
