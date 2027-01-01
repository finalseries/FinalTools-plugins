//! What is selected in a text and what is looked for in it, whatever the text looks like: whoever shows it says where the
//! person is, draws the [`Mark`]s and moves to what is to be seen.

use std::ops::Range;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Instant;

use lang::{tr, trf, Text};
use preview_window::body::{Area, Did, Field, Letters, Own, Unit, OWN};
use preview_window::look::{Color, Look};
use preview_window::Painter;

use crate::character::Characters;
use crate::doc::{Copied, Doc};
use crate::find::{find, Found};
use crate::job::Job;
use crate::letters::{around, word};
use crate::reading::Reading;

/// Beside what is looked for.
pub(crate) const EXACT: usize = OWN;
pub(crate) const BEFORE: usize = OWN + 1;
pub(crate) const NEXT: usize = OWN + 2;
const CLOSE: usize = OWN + 3;

/// No more characters are looked for.
const ASKED: usize = 1_000;
/// A text up to this long is looked through at once. More would keep the window waiting.
const AT_ONCE: usize = 64 << 10;
/// So much of a line is said when something is found in it, in bytes.
const SAID: usize = 300;

const NOTHING: Text = Text::new("没有文字", "No text");
pub(crate) const SEARCHING: Text = Text::new("正在搜索…", "Searching…");
pub(crate) const ONLY_SHOWN: Text = Text::new(
    "搜索只涵盖已显示的范围",
    "Only the part that’s shown is searched.",
);

/// How many were found, in English.
fn matches(all: usize, more: &str) -> String {
    let (number, one) = (lang::grouped(&all.to_string()), all == 1);
    format!("{number}{more} {}", if one { "match" } else { "matches" })
}

/// What is found and not selected: what is behind it, the letters, and the edge around it. For who picked the colours there is
/// only the edge.
pub(crate) fn found(look: &Look) -> (Option<Color>, Color, Color) {
    if look.contrast {
        (None, look.text, look.text)
    } else if look.dark {
        (
            Some(Color(0x5C, 0x4A, 0x00)),
            look.text,
            Color(0xE0, 0xC0, 0x60),
        )
    } else {
        (
            Some(Color(0xFF, 0xE0, 0x8A)),
            look.text,
            Color(0x8A, 0x6D, 0x00),
        )
    }
}

/// A part of the text that is seen otherwise than the rest.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub at: Range<usize>,
    pub back: Option<Color>,
    pub text: Color,
    pub edge: Option<Color>,
}

impl Mark {
    /// What is behind the letters there.
    pub fn draw(&self, to: &Painter, at: Area) {
        if let Some(back) = self.back {
            to.fill(at, back);
        }
        let Some(edge) = self.edge else {
            return;
        };
        let (right, below) = (at.x + at.w - 1.0, at.y + at.h - 1.0);
        for side in [
            Area { h: 1.0, ..at },
            Area {
                h: 1.0,
                y: below,
                ..at
            },
            Area { w: 1.0, ..at },
            Area {
                w: 1.0,
                x: right,
                ..at
            },
        ] {
            to.fill(side, edge);
        }
    }
}

/// From where to where the person selected, in bytes of the text: the one end stays when the other is moved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Picked {
    pub anchor: usize,
    pub caret: usize,
}

impl Picked {
    pub fn range(self) -> Range<usize> {
        self.anchor.min(self.caret)..self.anchor.max(self.caret)
    }
}

/// A place in the text that is to be seen, and whether in the middle if it is not yet.
pub type See = (usize, bool);

struct Search {
    text: String,
    exact: bool,
    /// Where the person was when they began. What is found first is the next from there.
    from: usize,
    found: Found,
    job: Option<Job<Found>>,
    /// The next thing that comes is to be selected, and then the person already wants to go on, or back.
    is_first: bool,
    wants: Option<bool>,
    says: String,
}

