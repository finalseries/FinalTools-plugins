//! Changing the text a page itself has.
//!
//! The letters that stay are drawn by the same operators as before and only moved along their line. New ones take the
//! letters the page's own font has, as far as others on the page show which those are, and else a font of Windows.
//! Then the page is read again: when anything else on it moved, nothing is changed.

use std::collections::HashMap;
use std::ops::Range;

use hayro::hayro_syntax::Pdf;
use hayro::kurbo::{Affine, Rect, Vec2};
use lopdf::{Dictionary, Object, ObjectId};

use super::fonts::{Run, Set, Style};
use super::paper::Paper;
use super::read::{Letter, Text, MARK};
use super::tokens::{self, Value};

/// Said when a text cannot be changed; the person may cover it instead.
const NO: &str = "这一行的写法比较特别，不能直接改";

#[derive(Clone, Debug, PartialEq)]
enum Part {
    Text(Vec<u8>),
    /// How far back the next letter is moved, in thousandths of the font.
    Back(f64),
}

impl Part {
    fn back(&self) -> f64 {
        match self {
            Part::Back(n) => *n,
            Part::Text(_) => 0.,
        }
    }

    /// It draws nothing.
    fn moves(&self) -> bool {
        !matches!(self, Part::Text(text) if !text.is_empty())
    }
}

/// An operator that draws text, and what it draws it with.
#[derive(Clone, Debug)]
struct Show {
    span: Range<usize>,
    /// Goes to the next line first; with these spaces between words and letters.
    next: bool,
    spaces: Option<(f64, f64)>,
    parts: Vec<Part>,
    font: Vec<u8>,
    size: f64,
    letters: f64,
    words: f64,
    /// A thousandth of the font along the line, as the page is seen.
    unit: Vec2,
}

/// Where a part that is read aloud or copied as something else begins and ends.
type Aloud = (Range<usize>, Range<usize>);
/// Which operator is written anew, what it draws then, and where it ends.
type Written = (usize, Vec<Spelt>, f64);

/// A page that is being changed: what it is drawn with, and its letters with the operators they are from.
pub struct Plan {
    bytes: Vec<u8>,
    shows: Vec<Show>,
    /// How many letters each of them draws.
    counts: Vec<usize>,
    /// Places of what says how a part is read aloud or copied, which would say what was there before.
    aloud: Vec<Aloud>,
    pub text: Text,
}

/// A piece of a line that is changed as one.
#[derive(Clone, Debug)]
pub struct Piece {
    pub letters: Range<usize>,
    pub rect: Rect,
    pub text: String,
    pub size: f64,
    pub color: [f64; 3],
    pub style: Style,
}

#[derive(Clone)]
struct State {
    ctm: Affine,
    font: Vec<u8>,
    size: f64,
    letters: f64,
    words: f64,
    scale: f64,
}

/// Finds the operators that draw text.
fn shows(bytes: &[u8], view: Affine) -> (Vec<Show>, Vec<Aloud>) {
    let mut now = State {
        ctm: view,
        font: Vec::new(),
        size: 0.,
        letters: 0.,
        words: 0.,
        scale: 1.,
    };
    let mut stack = Vec::new();
    let mut line = Affine::IDENTITY;
    let (mut out, mut aloud, mut open) = (Vec::new(), Vec::new(), Vec::new());
    for op in tokens::read(bytes) {
        let one = op.numbers::<1>().map(|n| n[0]);
        match &*op.name {
            b"q" => stack.push(now.clone()),
            b"Q" => now = stack.pop().unwrap_or(now),
            b"cm" => {
                if let Some(m) = op.numbers() {
                    now.ctm *= Affine::new(m);
                }
            }
            b"BT" => line = Affine::IDENTITY,
            b"Tm" => {
                if let Some(m) = op.numbers() {
                    line = Affine::new(m);
                }
            }
            b"Tf" => {
                if let (Some(Value::Name(font)), Some(size)) = (op.given.first(), one) {
                    now.font.clone_from(font);
                    now.size = size;
                }
            }
            b"Tc" => now.letters = one.unwrap_or(now.letters),
            b"Tw" => now.words = one.unwrap_or(now.words),
            b"Tz" => now.scale = one.map_or(now.scale, |n| n / 100.),
            b"BDC" => {
                let says = bytes[op.span.clone()]
                    .windows(10)
                    .any(|w| w == b"ActualText");
                open.push(says.then_some(op.span));
            }
            b"BMC" => open.push(None),
            b"EMC" => {
                if let Some(Some(from)) = open.pop() {
                    aloud.push((from, op.span));
                }
            }
            b"Tj" | b"TJ" | b"'" | b"\"" => {
                let mut spaces = None;
                if op.name == b"\"" {
                    if let Some([words, letters]) = op.numbers() {
                        (now.words, now.letters) = (words, letters);
                        spaces = Some((words, letters));
                    }
                }
                let parts = match op.given.last() {
                    Some(Value::Text(text)) => vec![Part::Text(text.clone())],
                    Some(Value::List(list)) => list
                        .iter()
                        .filter_map(|v| match v {
                            Value::Text(text) => Some(Part::Text(text.clone())),
                            Value::Number(n) => Some(Part::Back(*n)),
                            _ => None,
                        })
                        .collect(),
                    _ => Vec::new(),
                };
                let [a, b, ..] = (now.ctm * line).as_coeffs();
                out.push(Show {
                    span: op.span,
                    next: matches!(&*op.name, b"'" | b"\""),
                    spaces,
                    parts,
                    font: now.font.clone(),
                    size: now.size,
                    letters: now.letters,
                    words: now.words,
                    unit: Vec2::new(a, b) * (now.size * now.scale / 1000.),
                });
            }
            _ => {}
        }
    }
    (out, aloud)
}

