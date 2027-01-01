//! A document in a window: typeset, or as it is written.
//!
//! The text of the file is there first, and is what is seen whenever there is nothing better: the process that takes the
//! document apart may be ended at any time, and has nothing then that is missed. Most documents are typeset before anybody
//! would see that text, so it is not shown for as long as that takes.

use std::any::Any;
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::ops::Range;
use std::time::{Duration, Instant};

use lang::{tr, trf, Text};
use preview_text::body::{was_raw, Body as Raw, SIZE};
use preview_text::job::Job;
use preview_text::seek::Seek;
use preview_window::body::{
    self, Area, Did, Field, Go, Hand, Held, Menu, Motion, New, Own, Script, Side, OWN,
};
use preview_window::look::Color;
use preview_window::Painter;
use safe_read::{Answer, Ask, Book, Content, Failed, Reason};

use crate::decoder::{ask, EXTENSIONS, TIME};
use crate::document::{Block, Kind};
use crate::pack::unpack;
use crate::parse::LONGEST;
use crate::plain::Plain;
use crate::shot::Why;
use crate::view::{Ready, View};

/// So long nothing is seen but an empty page, and then the text as it is written.
const PATIENCE: Duration = Duration::from_millis(400);
/// No further is the mouse moved by who only clicks, in units.
const STILL: f32 = 4.0;
/// Between two looks at whether something came.
const SOON: Duration = Duration::from_millis(10);

const WORKING: Text = Text::new("正在排版…", "Formatting…");
const MEANWHILE: Text = Text::new(
    "正在排版，先显示原始文字",
    "Formatting… The source is shown for now.",
);
const RAW: Text = Text::new("原始文字", "Source");
const SET: Text = Text::new("排版", "Formatted");

/// The buttons of what is typeset, after the one for the other way: smaller, larger, as it is, and the encoding. Then what is
/// looked for, and to copy.
const ENCODING_OF_SET: usize = 4;
const SEARCH: usize = 5;
const COPY: usize = 6;

/// The headings, beside the document.
const SIDE: Text = Text::new("目录", "Table of Contents");
const LIKING: &str = "markdown.side";
/// In units: how wide that is, how high each of them, and how much further to the right the ones in it are.
const WIDE: i32 = 240;
const ENTRY: f32 = 36.0;
const DEEPER: f32 = 14.0;
/// No more of them are there.
const HEADINGS: usize = 2_000;
/// No more of one is written beside it.
const HINT: usize = 2_000;

struct Work {
    since: Instant,
    ask: Ask,
    job: Option<Job<Result<Ready, Plain>>>,
    /// The person reads another language since it was begun: some of what comes may be in the one before.
    is_reworded: bool,
}

pub struct Body {
    raw: Raw,
    book: Option<Book>,
    /// The person wants to see it as it is written.
    is_raw: bool,
    view: Option<View>,
    /// How many there were, for whoever has something of the last one.
    views: u64,
    /// The headings there was no room for in the list.
    short: RefCell<BTreeSet<usize>>,
    /// The mouse went down there, and did not move since.
    down: Option<(f32, f32)>,
    /// Why it is not typeset.
    plain: Option<Plain>,
    work: Option<Work>,
    made: Instant,
    /// The text was seen because there was nothing else yet.
    is_late: bool,
    /// Which of the two was moved since the other one was where it is.
    raw_moved: bool,
    view_moved: bool,
    /// Where it is to be once it is typeset.
    start: Option<usize>,
    look: Instant,
}

/// Whether a file with this name is shown here.
pub fn is_markdown(new: &New) -> bool {
    let name = new.name.to_string_lossy();
    let extension = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
    new.content.format.is_none() && extension.is_some_and(|e| EXTENSIONS.contains(&&*e))
}

/// What a window makes of a document.
pub fn make(new: &New) -> Box<dyn body::Body> {
    Box::new(Body::new(new))
}

impl Body {
    fn new(new: &New) -> Body {
        let kept = new.kept.filter(|_| new.again).and_then(was_raw);
        let mut body = Body {
            raw: Raw::of(new),
            book: None,
            is_raw: kept.is_some_and(|(is_raw, _)| is_raw),
            view: None,
            views: 0,
            short: RefCell::default(),
            down: None,
            plain: None,
            work: None,
            made: Instant::now(),
            is_late: false,
            raw_moved: false,
            view_moved: false,
            start: kept.map(|(_, line)| line),
            look: Instant::now(),
        };
        body.take(new.content);
        body
    }

    /// What there is of the file by now.
    fn take(&mut self, content: &Content) {
        let bytes = content.parts.iter().map(|part| part.len() as u64).sum();
        let said = content.partial.and_then(|p| p.total);
        if self.plain.is_some() || self.book.is_some() {
            return;
        }
        if said.unwrap_or(0).max(bytes) > LONGEST {
            self.plain = Some(Plain::Size);
        } else if !content.coming {
            match &content.book {
                Some(book) => {
                    book.may_grow();
                    self.book = Some(book.clone());
                    self.begin();
                }
                None => self.plain = Some(Plain::Part),
            }
        }
    }

    /// Has it taken apart in the encoding the person wants.
    fn begin(&mut self) {
        let Some(book) = &self.book else {
            return;
        };
        let ask = ask(self.raw.chosen());
        let since = Instant::now();
        self.look = since + SOON;
        // The text that is seen for that stays until there is something else.
        self.is_late |= self.plain.take().is_some();
        self.work = Some(Work {
            since,
            ask: ask.clone(),
            job: None,
            is_reworded: false,
        });
        // What is wanted already would not be asked for again, and another answer is wanted all the same.
        book.want(Vec::new());
        book.want(vec![ask]);
    }

    /// Where the person is by now, or is to be: whatever is still seen may have been moved since something else was asked for.
    fn place(&mut self) -> Option<usize> {
        let start = self.start.take();
        if self.raw_moved {
            return Some(self.raw.top());
        }
        let view = self.view.as_ref().filter(|_| self.view_moved);
        view.map(View::line).or(start)
    }