#[derive(Default)]
pub struct Seek {
    pub(crate) doc: Arc<Doc>,
    /// The lines of the text are not those of the file, so nobody is told of their numbers.
    pub is_set: bool,
    /// What ends a line in what is copied, if not what does in the text.
    pub end: Option<&'static str>,
    /// There is more of the file than there is text, and it is still to come.
    pub is_cut: bool,
    pub coming: bool,
    pub(crate) picked: Option<Picked>,
    /// What is read and not seen, in order: it is neither found nor copied.
    hidden: Arc<[Range<usize>]>,
    /// How far to the right the person wants to be, whatever row they are in.
    pub aside: Option<f32>,
    search: Option<Search>,
    sees: Vec<See>,
}

impl Seek {
    /// For a text that stays as it is.
    pub fn of(reading: &Reading) -> Seek {
        Seek {
            doc: reading.doc.clone(),
            is_set: true,
            ..Seek::default()
        }
    }

    /// There is another text now, or the same one with more of it.
    pub(crate) fn set(&mut self, doc: Arc<Doc>) {
        let before = std::mem::replace(&mut self.doc, doc);
        // More of the same leaves what is selected as it is.
        let doc = &self.doc;
        self.picked = self.picked.filter(|picked| {
            let had = before.text(0..picked.range().end).as_bytes();
            doc.text(0..doc.end()).as_bytes().starts_with(had)
        });
        // What came may belong to the last character that was there: then all of it is selected.
        if let Some(Picked { anchor, caret }) = self.picked {
            let part = self.whole(anchor.min(caret)..anchor.max(caret));
            let (anchor, caret) = if anchor > caret {
                (part.end, part.start)
            } else {
                (part.start, part.end)
            };
            self.picked = Some(Picked { anchor, caret });
        }
        self.sees.clear();
        let from = self.search.as_ref().map(|search| self.snap(search.from));
        if let (Some(search), Some(from)) = (&mut self.search, from) {
            search.from = from;
            self.look_for(false);
        }
    }

    /// There is another text of the same thing now: `to` says where a place of the one is in the other. Of that one, what is
    /// `hidden` is not seen.
    pub fn renew(
        &mut self,
        reading: &Reading,
        hidden: Vec<Range<usize>>,
        to: impl Fn(usize) -> usize,
    ) {
        if Arc::ptr_eq(&self.doc, &reading.doc) && *self.hidden == *hidden {
            return;
        }
        self.doc = reading.doc.clone();
        self.hidden = hidden.into();
        self.picked = self.picked.map(|Picked { anchor, caret }| Picked {
            anchor: to(anchor),
            caret: to(caret),
        });
        for (at, _) in &mut self.sees {
            *at = to(*at);
        }
        if let Some(search) = &mut self.search {
            search.from = to(search.from);
            self.look_for(false);
        }
    }

    /// Where the character begins that is there, for a place that may be of another text.
    pub fn snap(&self, at: usize) -> usize {
        if at < self.doc.end() {
            self.doc.unit(Unit::Character, at).start
        } else {
            self.doc.end()
        }
    }

    /// That part with all of each character that is in it. Nothing stays nothing.
    pub fn whole(&self, part: Range<usize>) -> Range<usize> {
        let start = self.snap(part.start);
        if part.is_empty() {
            return start..start;
        }
        let mut end = self.snap(part.end);
        if end < part.end.min(self.doc.end()) {
            end = self.doc.unit(Unit::Character, end).end;
        }
        start..end
    }

    // ---- what is selected ----

    pub fn picked(&self) -> Option<Picked> {
        self.picked
    }

    /// Where the person is in the text: what is selected, or `top`, the first that is seen.
    pub fn here(&self, top: usize) -> Range<usize> {
        self.picked.map_or(top..top, Picked::range)
    }

    pub fn pick(&mut self, anchor: usize, caret: usize) {
        self.picked = Some(Picked { anchor, caret });
        self.aside = None;
    }

    pub fn pick_word(&mut self, at: usize) {
        let word = self.word(at);
        self.pick(word.start, word.end);
    }