/// Puts other bytes in some places, which are in order.
fn splice(bytes: &[u8], with: &[(Range<usize>, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len() + 256);
    let mut from = 0;
    for (range, new) in with {
        out.extend(&bytes[from..range.start]);
        out.extend(new);
        from = range.end;
    }
    out.extend(&bytes[from..]);
    out
}

/// One thing a line has: a letter, or a gap that is as wide as a space.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Item {
    Letter(usize),
    Gap,
}

impl Paper {
    fn content(&self, page: usize) -> Option<Vec<u8>> {
        let id = self.leaves()[page].id;
        let raw = self.dict(id)?.get_deref(b"Contents", &self.doc).ok()?;
        let one = |object: &Object| {
            let stream = self.doc.dereference(object).ok()?.1.as_stream().ok()?;
            if stream.dict.has(b"Filter") {
                stream.decompressed_content().ok()
            } else {
                Some(stream.content.clone())
            }
        };
        match raw {
            Object::Array(all) => {
                let mut out = Vec::new();
                for part in all {
                    out.extend(one(part)?);
                    out.push(b'\n');
                }
                Some(out)
            }
            other => one(other),
        }
    }

    /// The same page with other bytes to draw it, read.
    fn reread(&mut self, page: usize, bytes: Vec<u8>) -> Result<Text, String> {
        let id = self.leaves()[page].id;
        let content = self.add_stream(Dictionary::new(), bytes);
        self.page(page, |d| d.set("Contents", content));
        let leaf = self.leaf(id)?;
        let super::paper::Source::Own(pdf) = leaf.source() else {
            return Err(NO.into());
        };
        let text = read(&pdf);
        Ok(text)
    }