    fn end(&mut self, plain: Plain) -> Did {
        let line = self.place();
        if let Some(view) = self.view.as_mut().filter(|view| view.seek.is_open()) {
            self.raw.take_over(&mut view.seek);
        }
        (self.work, self.view, self.plain) = (None, None, Some(plain));
        if let Some(line) = line.filter(|_| !self.raw_moved) {
            self.raw.go_to(line);
        }
        if let Some(book) = &self.book {
            // Whoever is at it still is ended for that.
            book.want(Vec::new());
        }
        Did::Aloud(plain.text().into())
    }

    fn set(&mut self, ready: Ready) -> Did {
        let mut view = View::new(ready);
        let line = self.place();
        if let Some(line) = line {
            view.go_to(line);
        }
        // What is looked for is looked for in this from now on.
        let first = view.first();
        match &mut self.view {
            Some(before) => before.seek.hand_over(&mut view.seek, first),
            None if !self.is_raw => self.raw.hand_over(&mut view.seek, first),
            None => {}
        }
        view.seek(|_, _| Did::Nothing);
        if self.work.take().is_some_and(|work| work.is_reworded) {
            view.language();
        }
        self.view = Some(view);
        self.views += 1;
        self.short.borrow_mut().clear();
        // The text need not have been where this is.
        self.view_moved = line.is_some() && !self.raw_moved;
        self.raw_moved = false;
        Did::Redraw
    }

    /// The same for the pictures of what is seen, and asks for those that are wanted next.
    fn pictures(&mut self, now: Instant) -> Did {
        // While the document itself is made nothing else is.
        let (Some(view), Some(book), None) = (&mut self.view, &self.book, &self.work) else {
            return Did::Nothing;
        };
        if view.is_over() && view.due().is_none() {
            return Did::Nothing;
        }
        let mut is_other = false;
        while let Some(answer) = book.next() {
            is_other |= view.hear(answer, now);
        }
        match book.is_over() {
            Some(None) => view.no_more(Why::Changed, now),
            Some(Some(Reason::TooLarge { .. })) => view.no_more(Why::Memory, now),
            Some(Some(_)) => view.no_more(Why::Broke, now),
            None => {}
        }
        if let Some(asks) = view.wants(now) {
            book.want(asks);
            self.look = now + SOON;
        }
        is_other |= view.tick(now);
        if self.look <= now {
            self.look = now + SOON;
        }
        if is_other {
            Did::Redraw
        } else {
            Did::Nothing
        }
    }

    /// Looks for what was asked for.
    fn listen(&mut self, now: Instant) -> Did {
        if self.work.is_none() {
            return self.pictures(now);
        }
        let (Some(work), Some(book)) = (&mut self.work, &self.book) else {
            return Did::Nothing;
        };
        if now >= work.since + TIME {
            return self.end(Plain::Time);
        }
        while let Some(answer) = book.next() {
            if answer.ask.as_ref() != Some(&work.ask) {
                continue;
            }
            let Answer { parts, failed, .. } = answer;
            match failed {
                None => {
                    work.job = Some(Job::new(move |stop| {
                        let read = unpack(&parts.concat());
                        drop(parts);
                        match read {
                            Ok(document) => Ready::new(document, stop).map(Ok),
                            Err(plain) => Some(Err(plain)),
                        }
                    }));
                }
                Some(Failed::Late) => return self.end(Plain::Time),
                Some(Failed::Memory) => return self.end(Plain::Memory),
                Some(Failed::Broke) => return self.end(Plain::Broken),
            }
        }
        if let Some(done) = work.job.as_mut().and_then(|job| job.get(now)) {
            return match done {
                Some(Ok(ready)) => self.set(ready),
                Some(Err(plain)) => self.end(plain),
                None => self.end(Plain::Broken),
            };
        }
        if work.job.is_none() {
            match book.is_over() {
                // The file is another one by now.
                Some(None) => return self.end(Plain::Part),
                Some(Some(Reason::TooLarge { .. })) => return self.end(Plain::Memory),
                Some(Some(_)) => return self.end(Plain::Broken),
                None => {}
            }
        }
        self.look = now + SOON;
        Did::Nothing
    }

    /// The text as it is written is what is seen.
    fn shows_raw(&self) -> bool {
        self.is_raw || self.plain.is_some() || self.view.is_none() && self.is_late
    }

    fn size(&self) -> f32 {
        SIZE * self.raw.percent() / 100.0
    }

    /// To the other way, where the person is in this one.
    fn turn(&mut self) -> Did {
        if let Some(plain) = self.plain {
            return Did::Say(plain.text().into());
        }
        // From the one that is seen, which may be the text only because there is nothing else yet.
        self.is_raw = !self.shows_raw();
        let Some(view) = &mut self.view else {
            // What is seen meanwhile stays.
            self.is_late = true;
            let says = if self.is_raw { RAW } else { WORKING };
            return Did::Say(says.into());
        };
        // What is looked for in the one is not in the other.
        if self.is_raw {
            view.seek.close();
            // Whoever only had a look at the other one is where they were.
            if self.view_moved {
                self.raw.go_to(view.line());
            }
        } else {
            body::Body::close_layer(&mut self.raw);
            if self.raw_moved {
                view.go_to(self.raw.top());
            }
        }
        (self.raw_moved, self.view_moved) = (false, false);
        if self.start.is_some() {
            self.start = Some(self.line_seen());
        }
        Did::Aloud(if self.is_raw { RAW } else { SET }.into())
    }

    /// What is typeset, if that is what is seen.
    fn set_seen(&self) -> Option<&View> {
        self.view.as_ref().filter(|_| !self.shows_raw())
    }