    /// The word there, or the spaces.
    pub fn word(&self, at: usize) -> Range<usize> {
        let (line, _) = self.doc.line(self.doc.line_of(at));
        let at = at.min(line.end);
        let line = around(self.doc.text(0..line.end), line.start, at);
        let word = word(self.doc.text(line.clone()), at - line.start);
        line.start + word.start..line.start + word.end
    }

    pub fn select(&mut self, part: Range<usize>, middle: bool) {
        // The end first: if there is not room for both, it is the beginning that is seen.
        self.sees.push((part.end, middle));
        self.sees.push((part.start, middle));
        self.pick(part.start, part.end);
    }

    /// What is to be seen, one after another, since this was asked last.
    pub fn sees(&mut self) -> Vec<See> {
        std::mem::take(&mut self.sees)
    }

    pub fn all(&mut self) -> Did {
        self.pick(0, self.doc.end());
        self.count();
        Did::Say(match self.doc.end() {
            0 => NOTHING.into(),
            _ if self.is_partly() => tr!(
                "已全选，只包含已显示的部分",
                "Selected all of the part that’s shown"
            )
            .into(),
            _ => tr!("已全选", "Selected all").into(),
        })
    }

    /// Whether there is more of the file than is shown.
    fn is_partly(&self) -> bool {
        self.is_cut && !self.coming || self.doc.has_long()
    }

    pub fn copy(&self) -> Did {
        let part = self.picked.map(Picked::range).unwrap_or_default();
        if part.is_empty() {
            return Did::Say(
                tr!(
                    "没有选取文字，剪贴板没有改变",
                    "No text is selected. The clipboard didn’t change"
                )
                .into(),
            );
        }
        let is_all = part.end == self.doc.end();
        let mut copied = self.seen(part);
        if copied.text.is_empty() {
            let says = if self.hidden.is_empty() {
                tr!(
                    "选取的部分没有显示，剪贴板没有改变",
                    "The selection isn’t shown. The clipboard didn’t change"
                )
            } else {
                tr!(
                    "选取的部分没有文字，剪贴板没有改变",
                    "The selection has no text. The clipboard didn’t change"
                )
            };
            return Did::Say(says.into());
        }
        if let Some(end) = self.end {
            copied.text = copied.text.replace('\n', end);
        }
        let mut says = String::from(tr!("已复制", "Copied"));
        if copied.cut {
            says.push_str(tr!(
                "，太长的行少了没有显示的部分",
                ". Parts of long lines that aren’t shown were left out"
            ));
        }
        if is_all && self.is_cut {
            says.push_str(tr!(
                "，只包含文件已显示的部分",
                ". Only the part of the file that’s shown is included"
            ));
        }
        if copied.nul {
            says.push_str(tr!(
                "，空字符（NUL）换成了 \u{FFFD}",
                ". Null characters were replaced with \u{FFFD}"
            ));
        }
        Did::Copy(copied.text, says)
    }

    /// What is seen of that part.
    fn seen(&self, part: Range<usize>) -> Copied {
        if self.hidden.is_empty() {
            return self.doc.copy(part);
        }
        let mut all = Copied {
            text: String::new(),
            cut: false,
            nul: false,
        };
        let mut from = part.start;
        let first = self.hidden.partition_point(|at| at.end <= part.start);
        let hidden = self.hidden[first..]
            .iter()
            .take_while(|at| at.start < part.end);
        for at in hidden.chain([&(part.end..part.end)]) {
            if from < at.start {
                let more = self.doc.copy(from..at.start);
                all.text += &more.text;
                all.cut |= more.cut;
                all.nul |= more.nul;
            }
            from = from.max(at.end);
        }
        all
    }