    /// Reads a page to change its text.
    pub fn plan(&mut self, page: usize) -> Result<Plan, String> {
        let bytes = self.content(page).ok_or("这一页的内容读不出来，不能改字")?;
        let (shows, aloud) = shows(&bytes, self.leaves()[page].view);
        let marked: Vec<_> = shows
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let tag = String::from_utf8_lossy(MARK);
                let mut new = format!("/{tag} <</I {i}>> BDC ").into_bytes();
                new.extend(&bytes[s.span.clone()]);
                new.extend(b" EMC");
                (s.span.clone(), new)
            })
            .collect();
        let marked = splice(&bytes, &marked);
        // Only to read it: nothing of this stays.
        let mut text = None;
        let _: Result<(), _> = self.change(page, |p| {
            text = Some(p.reread(page, marked));
            Err(String::new())
        });
        let text = text.unwrap_or_else(|| Err(self.locked.unwrap_or(NO).into()))?;
        let mut counts = vec![0; shows.len()];
        for (op, _) in text.letters.iter().filter_map(|l| l.by) {
            if let Some(count) = counts.get_mut(op as usize) {
                *count += 1;
            }
        }
        Ok(Plan {
            counts,
            bytes,
            shows,
            aloud,
            text,
        })
    }

    /// The name and the flags of a page's font.
    fn font(&self, page: usize, name: &[u8]) -> Option<(String, i64, bool)> {
        let from = self.inherited(self.leaves()[page].id, b"Resources")?;
        let from = self.doc.dereference(&from).ok()?.1.as_dict().ok()?;
        let font = self.dict_in(self.dict_in(from, b"Font")?, name)?;
        let called = font
            .get_deref(b"BaseFont", &self.doc)
            .ok()
            .and_then(|n| n.as_name().ok());
        let called = String::from_utf8_lossy(called.unwrap_or_default()).into_owned();
        let below = font.get_deref(b"DescendantFonts", &self.doc).ok();
        let below = below.and_then(|b| b.as_array().ok()?.first());
        let below = below.and_then(|b| self.doc.dereference(b).ok()?.1.as_dict().ok());
        let about = self.dict_in(below.unwrap_or(font), b"FontDescriptor");
        let flags = about.and_then(|a| a.get_deref(b"Flags", &self.doc).ok()?.as_i64().ok());
        Some((called, flags.unwrap_or(0), below.is_some()))
    }

    /// The piece of a line around a letter.
    pub fn piece(&self, page: usize, plan: &Plan, at: usize) -> Result<Piece, String> {
        let letters = &plan.text.letters;
        let here = letters.get(at).ok_or("这里没有字")?;
        let show = |l: &Letter| plan.shows.get(l.by?.0 as usize);
        let first = show(here).ok_or("这些字在图形或表单里，不能直接改")?;
        if here.hidden {
            return Err("这是扫描件，字在图片里，不能直接改".into());
        }
        if here.upright {
            return Err("竖排的字不能直接改".into());
        }
        let std::ops::Range {
            start: from,
            end: to,
        } = plan.text.piece(at, |l| l.by.is_some());
        if letters[from..to].iter().any(|l| l.text.is_empty()) {
            return Err("这一行的字认不出是什么，不能直接改".into());
        }
        let (called, flags, _) = self.font(page, &first.font).unwrap_or_default();
        let mut style = Style::like(&called, flags);
        style.bold |= called.to_lowercase().contains("bold");
        let rect = plan.text.boxes(from..to);
        Ok(Piece {
            letters: from..to,
            rect: rect
                .into_iter()
                .reduce(|a, b| a.union(b))
                .unwrap_or(here.rect),
            text: plan.text.words(from..to),
            size: here.size,
            color: here.color,
            style,
        })
    }

    /// Writes another text where a piece is.
    pub fn retype(
        &mut self,
        page: usize,
        plan: &Plan,
        piece: &Piece,
        new: &str,
    ) -> Result<(), String> {
        if new == piece.text {
            return Ok(());
        }
        let new = new.replace(['\n', '\r', '\t'], " ");
        self.change(page, |p| {
            let (shows, set) = p.respell(page, plan, piece, &new)?;
            let mut names = HashMap::new();
            for (font, id) in set.embed(p)? {
                names.insert(font, p.lend_font(page, id)?);
            }
            let mut parts: Vec<_> = shows
                .into_iter()
                .map(|(nth, line, end)| {
                    let show = &plan.shows[nth];
                    (show.span.clone(), show.write(&line, end, &names))
                })
                .collect();
            for (from, to) in &plan.aloud {
                if parts
                    .iter()
                    .any(|(at, _)| from.end <= at.start && at.end <= to.start)
                {
                    let name = tokens::read(&plan.bytes[from.clone()]);
                    let tag = match name.first().and_then(|o| o.given.first()) {
                        Some(Value::Name(tag)) => tag.clone(),
                        _ => b"Span".to_vec(),
                    };
                    parts.push((from.clone(), [&b"/"[..], &escaped(&tag), b" BMC"].concat()));
                }
            }
            parts.sort_by_key(|p| p.0.start);
            let bytes = splice(&plan.bytes, &parts);
            let now = p.reread(page, bytes)?;
            unmoved(plan, piece, &now, &new)?;
            p.unsay(page);
            p.erase();
            p.renew(page)
        })
    }

    /// Gives a page a font under a name it has not used.
    fn lend_font(&mut self, page: usize, font: ObjectId) -> Result<Vec<u8>, String> {
        let id = self.leaves()[page].id;
        let from = self.inherited(id, b"Resources");
        let from = from.and_then(|r| self.doc.dereference(&r).ok()?.1.as_dict().ok().cloned());
        let mut from = from.unwrap_or_default();
        let mut fonts = self.dict_in(&from, b"Font").cloned().unwrap_or_default();
        let name = (0..)
            .map(|n| format!("FT{n}"))
            .find(|n| !fonts.has(n.as_bytes()));
        let name = name.ok_or(NO)?;
        fonts.set(name.clone(), font);
        from.set("Font", fonts);
        self.page(page, |d| d.set("Resources", from));
        Ok(name.into_bytes())
    }

    /// The outline of the document for those who hear it may say the old text as well.
    fn unsay(&mut self, page: usize) {
        let id = self.leaves()[page].id;
        let of_page = |o: &Object| {
            let dict = o.as_dict().ok()?;
            let here = dict.get(b"Pg").ok()?.as_reference().ok()? == id;
            (here && (dict.has(b"ActualText") || dict.has(b"Alt")) && dict.has(b"S")).then_some(())
        };
        let all = self
            .doc
            .objects
            .iter()
            .filter(|(_, o)| of_page(o).is_some());
        let all: Vec<_> = all.map(|(id, _)| *id).collect();
        for id in all {
            if let Some(mut dict) = self.dict(id).cloned() {
                dict.remove(b"ActualText");
                if !super::paper::is(&dict, b"S", b"Figure") {
                    dict.remove(b"Alt");
                }
                self.put(id, dict);
            }
        }
    }

    /// What each operator of a piece draws instead.
    fn respell(
        &self,
        page: usize,
        plan: &Plan,
        piece: &Piece,
        new: &str,
    ) -> Result<(Vec<Written>, Set), String> {
        let letters = &plan.text.letters;
        let mut items: Vec<(Item, &str)> = Vec::new();
        for i in piece.letters.clone() {
            if letters[i].gap && i > piece.letters.start {
                items.push((Item::Gap, " "));
            }
            items.push((Item::Letter(i), &letters[i].text));
        }
        // What is the same at both ends stays.
        let mut left = new;
        let mut head = 0;
        while let Some(rest) = items.get(head).and_then(|i| left.strip_prefix(i.1)) {
            left = rest;
            head += 1;
        }
        let mut tail = items.len();
        while tail > head {
            let Some(rest) = left.strip_suffix(items[tail - 1].1) else {
                break;
            };
            left = rest;
            tail -= 1;
        }
        let letter = |i: &(Item, &str)| match i.0 {
            Item::Letter(i) => Some(i),
            Item::Gap => None,
        };
        let before = items[..head].iter().rev().find_map(letter);
        let after = items[tail..].iter().find_map(letter);
        let gone: Vec<_> = items[head..tail].iter().filter_map(letter).collect();
        let host = before.or(gone.first().copied()).or(after).ok_or(NO)?;
        let (op, _) = letters[host].by.ok_or(NO)?;
        let show = plan.shows.get(op as usize).ok_or(NO)?;
        let unit = show.unit.hypot();
        let way = show.unit / unit.max(1e-9);
        if unit < 1e-6 || !unit.is_finite() {
            return Err(NO.into());
        }
        let at = |i: usize| letters[i].origin.to_vec2().dot(way);
        let end = |i: usize| -> Result<f64, String> {
            let show = &plan.shows[letters[i].by.ok_or(NO)?.0 as usize];
            Ok(at(i) + show.advance(&letters[i]) * show.unit.hypot())
        };
        let start = match (items.get(head).map(|i| i.0), before) {
            (Some(Item::Letter(i)), _) => at(i),
            (_, Some(i)) => end(i)?,
            _ => return Err(NO.into()),
        };
        // Which bytes draw which letters in this font.
        let mut known: HashMap<&str, usize> = HashMap::new();
        for (i, l) in letters.iter().enumerate() {
            let same = l.by.and_then(|b| plan.shows.get(b.0 as usize));
            if same.is_some_and(|s| s.font == show.font) && !l.text.is_empty() {
                known.entry(&l.text).or_insert(i);
            }
        }
        let (called, flags, _) = self.font(page, &show.font).unwrap_or_default();
        let mut set = Set::new(Style::like(&called, flags));
        let own = |i: usize| -> Option<Vec<u8>> {
            let (op, nth) = letters[i].by?;
            plan.codes(op as usize)?.get(nth as usize).cloned()
        };
        let mut spelt = Vec::new();
        let mut wide = 0.;
        for c in left.chars() {
            let like = known.get(c.encode_utf8(&mut [0; 4]) as &str);
            if let Some((bytes, i)) = like.and_then(|i| Some((own(*i)?, *i))) {
                let on = show.advance(&letters[i]);
                wide += on;
                spelt.push(Spelt::Own {
                    bytes,
                    to: None,
                    on,
                });
                continue;
            }
            if c == ' ' {
                wide += 250.;
                spelt.push(Spelt::Gap(250.));
                continue;
            }
            for run in set
                .runs(c.encode_utf8(&mut [0; 4]))
                .map_err(|c| format!("没有字体写得出“{c}”"))?
            {
                wide += run.wide * 1000.;
                match spelt.last_mut() {
                    Some(Spelt::Other(last)) if last.font == run.font => {
                        last.bytes.extend(run.bytes);
                        last.wide += run.wide;
                    }
                    _ => spelt.push(Spelt::Other(run)),
                }
            }
        }
        let gone_to = match gone.last() {
            Some(i) => end(*i)?,
            None => start,
        };
        // How far what follows moves.
        let on = wide * unit + start - gone_to;
        let mut out = Vec::new();
        let mut ops: Vec<u32> = Vec::new();
        for i in piece.letters.clone() {
            let (op, _) = letters[i].by.ok_or(NO)?;
            if ops.last() != Some(&op) {
                if ops.contains(&op) {
                    return Err(NO.into());
                }
                ops.push(op);
            }
        }
        for op in ops {
            let nth = op as usize;
            let show = plan.shows.get(nth).ok_or(NO)?;
            let mine: Vec<usize> = (0..letters.len())
                .filter(|i| letters[*i].by.is_some_and(|b| b.0 == op))
                .collect();
            let codes = plan.codes(nth).ok_or(NO)?;
            if codes.len() != mine.len()
                || show.unit.hypot() < 1e-6
                || show.unit.dot(way) < 0.99 * show.unit.hypot()
            {
                return Err(NO.into());
            }
            let mut line = Vec::new();
            let first = at(*mine.first().ok_or(NO)?);
            // Its letters are placed from its first one, in thousandths of its font.
            let to = |s: f64| (s - first) / show.unit.hypot();
            let add = |line: &mut Vec<Spelt>| {
                line.push(Spelt::Move(to(start)));
                line.extend(spelt.iter().cloned());
            };
            let mut touched = false;
            for (n, i) in mine.iter().enumerate() {
                let i = *i;
                if i == host && before.is_none() {
                    add(&mut line);
                    touched = true;
                }
                let shift = after.is_some_and(|a| i >= a) && piece.letters.contains(&i);
                if gone.contains(&i) {
                    touched = true;
                } else {
                    let by = if shift { on } else { 0. };
                    touched |= shift && by.abs() > 1e-6;
                    line.push(Spelt::Own {
                        bytes: codes[n].clone(),
                        to: Some(to(at(i) + by)),
                        on: show.advance(&letters[i]),
                    });
                }
                if i == host && before.is_some() {
                    add(&mut line);
                    touched = true;
                }
            }
            if touched {
                let last = mine[mine.len() - 1];
                let trail = show.parts.iter().rev().take_while(|p| p.moves());
                let trail: f64 = trail.map(Part::back).sum();
                out.push((
                    nth,
                    line,
                    to(at(last)) + show.advance(&letters[last]) - trail,
                ));
            }
        }
        Ok((out, set))
    }
}