    /// Does something with that, which has it be somewhere else.
    fn in_view(&mut self, what: impl FnOnce(&mut View) -> Did) -> Did {
        if self.shows_raw() {
            return Did::Nothing;
        }
        let Some(view) = &mut self.view else {
            return Did::Nothing;
        };
        self.view_moved = true;
        what(view)
    }

    /// Those that are in the list.
    fn headings(&self) -> &[u32] {
        let all = self.set_seen().map(|view| &view.flow.document.headings[..]);
        let all = all.unwrap_or_default();
        &all[..all.len().min(HEADINGS)]
    }

    /// The level of a heading, and what is read of it, up to about so many bytes.
    fn heading(&self, n: usize, most: usize) -> Option<(u8, String)> {
        let block = *self.headings().get(n)?;
        let flow = &self.set_seen()?.flow;
        let Block::Leaf(leaf) = flow.document.blocks.get(block as usize)? else {
            return None;
        };
        let Kind::Heading(level) = leaf.kind else {
            return None;
        };
        let range = leaf.text.start as usize..leaf.text.end as usize;
        let is_cut = range.len() > most;
        let read = |range| flow.reading.letters().text(range, most);
        // Of a picture only what it is called.
        let mut text = String::new();
        let mut from = range.start;
        let after = flow
            .pictures
            .partition_point(|p| (p.at.start as usize) < from);
        for said in &flow.pictures[after..] {
            if said.at.start as usize >= range.end || text.len() > most {
                break;
            }
            text += &read(from..said.at.start as usize);
            text += &read(said.called.start as usize..said.called.end as usize);
            from = said.at.end as usize;
        }
        text += &read(from..range.end);
        if text.contains('\n') {
            text = text.replace('\n', " ");
        }
        if is_cut {
            text.push('…');
        }
        Some((level, text))
    }

    /// The first line that is seen, whichever way.
    fn line_seen(&self) -> usize {
        match &self.view {
            Some(view) if !self.shows_raw() => view.line(),
            _ => self.raw.top(),
        }
    }
}

/// What the text says of its buttons, which come after the one for the other way.
fn after(did: Did) -> Did {
    match did {
        Did::Menu(menu) => Did::Menu(Menu {
            button: menu.button + 1,
            ..menu
        }),
        did => did,
    }
}

impl body::Body for Body {
    fn draw(&self, to: &Painter, area: Area) {
        if self.shows_raw() {
            self.raw.draw(to, area);
        } else if let Some(view) = &self.view {
            view.draw(to, area, self.size());
        }
    }

    fn says(&self) -> String {
        let says = if self.shows_raw() {
            self.raw.says()
        } else if self.view.is_none() {
            return WORKING.into();
        } else {
            let (line, lines) = (self.line_seen() + 1, self.raw.lines());
            let encoding = self.raw.encoding();
            let percent = self.raw.percent();
            let mut says = vec![trf!(
                "第 {line} 行起，共 {lines} 行",
                "From line {line} of {lines}"
            )];
            let seek = self.view.as_ref().map(|view| &view.seek);
            let more = seek.map(|seek| [seek.says_picked(), seek.says()]);
            says.extend(more.into_iter().flatten().flatten());
            says.push(trf!("编码 {encoding}", "Encoding {encoding}"));
            says.push(format!("{percent}%"));
            preview_window::sentences(says)
        };
        let way = if self.shows_raw() { RAW } else { SET };
        safe_read::sentences(&way, &says)
    }

    fn script(&self) -> Option<Script> {
        if self.shows_raw() {
            return self.raw.script();
        }
        self.view.as_ref().map(View::script)
    }

    fn go(&mut self, part: Range<usize>, how: Go) -> Did {
        if !self.shows_raw() {
            return self.in_view(|view| {
                if matches!(how, Go::Focus | Go::Follow) {
                    return view.go_link(&part, how == Go::Follow);
                }
                view.go(part, how);
                Did::Redraw
            });
        }
        self.raw_moved = true;
        self.raw.go(part, how)
    }

    fn at(&self, to: &Painter, point: (f32, f32)) -> Option<usize> {
        match self.set_seen() {
            Some(view) => Some(view.at(point)),
            None => self.raw.at(to, point).filter(|_| self.shows_raw()),
        }
    }

    fn leads(&self, point: (f32, f32)) -> Option<String> {
        self.set_seen()?.leads(point)
    }

    fn tab(&mut self, back: bool, enters: bool) -> Did {
        if self.shows_raw() {
            return Did::Nothing;
        }
        let view = self.view.as_mut();
        if view.is_some_and(|view| view.tab(back, enters)) {
            self.view_moved = true;
            Did::Redraw
        } else {
            Did::Nothing
        }
    }

    fn held(&self) -> Option<Held> {
        self.set_seen()?.held()
    }

    fn enter(&mut self) -> Did {
        self.in_view(|view| view.enter().unwrap_or(Did::Nothing))
    }

    fn places(&self, to: &Painter, part: Range<usize>) -> Vec<Area> {
        if self.shows_raw() {
            return self.raw.places(to, part);
        }
        self.view.as_ref().map_or(Vec::new(), |v| v.areas(&part))
    }

    fn measure(&mut self, to: &Painter) {
        let size = self.size();
        if self.shows_raw() {
            self.raw.measure(to);
        } else if let Some(view) = &mut self.view {
            view.measure(to, size);
        }
    }

    fn more(&mut self, content: &Content) {
        self.raw.more(content);
        self.take(content);
    }

    fn moved(&mut self, motion: Motion) -> Did {
        if self.shows_raw() {
            self.raw_moved = true;
            return self.raw.moved(motion);
        }
        let Some(view) = &mut self.view else {
            return Did::Nothing;
        };
        self.view_moved = true;
        view.moved(motion);
        Did::Redraw
    }

    fn stretch(&mut self, motion: Motion) -> Did {
        if self.shows_raw() {
            self.raw_moved = true;
            return self.raw.stretch(motion);
        }
        self.in_view(|view| {
            view.stretch(motion);
            Did::Redraw
        })
    }