    /// What is selected, for who does not see it.
    pub fn says_picked(&self) -> Option<String> {
        let picked = self.picked?.range();
        if self.is_set {
            let count = Characters(self.doc.text(picked)).count();
            return (count > 0).then(|| {
                trf!(
                    zh: ("选取了 {count} 个字符"),
                    en: ("{} selected", lang::count(count, "character", "characters")),
                )
            });
        }
        let line = self.doc.line_of(picked.start) + 1;
        if picked.is_empty() {
            return Some(trf!("位置在第 {line} 行", "At line {line}"));
        }
        let last = self.doc.line_of(picked.end - 1) + 1;
        Some(if line == last {
            trf!("选取了第 {line} 行的文字", "Text in line {line} selected")
        } else {
            trf!(
                "选取了第 {line} 到 {last} 行",
                "Lines {line}–{last} selected"
            )
        })
    }

    // ---- what is looked for ----

    pub fn is_open(&self) -> bool {
        self.search.is_some()
    }

    pub fn open(&mut self, top: usize) -> Did {
        if self.search.is_none() {
            self.search = Some(Search {
                text: String::new(),
                exact: false,
                from: self.here(top).start,
                found: Found::default(),
                job: None,
                is_first: false,
                wants: None,
                says: String::new(),
            });
        }
        Did::Field
    }

    pub fn close(&mut self) {
        // It was only selected to be seen.
        if let Some(picked) = self.picked.filter(|_| self.now().is_some()) {
            let at = picked.range().start;
            self.pick(at, at);
        }
        self.search = None;
    }

    /// The same is looked for in another text, which is seen in place of this one from now on.
    pub fn hand_over(&mut self, to: &mut Seek, top: usize) {
        let Some(search) = self.search.as_ref() else {
            return;
        };
        let (text, exact) = (search.text.clone(), search.exact);
        self.close();
        to.search = None;
        to.open(top);
        if let Some(search) = &mut to.search {
            (search.text, search.exact) = (text, exact);
        }
        to.look_for(true);
    }

    /// `is_first`: it is something else than before, so the person is to see where the first one is.
    fn look_for(&mut self, is_first: bool) -> Did {
        let Some(search) = &mut self.search else {
            return Did::Nothing;
        };
        search.is_first |= is_first;
        search.job = None;
        let (doc, text, exact) = (self.doc.clone(), search.text.clone(), search.exact);
        if text.is_empty() || doc.end() <= AT_ONCE {
            let found = find(&doc, &text, exact, &AtomicBool::new(false));
            return self.found(found.unwrap_or_default().beside(&self.hidden));
        }
        let hidden = self.hidden.clone();
        search.job = Some(Job::new(move |stop| {
            Some(find(&doc, &text, exact, stop)?.beside(&hidden))
        }));
        // What was found is not of this.
        (search.found, search.says) = (Found::default(), SEARCHING.into());
        Did::Redraw
    }

    fn found(&mut self, found: Found) -> Did {
        let Some(search) = &mut self.search else {
            return Did::Nothing;
        };
        search.found = found;
        let (is_first, wants) = (std::mem::take(&mut search.is_first), search.wants.take());
        let from = search.from;
        if !is_first {
            self.count();
            return match wants {
                Some(back) => self.find(back, from),
                None => Did::Redraw,
            };
        }
        let n = search.found.from(from);
        let first = search.found.get(n).or_else(|| search.found.get(0));
        let is_none = search.text.is_empty();
        match first {
            Some(first) => self.select(first, true),
            None => self.pick(from, from),
        }
        self.count();
        match wants {
            Some(back) => self.find(back, from),
            None if is_none => Did::Redraw,
            None => Did::Aloud(self.told()),
        }
    }

    /// The number of the one that is selected.
    fn now(&self) -> Option<usize> {
        let (search, picked) = (self.search.as_ref()?, self.picked?.range());
        let n = search.found.from(picked.start);
        (search.found.get(n)? == picked).then_some(n)
    }

    /// Writes down what is seen of the result.
    pub fn count(&mut self) {
        let now = self.now();
        let Some(search) = self.search.as_mut().filter(|search| search.job.is_none()) else {
            return;
        };
        let more = if search.found.more { "+" } else { "" };
        search.says = match (search.found.len(), now) {
            _ if search.text.is_empty() => String::new(),
            (0, _) => tr!("找不到", "No matches").into(),
            (all, Some(n)) => format!("{} / {all}{more}", n + 1),
            (all, None) => trf!(
                zh: ("{all}{more} 个"),
                en: ("{}", matches(all, more)),
            ),
        };
    }