/// What an operator draws, in thousandths of its font from its first letter.
#[derive(Clone, Debug)]
enum Spelt {
    Move(f64),
    Gap(f64),
    /// A letter of the page's own font, where it is, and how far on it goes.
    Own {
        bytes: Vec<u8>,
        to: Option<f64>,
        on: f64,
    },
    Other(Run),
}

impl Show {
    /// How far on the next letter begins.
    fn advance(&self, l: &Letter) -> f64 {
        let space = self.word_space(l);
        l.wide
            + if self.size == 0. {
                0.
            } else {
                (self.letters + space) * 1000. / self.size
            }
    }

    fn word_space(&self, l: &Letter) -> f64 {
        // Only for a space of one byte; how many it has is not known here, but fonts with two have others for it.
        if l.code == 32 && &*l.text == " " {
            self.words
        } else {
            0.
        }
    }

    /// `end` is where it has to end, for what follows it.
    fn write(&self, line: &[Spelt], end: f64, names: &HashMap<usize, Vec<u8>>) -> Vec<u8> {
        let mut out = String::new();
        if let Some((words, letters)) = self.spaces {
            out += &format!("{words} Tw {letters} Tc ");
        }
        if self.next {
            out += "T* ";
        }
        // What it began with before its first letter, and where it ended.
        let lead = self.parts.iter().take_while(|p| p.moves());
        let mut pen: f64 = lead.map(Part::back).sum();
        let mut open = false;
        let mut text: Vec<u8> = Vec::new();
        let flush = |out: &mut String, text: &mut Vec<u8>| {
            if !text.is_empty() {
                out.push('<');
                text.iter().for_each(|b| *out += &format!("{b:02X}"));
                out.push('>');
                text.clear();
            }
        };
        let font = String::from_utf8_lossy(&escaped(&self.font)).into_owned();
        let begin = |out: &mut String, open: &mut bool| {
            if !std::mem::replace(open, true) {
                out.push('[');
            }
        };
        let go = |out: &mut String, text: &mut Vec<u8>, open: &mut bool, pen: &mut f64, to: f64| {
            let back = *pen - to;
            if back.abs() > 0.005 {
                begin(out, open);
                flush(out, text);
                *out += &format!("{back:.3} ");
                *pen = to;
            }
        };
        for one in line {
            match one {
                Spelt::Move(to) => go(&mut out, &mut text, &mut open, &mut pen, *to),
                Spelt::Gap(wide) => {
                    let to = pen + wide;
                    go(&mut out, &mut text, &mut open, &mut pen, to);
                }
                Spelt::Own { bytes, to, on } => {
                    if let Some(to) = to {
                        go(&mut out, &mut text, &mut open, &mut pen, *to);
                    }
                    begin(&mut out, &mut open);
                    text.extend(bytes);
                    pen += on;
                }
                Spelt::Other(run) => {
                    let Some(name) = names.get(&run.font) else {
                        continue;
                    };
                    if open {
                        flush(&mut out, &mut text);
                        out += "]TJ ";
                        open = false;
                    }
                    let name = String::from_utf8_lossy(name);
                    let hex: String = run.bytes.iter().map(|b| format!("{b:02X}")).collect();
                    out += &format!(
                        "0 Tc 0 Tw /{name} {size} Tf <{hex}> Tj /{font} {size} Tf {} Tc {} Tw ",
                        self.letters,
                        self.words,
                        size = self.size,
                    );
                    pen += run.wide * 1000.;
                }
            }
        }
        go(&mut out, &mut text, &mut open, &mut pen, end);
        if open {
            flush(&mut out, &mut text);
            out += "]TJ";
        }
        out.into_bytes()
    }
}