    fn hand(&mut self, hand: Hand) -> Did {
        let is_zoom = matches!(hand, Hand::Wheel { ctrl: true, .. } | Hand::Pinch { .. });
        if self.shows_raw() {
            self.raw_moved |= !is_zoom;
            return self.raw.hand(hand);
        }
        if is_zoom {
            return self.raw.hand(hand);
        }
        let was = match hand {
            Hand::Down(x, y) => self.down.replace((x, y)),
            // A hand is never quite still.
            Hand::Move(x, y) if self.down.is_some_and(|(a, b)| (x - a).hypot(y - b) < STILL) => {
                return Did::Nothing;
            }
            _ => self.down.take(),
        };
        let Some(view) = &mut self.view else {
            return Did::Nothing;
        };
        let has = view.hand(hand);
        match (hand, was) {
            // Let go of where it went down: that is what a link is for.
            (Hand::Up, Some(point)) => {
                return self.in_view(|view| view.click(point).unwrap_or(Did::Nothing));
            }
            _ if !has => return Did::Nothing,
            _ => {}
        }
        self.view_moved = true;
        Did::Redraw
    }

    fn scrolled(&mut self, by: f32) -> Did {
        if self.shows_raw() {
            self.raw_moved = true;
            return self.raw.scrolled(by);
        }
        let Some(view) = &mut self.view else {
            return Did::Nothing;
        };
        self.view_moved = true;
        view.by(by);
        Did::Redraw
    }

    fn typed(&mut self, key: char, ctrl: bool) -> Did {
        match key {
            'R' if !ctrl => self.turn(),
            '+' | '-' | '0' => self.raw.typed(key, ctrl),
            _ if self.shows_raw() => self.raw.typed(key, ctrl),
            'F' if ctrl => self.in_view(|view| view.seek(Seek::open)),
            'A' if ctrl => self.in_view(|view| view.seek.all()),
            'C' if ctrl => {
                // As the lines of the file end.
                let end = self.raw.end();
                let view = self.view.as_mut();
                view.map_or(Did::Nothing, |view| {
                    view.seek.end = end;
                    view.seek.copy()
                })
            }
            _ => Did::Nothing,
        }
    }

    fn buttons(&self) -> Vec<Own> {
        let own = |name: String, sign, on| Own { name, sign, on };
        let turns = match self.plain {
            Some(plain) => own(
                trf!(
                    "不能切换到排版：{}",
                    "Can’t show it formatted. {}",
                    plain.text()
                ),
                "\u{E8A5}",
                false,
            ),
            None if self.shows_raw() => own(trf!("{SET}（R）", "{SET} (R)"), "\u{E8A5}", false),
            None => own(trf!("{RAW}（R）", "{RAW} (R)"), "\u{E943}", false),
        };
        let raw = self.raw.buttons();
        let rest = if self.shows_raw() {
            raw
        } else {
            // Not those for its lines. Whether something is looked for is another matter in each of the two.
            let mut rest: Vec<_> = raw.into_iter().skip(2).collect();
            rest[SEARCH - 1].on = self.layer();
            rest
        };
        std::iter::once(turns).chain(rest).collect()
    }

    fn writes_for(&self, button: usize) -> bool {
        if self.shows_raw() {
            button > 0 && self.raw.writes_for(button - 1)
        } else {
            button == SEARCH
        }
    }

    fn press(&mut self, button: usize) -> Did {
        match button {
            0 => self.turn(),
            _ if self.shows_raw() && button >= OWN => self.raw.press(button),
            _ if self.shows_raw() => after(self.raw.press(button - 1)),
            // Those the text has after the ones for its lines.
            1..=ENCODING_OF_SET => match self.raw.press(button + 1) {
                Did::Menu(menu) => Did::Menu(Menu { button, ..menu }),
                did => did,
            },
            SEARCH => self.typed('F', true),
            COPY => self.typed('C', true),
            _ => self.in_view(|view| view.seek(|seek, first| seek.press(button, first))),
        }
    }

    fn chose(&mut self, choice: usize) -> Did {
        let line = self.line_seen();
        let did = self.raw.chose(choice);
        if self.book.is_some() {
            // What is seen stays until there is something else, and both are where it is.
            match &mut self.view {
                Some(view) if self.is_raw => view.go_to(line),
                _ => self.raw.go_to(line),
            }
            self.start = Some(line);
            (self.raw_moved, self.view_moved) = (false, false);
            self.begin();
        }
        did
    }

    fn field(&self) -> Option<Field> {
        match self.set_seen() {
            Some(view) => view.seek.field(),
            None => self.raw.field().filter(|_| self.shows_raw()),
        }
    }

    fn written(&mut self, text: &str) -> Did {
        if !self.shows_raw() {
            return self.in_view(|view| view.seek(|seek, _| seek.written(text)));
        }
        self.raw_moved = true;
        self.raw.written(text)
    }

    fn find(&mut self, back: bool) -> Did {
        if !self.shows_raw() {
            return self.in_view(|view| view.seek(|seek, first| seek.find(back, first)));
        }
        self.raw_moved = true;
        self.raw.find(back)
    }

    fn layer(&self) -> bool {
        match self.set_seen() {
            Some(view) => view.seek.is_open(),
            None => self.shows_raw() && self.raw.layer(),
        }
    }

    fn close_layer(&mut self) {
        if self.shows_raw() {
            self.raw.close_layer();
        } else if let Some(view) = &mut self.view {
            view.seek.close();
        }
    }