    /// What came of it is in another language from now on.
    pub fn reword(&mut self) {
        if let Some(search) = self.search.as_mut().filter(|search| search.job.is_some()) {
            search.says = SEARCHING.into();
        }
        self.count();
    }

    /// The same for who does not see it, with the line it is in.
    pub(crate) fn told(&self) -> String {
        let Some(search) = &self.search else {
            return String::new();
        };
        let (all, more) = (search.found.len(), search.found.more);
        let more = if more { tr!("以上", " or more") } else { "" };
        let mut says = match self.now().and_then(|n| Some((n, search.found.get(n)?))) {
            _ if search.job.is_some() => SEARCHING.into(),
            _ if all == 0 => trf!("找不到“{}”", "No matches for “{}”", search.text),
            None => trf!(
                zh: ("共 {all} 个{more}"),
                en: ("{}{more}", matches(all, "")),
            ),
            Some((n, at)) => {
                let line = self.doc.line_of(at.start);
                let (range, _) = self.doc.line(line);
                // Of a long line, from there on.
                let is_far = at.start - range.start > SAID / 2;
                let from = if is_far { at.start } else { range.start };
                let text = Letters::text(&*self.doc, from..range.end, SAID);
                let (n, line) = (n + 1, line + 1);
                let line = if self.is_set {
                    String::new()
                } else {
                    trf!("，第 {line} 行", ", line {line}")
                };
                trf!(
                    "第 {n} 个，共 {all} 个{more}{line}：{text}",
                    "{n} of {all}{more}{line}: {text}"
                )
            }
        };
        if self.is_partly() {
            says = safe_read::sentences(&says, &ONLY_SHOWN);
        }
        says
    }

    /// What is looked for and what came of it, for who does not see it.
    pub fn says(&self) -> Option<String> {
        let search = self.search.as_ref().filter(|s| !s.text.is_empty())?;
        Some(trf!(
            "搜索“{}”：{}",
            "Search “{}”: {}",
            search.text,
            search.says
        ))
    }

    pub fn field(&self) -> Option<Field> {
        let search = self.search.as_ref()?;
        let own = |name: &str, sign, on| Own {
            name: name.into(),
            sign,
            on,
        };
        let exact = if search.exact {
            tr!("开", "On")
        } else {
            tr!("关", "Off")
        };
        Some(Field {
            name: tr!("搜索文字", "Search text"),
            sign: "\u{E721}",
            text: search.text.clone(),
            says: search.says.clone(),
            buttons: vec![
                own(
                    &trf!("区分大小写：{exact}", "Match Case: {exact}"),
                    "Aa",
                    search.exact,
                ),
                own(
                    tr!("上一个（Shift+F3）", "Previous (Shift+F3)"),
                    "\u{E70E}",
                    false,
                ),
                own(tr!("下一个（F3）", "Next (F3)"), "\u{E70D}", false),
                own(
                    tr!("关闭搜索（Esc）", "Close Search (Esc)"),
                    "\u{E711}",
                    false,
                ),
            ],
        })
    }

    /// One of those beside the field was pressed.
    pub fn press(&mut self, button: usize, top: usize) -> Did {
        match button {
            EXACT => {
                if let Some(search) = &mut self.search {
                    search.exact = !search.exact;
                }
                self.look_for(true)
            }
            BEFORE => self.find(true, top),
            NEXT => self.find(false, top),
            CLOSE => {
                self.close();
                Did::Redraw
            }
            _ => Did::Nothing,
        }
    }