fn read(pdf: &Pdf) -> Text {
    pdf.pages().first().map(Text::of).unwrap_or_default()
}

impl Plan {
    /// The bytes of each letter an operator draws; none when it cannot be told.
    fn codes(&self, nth: usize) -> Option<Vec<Vec<u8>>> {
        let all: Vec<u8> = self.shows[nth]
            .parts
            .iter()
            .flat_map(|p| match p {
                Part::Text(text) => &text[..],
                Part::Back(_) => &[],
            })
            .copied()
            .collect();
        let count = self.counts[nth];
        if count == 0 || !all.len().is_multiple_of(count) || !matches!(all.len() / count, 1 | 2) {
            return None;
        }
        Some(all.chunks(all.len() / count).map(<[u8]>::to_vec).collect())
    }
}

/// A name as it is written.
fn escaped(name: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for b in name {
        if b.is_ascii_alphanumeric() || b"+-_.,".contains(b) {
            out.push(*b);
        } else {
            out.extend(format!("#{b:02X}").bytes());
        }
    }
    out
}

/// Whether all letters but those of the piece are where they were, and the piece says what it is to say.
fn unmoved(plan: &Plan, piece: &Piece, now: &Text, new: &str) -> Result<(), String> {
    let old = &plan.text.letters;
    let after = old.len() - piece.letters.end;
    let range = piece.letters.start..now.letters.len().saturating_sub(after);
    let same = |a: &[Letter], b: &[Letter]| {
        a.len() == b.len()
            && a.iter().zip(b).all(|(a, b)| {
                a.text == b.text && (a.origin - b.origin).hypot() < 0.05 + a.size * 0.005
            })
    };
    let bare = |text: &str| text.split_whitespace().collect::<String>();
    let ok = now.letters.len() >= piece.letters.start + after
        && same(&old[..piece.letters.start], &now.letters[..range.start])
        && same(&old[piece.letters.end..], &now.letters[range.end..])
        && bare(&now.words(range)) == bare(new);
    if !ok {
        return Err(NO.into());
    }
    let cut = |all: &[Letter]| {
        all.iter()
            .filter(|l| l.cut && !l.text.trim().is_empty())
            .count()
    };
    if cut(&now.letters) > cut(old) {
        return Err("改后太长了，超出版面的字会看不见".into());
    }
    Ok(())
}