    fn side(&self) -> Option<Side> {
        let headings = self.headings().len();
        let not = match &self.view {
            _ if self.shows_raw() => Some(tr!(
                "显示原始文字时没有目录",
                "The table of contents isn’t available while the source is shown"
            )),
            None => Some(tr!(
                "还在排版，目录稍后才有",
                "The table of contents will be available after formatting"
            )),
            Some(_) if headings == 0 => Some(tr!(
                "这份文档没有标题，没有目录可显示",
                "This document has no headings, so there’s no table of contents"
            )),
            Some(_) => None,
        };
        Some(Side {
            name: SIDE.s(),
            liking: LIKING,
            width: WIDE,
            entry: ENTRY,
            count: headings,
            now: None,
            news: self.views,
            not: not.map(Into::into),
            calls: true,
        })
    }

    fn entry(&self, n: usize) -> String {
        let heading = self.heading(n, HINT);
        heading.map_or(String::new(), |(_, text)| text)
    }

    fn level(&self, n: usize) -> Option<u32> {
        self.heading(n, 0).map(|(level, _)| level.into())
    }

    fn hint(&self, n: usize) -> Option<String> {
        let is_short = self.short.borrow().contains(&n);
        is_short.then(|| self.entry(n))
    }

    fn draw_entry(&self, to: &Painter, n: usize, area: Area, with: Color) {
        let Some((level, text)) = self.heading(n, HINT) else {
            return;
        };
        let deep = f32::from(level - 1) * DEEPER + DEEPER / 2.0;
        let area = Area {
            x: area.x + deep,
            w: area.w - deep - DEEPER / 2.0,
            ..area
        };
        let mut short = self.short.borrow_mut();
        if to.short(&text, with, area) {
            short.insert(n);
        } else {
            short.remove(&n);
        }
    }

    fn pick(&mut self, n: usize) -> Did {
        let Some(block) = self.headings().get(n).copied() else {
            return Did::Nothing;
        };
        self.in_view(|view| {
            view.jump_to(block as usize);
            Did::Redraw
        })
    }

    fn line(&self) -> String {
        if self.shows_raw() {
            return self.raw.line();
        }
        if self.view.is_none() {
            return WORKING.into();
        }
        let (line, lines) = (self.line_seen() + 1, self.raw.lines());
        let encoding = self.raw.encoding();
        let percent = self.raw.percent();
        trf!(
            "第 {line} / {lines} 行 · {encoding} · {percent}%",
            "Line {line} of {lines} · {encoding} · {percent}%"
        )
    }

    fn language(&mut self) {
        body::Body::language(&mut self.raw);
        if let Some(view) = &mut self.view {
            view.language();
        }
        if let Some(work) = &mut self.work {
            work.is_reworded = true;
        }
    }

    fn notes(&self) -> Vec<String> {
        let mut notes = Vec::new();
        // The one is where the other was, so that nothing else moves.
        if let Some(plain) = self.plain {
            notes.push(plain.text().into());
        } else if self.view.is_none() && self.is_late && !self.is_raw {
            notes.push(MEANWHILE.into());
        }
        if self.shows_raw() {
            notes.extend(self.raw.notes());
        } else {
            notes.extend(self.raw.broken().map(String::from));
            if let Some(view) = &self.view {
                let all = view.flow.document.headings.len();
                if all > HEADINGS {
                    notes.push(trf!(
                        zh: ("目录只列出前 2,000 个标题，共 {all} 个"),
                        en: (
                            "The table of contents lists the first 2,000 of {} headings.",
                            lang::grouped(&all.to_string())
                        ),
                    ));
                }
                notes.extend(view.seek.notes());
            }
        }
        notes
    }

    fn due(&self) -> Option<Instant> {
        let is_waiting = self.view.is_none() && self.plain.is_none() && !self.is_late;
        let view = self.view.as_ref();
        let all = [
            self.raw.due(),
            view.and_then(|view| view.seek.due()),
            view.and_then(|view| view.pull),
            (self.work.is_some() || view.is_some_and(View::waits)).then_some(self.look),
            view.filter(|_| self.work.is_none()).and_then(View::due),
            is_waiting.then(|| self.made + PATIENCE),
        ];
        all.into_iter().flatten().min()
    }

    fn tick(&mut self, now: Instant) -> Did {
        let mut raw = self.raw.tick(now);
        if let Some(view) = &mut self.view {
            let is_pulled = view.pulled(now);
            match view.seek(|seek, _| seek.tick(now)) {
                Did::Nothing if is_pulled => raw = Did::Redraw,
                Did::Nothing => {}
                did => raw = did,
            }
        }
        let heard = self.listen(now);
        let mut is_late = false;
        if self.view.is_none() && !self.is_late && now >= self.made + PATIENCE {
            (self.is_late, is_late) = (true, true);
        }
        match (heard, raw) {
            (Did::Nothing, Did::Nothing) if is_late => Did::Redraw,
            (Did::Nothing, raw) => raw,
            (Did::Redraw, raw @ (Did::Say(_) | Did::Aloud(_))) => raw,
            (heard, _) => heard,
        }
    }