    pub fn written(&mut self, text: &str) -> Did {
        let Some(search) = &mut self.search else {
            return Did::Nothing;
        };
        let line = text.split(['\r', '\n']).next().unwrap_or_default();
        let mut rest = Characters(line);
        rest.by_ref().take(ASKED).for_each(drop);
        let is_over = !rest.0.is_empty();
        let line = &line[..line.len() - rest.0.len()];
        let did = if search.text == line {
            Did::Nothing
        } else {
            search.text = line.into();
            search.wants = None;
            self.look_for(true)
        };
        if is_over {
            return Did::Say(
                tr!(
                    "搜索文字最多 1,000 个字符，后面的没有采用",
                    "Search text can be up to 1,000 characters. The rest was ignored"
                )
                .into(),
            );
        }
        did
    }

    /// To the next one, or the one before. Has the person write what it is if that is not known.
    pub fn find(&mut self, back: bool, top: usize) -> Did {
        let here = self.here(top);
        let search = self.search.as_mut();
        let Some(search) = search.filter(|search| !search.text.is_empty()) else {
            return self.open(top);
        };
        if search.job.is_some() {
            search.wants = Some(back);
            return Did::Nothing;
        }
        let found = &search.found;
        let Some(last) = found.len().checked_sub(1) else {
            return Did::Aloud(self.told());
        };
        let next = if back {
            // The last one that ends before it.
            let long = search.text.len();
            let count = (here.start + 1)
                .checked_sub(long)
                .map_or(0, |at| found.from(at));
            count.checked_sub(1)
        } else {
            Some(found.from(here.end)).filter(|n| *n <= last)
        };
        let n = next.unwrap_or(if back { last } else { 0 });
        if let Some(at) = found.get(n) {
            self.select(at, true);
        }
        self.count();
        match (next, back) {
            (Some(_), _) => Did::Aloud(self.told()),
            (None, false) => Did::Say(trf!(
                "已到结尾，从开头继续。{}",
                "Reached the end. Continuing from the beginning. {}",
                self.told()
            )),
            (None, true) => Did::Say(trf!(
                "已到开头，从结尾继续。{}",
                "Reached the beginning. Continuing from the end. {}",
                self.told()
            )),
        }
    }

    pub fn notes(&self) -> Vec<String> {
        let mut notes = Vec::new();
        if let Some(search) = &self.search {
            if self.is_partly() {
                notes.push(ONLY_SHOWN.into());
            }
            if search.found.more {
                notes.push(
                    tr!(
                        "找到的超过 100,000 个，只标出前面这些",
                        "There are more than 100,000 matches. Only the first ones are marked."
                    )
                    .into(),
                );
            }
        }
        notes
    }

    pub fn due(&self) -> Option<Instant> {
        let job = self.search.as_ref()?.job.as_ref();
        job.map(|job| job.due)
    }

    /// It may be looked through by now.
    pub fn tick(&mut self, now: Instant) -> Did {
        let Some(search) = &mut self.search else {
            return Did::Nothing;
        };
        match search.job.as_mut().and_then(|job| job.get(now)) {
            Some(found) => {
                search.job = None;
                self.found(found.unwrap_or_default())
            }
            None => Did::Nothing,
        }
    }

    // ---- how that is seen ----

    /// What is behind that part of the text, and the colour of its letters there: what is selected, and what is found.
    pub fn marks(&self, part: &Range<usize>, look: &Look) -> Vec<Mark> {
        let mut marks = Vec::new();
        let picked = self.picked.map(Picked::range).unwrap_or_default();
        if let Some(search) = &self.search {
            let (back, text, edge) = found(look);
            let within = search.found.within(part);
            for one in within.filter_map(|n| search.found.get(n)) {
                // What is selected goes over it.
                let ends = [
                    one.start..one.end.min(picked.start.max(one.start)),
                    one.start.max(picked.end.min(one.end))..one.end,
                ];
                let ends = if picked.is_empty() {
                    &[one][..]
                } else {
                    &ends[..]
                };
                for at in ends.iter().filter(|at| !at.is_empty()) {
                    marks.push(Mark {
                        at: at.clone(),
                        back,
                        text,
                        edge: Some(edge),
                    });
                }
            }
        }
        let at = picked.start.max(part.start)..picked.end.min(part.end);
        if at.start < at.end {
            let n = marks.partition_point(|mark| mark.at.start < at.start);
            let mark = Mark {
                at,
                back: Some(look.on),
                text: look.on_on,
                edge: None,
            };
            marks.insert(n, mark);
        }
        marks
    }
}