    fn keep(&self) -> Option<Box<dyn Any>> {
        let line = (!self.shows_raw()).then(|| self.line_seen());
        // One that never came to be seen is to be where it was to be.
        let line = line.or(self.start.filter(|_| !self.raw_moved));
        Some(self.raw.keep_as(line, self.is_raw))
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::sync::Arc;

    use preview_text::encoding::Encoding;
    use preview_window::body::Body as _;
    use preview_window::desk::Likings;

    use super::*;
    use crate::pack::pack;
    use crate::read;

    /// What the person does and what comes of it, without the process that reads.
    struct Test {
        body: Body,
        book: Book,
    }

    fn content(text: &[u8], book: Option<&Book>) -> Content {
        Content {
            parts: vec![Arc::from(text)],
            book: book.cloned(),
            ..Content::default()
        }
    }

    impl Test {
        fn again(text: &str, kept: Option<&dyn Any>, again: bool) -> Test {
            let book = Book::by_hand(|| {});
            let new = New {
                content: &content(text.as_bytes(), Some(&book)),
                name: OsStr::new("a.md"),
                likings: &Likings::default(),
                kept,
                again,
                beside: false,
            };
            let mut body = Body::new(&new);
            // Its lines are known, and it still waits for the rest.
            for _ in 0..2_000 {
                body.raw.tick(Instant::now());
                if body.raw.is_read() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            assert!(body.raw.is_read());
            Test { body, book }
        }

        fn new(text: &str) -> Test {
            Test::again(text, None, false)
        }

        fn set(text: &str) -> Test {
            let mut test = Test::new(text);
            test.says(text);
            test
        }

        fn answer(&self, parts: Vec<Arc<[u8]>>, failed: Option<Failed>) {
            let ask = self.book.wanted().pop();
            assert!(ask.is_some(), "it was asked for");
            self.book.put(Answer { ask, parts, failed });
        }

        /// The other process says what is in that.
        fn says(&mut self, text: &str) -> Did {
            let by = Instant::now() + Duration::from_secs(9);
            let said = pack(&read(text, text.len() as u64, by));
            self.answer(vec![said.into()], None);
            while self.body.work.is_some() {
                let did = self.body.tick(Instant::now());
                if self.body.work.is_none() {
                    return did;
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            panic!("it was not asked for");
        }

        fn fails(&mut self, how: Failed) -> Did {
            self.answer(Vec::new(), Some(how));
            self.body.tick(Instant::now())
        }

        fn first_button(&self) -> String {
            self.body.buttons()[0].name.clone()
        }
    }

    /// A thousand lines, of which each second one is a paragraph.
    fn long() -> String {
        (0..500).map(|n| format!("第 {n} 段\n\n")).collect()
    }

    #[test]
    fn a_document_is_typeset_as_soon_as_it_is_there() {
        let mut test = Test::new("# a\n\nb\n");
        assert!(!test.body.shows_raw() && test.body.view.is_none());
        assert_eq!(test.body.line(), WORKING);
        assert!(test.body.notes().is_empty());
        assert!(test.body.due().is_some());
        assert_eq!(test.says("# a\n\nb\n"), Did::Redraw);
        assert!(!test.body.shows_raw() && test.body.view.is_some());
        assert!(test.body.notes().is_empty());
        assert!(test.body.says().starts_with("排版。第 1 行起，共 "));
        assert_eq!(test.first_button(), "原始文字（R）");
        assert!(test.body.due().is_none(), "there is nothing to wait for");
        assert!(test.book.wanted().is_empty());
    }

    #[test]
    fn r_and_the_button_go_to_the_other_way_and_stay_near() {
        for by_key in [true, false] {
            let mut test = Test::set(&long());
            let body = &mut test.body;
            let turn = |body: &mut Body| {
                if by_key {
                    body.typed('R', false)
                } else {
                    body.press(0)
                }
            };
            body.view.as_mut().unwrap().go_to(500);
            body.view_moved = true;
            assert_eq!(turn(body), Did::Aloud(RAW.into()));
            assert!(body.shows_raw());
            assert_eq!(body.raw.top(), 500);
            assert_eq!(body.buttons()[0].name, "排版（R）");
            // Only looked at, so it is where it was.
            assert_eq!(turn(body), Did::Aloud(SET.into()));
            assert_eq!(body.line_seen(), 500);
            turn(body);
            body.raw.go_to(801);
            body.raw_moved = true;
            turn(body);
            assert!(body.line_seen().abs_diff(801) <= 1);
            assert_eq!(body.typed('R', true), Did::Nothing);
        }
    }

    #[test]
    fn only_what_is_looked_for_has_to_be_written() {
        let mut test = Test::set(&long());
        for is_raw in [false, true] {
            assert_eq!(test.body.shows_raw(), is_raw);
            let all = test.body.buttons().into_iter().enumerate();
            let writes = all.filter(|(n, _)| test.body.writes_for(*n));
            let writes: Vec<_> = writes.map(|(_, own)| own.name).collect();
            assert_eq!(writes, ["搜索（Ctrl+F）"]);
            test.body.typed('R', false);
        }
    }

    #[test]
    fn a_file_read_again_is_as_it_was_and_another_is_typeset() {
        let mut test = Test::set(&long());
        test.body.view.as_mut().unwrap().go_to(300);
        let kept = test.body.keep().unwrap();
        let mut again = Test::again(&long(), Some(&*kept), true);
        assert!(!again.body.is_raw);
        again.says(&long());
        assert_eq!(again.body.line_seen(), 300);

        test.body.view_moved = true;
        test.body.typed('R', false);
        let kept = test.body.keep().unwrap();
        let mut again = Test::again(&long(), Some(&*kept), true);
        assert!(again.body.shows_raw());
        assert_eq!(again.body.raw.top(), 300);
        assert_eq!(again.body.notes(), [""; 0], "that is what they want");
        again.says(&long());
        assert!(again.body.shows_raw());
        again.body.typed('R', false);
        assert_eq!(again.body.line_seen(), 300);

        let mut other = Test::again(&long(), Some(&*kept), false);
        assert!(!other.body.is_raw);
        other.says(&long());
        assert_eq!((other.body.shows_raw(), other.body.line_seen()), (false, 0));
    }

    #[test]
    fn whatever_goes_wrong_the_text_is_there_and_says_why() {
        for (how, plain) in [
            (Failed::Late, Plain::Time),
            (Failed::Memory, Plain::Memory),
            (Failed::Broke, Plain::Broken),
        ] {
            let mut test = Test::new(&long());
            assert_eq!(test.fails(how), Did::Aloud(plain.text().into()));
            assert!(test.body.shows_raw());
            assert_eq!(test.body.notes(), [plain.text()]);
            assert_eq!(
                test.first_button(),
                format!("不能切换到排版：{}", plain.text())
            );
            assert_eq!(test.body.press(0), Did::Say(plain.text().into()));
            assert_eq!(test.body.typed('R', false), Did::Say(plain.text().into()));
            assert!(test.body.shows_raw(), "it cannot be typeset");
            assert!(test.book.wanted().is_empty() && test.body.due().is_none());
        }
    }

    #[test]
    fn a_document_over_a_limit_says_which() {
        let deep = format!("{}a\n", "> ".repeat(33));
        let mut test = Test::new(&deep);
        assert_eq!(test.says(&deep), Did::Aloud(Plain::Blocks.text().into()));
        assert_eq!(test.body.notes(), [Plain::Blocks.text()]);
        let mut test = Test::new("a");
        test.answer(vec![Arc::from(&b"no document"[..])], None);
        while test.body.work.is_some() {
            test.body.tick(Instant::now());
        }
        assert_eq!(test.body.plain, Some(Plain::Broken));
    }

    #[test]
    fn what_was_cut_or_is_too_large_is_never_asked_for() {
        let likings = Likings::default();
        let make = |content: &Content| {
            Body::new(&New {
                content,
                name: OsStr::new("a.md"),
                likings: &likings,
                kept: None,
                again: false,
                beside: false,
            })
        };
        let body = make(&content(b"# a", None));
        assert_eq!(body.plain, Some(Plain::Part));
        let mut large = content(b"# a", None);
        large.coming = true;
        large.partial = Some(safe_read::Partial {
            shown: 3,
            total: Some(LONGEST + 1),
            unit: safe_read::Unit::Bytes,
            why: None,
        });
        let body = make(&large);
        assert_eq!(body.plain, Some(Plain::Size));
        assert!(body.shows_raw() && body.work.is_none());
        large.partial.as_mut().unwrap().total = Some(LONGEST);
        assert_eq!(make(&large).plain, None);
    }

    #[test]
    fn who_waits_sees_the_text_and_one_bar_in_one_place() {
        let mut test = Test::new(&long());
        let since = test.body.made;
        assert_eq!(test.body.tick(since + PATIENCE / 2), Did::Nothing);
        assert!(!test.body.shows_raw());
        assert_eq!(test.body.tick(since + PATIENCE), Did::Redraw);
        assert!(test.body.shows_raw() && test.body.view.is_none());
        assert_eq!(test.body.notes(), [MEANWHILE]);
        // They read on meanwhile, and are there still when it is typeset.
        test.body.raw.go_to(200);
        test.body.raw_moved = true;
        test.says(&long());
        assert!(!test.body.shows_raw());
        assert_eq!(test.body.line_seen(), 200);

        // Who wants it typeset has that as soon as it is, and who wants the text keeps it.
        for (presses, is_raw) in [(1, false), (2, false), (0, false)] {
            let mut test = Test::new(&long());
            test.body.tick(test.body.made + PATIENCE);
            for _ in 0..presses {
                assert_eq!(test.first_button(), "排版（R）");
                assert_eq!(test.body.press(0), Did::Say(WORKING.into()));
                assert!(test.body.shows_raw(), "there is nothing else yet");
            }
            test.says(&long());
            assert_eq!(test.body.shows_raw(), is_raw);
        }
        let mut test = Test::new(&long());
        assert_eq!(test.first_button(), "原始文字（R）");
        test.body.press(0);
        test.says(&long());
        assert!(test.body.shows_raw());

        let mut test = Test::new(&long());
        test.body.tick(test.body.made + PATIENCE);
        let since = test.body.work.as_ref().unwrap().since;
        let did = test.body.tick(since + TIME);
        assert_eq!(did, Did::Aloud(Plain::Time.text().into()));
        assert_eq!(test.body.notes(), [Plain::Time.text()]);
        assert!(test.book.wanted().is_empty(), "nobody is at it any more");
    }

    #[test]
    fn another_encoding_has_it_typeset_again_where_it_is() {
        let mut test = Test::set(&long());
        test.body.view.as_mut().unwrap().go_to(100);
        let Did::Menu(menu) = test.body.press(ENCODING_OF_SET) else {
            panic!("there is no menu");
        };
        assert_eq!(menu.button, ENCODING_OF_SET);
        test.body.chose(4);
        let chosen = test.body.raw.chosen().unwrap();
        assert_eq!(test.book.wanted(), [ask(Some(chosen))]);
        assert_ne!(ask(Some(chosen)), ask(None));
        assert!(!test.body.shows_raw(), "it stays until the other is there");
        test.says(&long());
        assert_eq!(test.body.line_seen(), 100);

        // They read on in what is still there meanwhile, in the one way or the other.
        for fails in [false, true] {
            for is_raw in [false, true] {
                let mut test = Test::set(&long());
                test.body.view.as_mut().unwrap().go_to(100);
                test.body.view_moved = true;
                test.body.chose(4);
                if is_raw {
                    test.body.typed('R', false);
                    assert_eq!(test.body.line_seen(), 100);
                    test.body.raw.go_to(300);
                    test.body.raw_moved = true;
                    test.body.typed('R', false);
                } else {
                    test.body.view.as_mut().unwrap().go_to(300);
                    test.body.view_moved = true;
                }
                if fails {
                    test.fails(Failed::Broke);
                } else {
                    test.says(&long());
                }
                assert_eq!(test.body.shows_raw(), fails);
                assert_eq!(test.body.line_seen(), 300, "{fails} {is_raw}");
            }
        }

        // From the text it was shown as instead there is no empty page.
        let mut test = Test::new(&long());
        test.fails(Failed::Broke);
        test.body.chose(4);
        assert!(test.body.shows_raw() && test.body.plain.is_none());
        assert_eq!(test.body.notes()[0], MEANWHILE);
        test.says(&long());
        assert!(!test.body.shows_raw());
    }

    #[test]
    fn both_ways_are_as_large() {
        let mut test = Test::set(&long());
        assert_eq!(test.body.size(), SIZE);
        test.body.typed('+', false);
        test.body.press(2);
        assert_eq!(test.body.raw.percent(), 140.0);
        assert!(test.body.line().ends_with("140%"));
        test.body.typed('R', false);
        assert!(test.body.line().contains("140%"));
        test.body.typed('-', false);
        test.body.typed('R', false);
        assert!(test.body.line().ends_with("120%"));
        test.body.press(3);
        assert_eq!(test.body.size(), SIZE);
    }

    #[test]
    fn a_name_tells_a_document() {
        let likings = Likings::default();
        for (name, is) in [
            ("a.md", true),
            ("A.MARKDOWN", true),
            ("b.mkd", true),
            ("md", false),
            ("a.md.txt", false),
            ("a.mdx", false),
        ] {
            let new = New {
                content: &content(b"a", None),
                name: OsStr::new(name),
                likings: &likings,
                kept: None,
                again: false,
                beside: false,
            };
            assert_eq!(is_markdown(&new), is, "{name}");
        }
        assert_eq!(Encoding::of_label(b""), None, "that asks to guess");
    }

    #[test]
    fn what_is_copied_is_what_is_seen_with_the_lines_ending_as_in_the_file() {
        let text = "# a *b*\r\n\r\n1. c [d](https://e.example/f)\r\n2. - [x] g\r\n\r\n\
            |h|i|\r\n|-|-|\r\n|j|![k](l.png)|\r\n\r\n```\r\nm\r\n\tn\r\n```\r\n";
        let mut test = Test::set(text);
        assert_eq!(
            test.body.typed('C', true),
            Did::Say("没有选取文字，剪贴板没有改变".into())
        );
        test.body.typed('A', true);
        let is = "a b\r\n1. c d\r\n2. ☑ g\r\nh\ti\r\nj\t[图片：k]\r\nm\r\n\tn";
        let copied = Did::Copy(is.into(), "已复制".into());
        assert_eq!(test.body.typed('C', true), copied);
        assert_eq!(test.body.press(COPY), copied);
        // And only what is picked, across what it is in.
        let script = test.body.script().unwrap();
        let end = script.letters.end();
        let find = |what: &str| {
            let found = script.letters.find(what, 0..end, false, true);
            found.unwrap()
        };
        let part = find("d").start..find("i").end;
        test.body.go(part, Go::Select);
        let copied = Did::Copy("d\r\n2. ☑ g\r\nh\ti".into(), "已复制".into());
        assert_eq!(test.body.typed('C', true), copied);
    }

    #[test]
    fn a_very_long_heading_is_said_as_far_as_it_goes() {
        let test = Test::set(&format!("# {}\n\n###### b\n", "字".repeat(9_000)));
        let entry = test.body.entry(0);
        assert!(
            entry.len() <= HINT + 8 && entry.ends_with("字…"),
            "{}",
            entry.len()
        );
        assert_eq!(
            (test.body.entry(1), test.body.level(1)),
            ("b".into(), Some(6))
        );
        assert_eq!(test.body.entry(2), "");
    }

    /// All that is written of it and around it.
    fn written(body: &Body) -> Vec<String> {
        let mut all = vec![body.says(), body.line()];
        all.extend(body.notes());
        all.extend(body.buttons().into_iter().map(|own| own.name));
        let side = body.side();
        all.extend(
            side.into_iter()
                .flat_map(|side| [side.name.to_string(), side.not.unwrap_or_default()]),
        );
        all
    }

    #[track_caller]
    fn is_english(body: &Body) {
        for text in written(body) {
            assert!(!lang::has_chinese(&text), "{text}");
        }
    }

    #[test]
    fn it_is_in_english_too() {
        lang::with(lang::Lang::En, || {
            let mut test = Test::new("# a\n\nb\n");
            is_english(&test.body);
            test.says("# a\n\nb\n");
            is_english(&test.body);
            assert!(test.body.says().starts_with("Formatted. From line 1 of "));
            assert_eq!(test.first_button(), "Source (R)");
            test.body.press(0);
            is_english(&test.body);
            assert!(test.body.says().starts_with("Source. "));
            for plain in [
                Plain::Size,
                Plain::Blocks,
                Plain::Inline,
                Plain::Cells,
                Plain::Links,
                Plain::Time,
                Plain::Memory,
                Plain::Broken,
                Plain::Part,
            ] {
                assert!(!lang::has_chinese(plain.text()));
            }
        });
    }

    #[test]
    fn what_is_written_of_a_picture_is_written_anew_in_another_language() {
        let mut test = Test::set("a ![b](https://c.example/d.png)\n");
        let view = test.body.view.as_mut().unwrap();
        assert!(view
            .flow
            .reading
            .text()
            .contains("[图片：b｜外部图片不会加载｜"));
        view.language();
        assert!(view.due().is_some(), "it is made again");
        let by = Instant::now() + Duration::from_secs(9);
        while view.due().is_some() {
            assert!(Instant::now() < by);
            view.tick(Instant::now());
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn what_was_begun_in_another_language_is_written_anew_once_it_is_there() {
        let text = "a ![b](https://c.example/d.png)\n";
        let mut test = Test::new(text);
        let by = Instant::now() + Duration::from_secs(9);
        let ready = lang::with(lang::Lang::En, || {
            let document = unpack(&pack(&read(text, text.len() as u64, by)));
            Ready::new(
                document.ok().unwrap(),
                &std::sync::atomic::AtomicBool::new(false),
            )
            .unwrap()
        });
        assert!(test.body.work.is_some());
        test.body.language();
        test.body.set(ready);
        let is = |body: &Body, what: &str| {
            let view = body.view.as_ref().unwrap();
            view.flow.reading.text().contains(what)
        };
        assert!(is(&test.body, "[Image: b"));
        while !is(&test.body, "[图片：b") {
            assert!(Instant::now() < by);
            assert!(test.body.due().is_some(), "it is made again");
            test.body.tick(Instant::now());
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}