/// What is selected and found in a part of the text that is drawn by itself.
#[derive(Clone, Copy)]
pub struct Over<'a> {
    pub seek: &'a Seek,
    /// Where that part begins. Whoever draws it counts from there.
    pub from: usize,
}

impl Over<'_> {
    pub fn marks(&self, part: &Range<usize>, look: &Look) -> Vec<Mark> {
        let from = self.from;
        let part = from + part.start..from + part.end;
        let mut marks = self.seek.marks(&part, look);
        // One may begin before that part, or end after it, and what is selected may leave some that is all before it.
        marks.retain(|mark| mark.at.end > from);
        for mark in &mut marks {
            mark.at = mark.at.start.max(from) - from..mark.at.end - from;
        }
        marks
    }

    /// Whether what is at that place is selected, which may have no width.
    pub fn has(&self, at: usize) -> bool {
        let picked = self.seek.picked.map(Picked::range);
        picked.is_some_and(|picked| picked.contains(&(self.from + at)))
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use preview_window::look::LIGHT;

    use super::*;

    #[test]
    fn what_is_found_before_a_part_is_not_in_it() {
        let reading = Reading::new("abcdefghij".into(), &[], &Default::default());
        let mut seek = Seek::of(&reading);
        seek.open(0);
        seek.written("abcdef");
        // What is short is looked through at once.
        let since = Instant::now();
        while seek.due().is_some() {
            assert!(since.elapsed() < Duration::from_secs(9));
            seek.tick(Instant::now());
            std::thread::sleep(Duration::from_millis(1));
        }
        // It leaves some of what is found on both of its sides.
        seek.pick(1, 2);
        let over = |from| Over { seek: &seek, from };
        let marks = |from| {
            let marks = over(from).marks(&(0..4), &LIGHT);
            marks
                .into_iter()
                .map(|mark| (mark.at.start, mark.at.end))
                .collect::<Vec<_>>()
        };
        assert_eq!(marks(3), [(0, 3)]);
        assert_eq!(marks(0), [(0, 1), (1, 2), (2, 6)]);
        assert_eq!(marks(2), [(0, 4)]);
        assert!(marks(6).is_empty());
    }

    #[test]
    fn what_is_not_seen_is_neither_found_nor_copied() {
        let reading = |text: &str| Reading::new(text.into(), &[], &Default::default());
        let mut seek = Seek::of(&reading("a [cat] b cat [cat] cat"));
        seek.open(0);
        seek.written("cat");
        assert_eq!(seek.search.as_ref().unwrap().found.len(), 4);
        seek.all();
        // The first of the two is a picture by now, and the other one is told more of.
        let now = reading("a [cat] b cat [cat: gone] cat");
        let to = |at: usize| if at >= 19 { at + 6 } else { at };
        let hidden: Vec<_> = std::iter::once(2..7).collect();
        seek.renew(&now, hidden.clone(), to);
        let found = &seek.search.as_ref().unwrap().found;
        let all: Vec<_> = (0..found.len()).filter_map(|n| found.get(n)).collect();
        assert_eq!(all, [10..13, 15..18, 26..29]);
        assert_eq!(seek.picked().unwrap().range(), 0..29);
        let Did::Copy(text, _) = seek.copy() else {
            panic!("nothing is copied");
        };
        assert_eq!(text, "a  b cat [cat: gone] cat");
        for (part, is) in [(3..6, None), (0..4, Some("a ")), (5..9, Some(" b"))] {
            seek.pick(part.start, part.end);
            let copied = match seek.copy() {
                Did::Copy(text, _) => Some(text),
                _ => None,
            };
            assert_eq!(copied.as_deref(), is, "{part:?}");
        }
        // The same once more changes nothing.
        seek.renew(&now, hidden, |_| panic!("it is the same"));
    }
}
