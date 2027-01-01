//! Changing the text a page itself has.
//!
//! The letters that stay are drawn by the same operators as before and only moved along their line. New ones take the
//! letters the page's own font has, as far as others on the page show which those are, and else a font of Windows.
//! Then the page is read again: when anything else on it moved, nothing is changed.

use std::collections::HashMap;
use std::ops::Range;

use hayro::kurbo::{Affine, Rect, Vec2};
use lopdf::content::Content;
use lopdf::{Dictionary, Object, ObjectId};

use super::fonts::{Run, Set, Style};
use super::paper::Paper;
use super::read::{Letter, Text, MARK};
use super::tokens::{self, Value};
use lang::Spoken;

/// Said when a text cannot be changed; the person may cover it instead.
const NO: lang::Text = lang::Text::new(
    "这一行的写法比较特别，不能直接改",
    "This line is set in an unusual way and can’t be edited directly",
);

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

/// Where a part that something is said of begins and ends.
type Aloud = (Range<usize>, Range<usize>);
/// Which operator is written anew, what it draws then, and where it ends.
type Written = (usize, Vec<Spelt>, f64);

/// A page that is being changed: what it is drawn with, and its letters with the operators they are from.
pub struct Plan {
    bytes: Vec<u8>,
    shows: Vec<Show>,
    /// How many letters each of them draws.
    counts: Vec<usize>,
    /// What is said of parts: how one is read aloud or copied, which would say what was there before, and which part of
    /// the document's outline it is.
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
            b"BDC" => open.push(Some(op.span)),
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
    fn reread(&mut self, page: usize, bytes: Vec<u8>) -> Result<Text, Spoken> {
        let id = self.leaves()[page].id;
        let content = self.add_stream(Dictionary::new(), bytes);
        self.page(page, |d| d.set("Contents", content));
        let leaf = self.leaf(id)?;
        let super::paper::Source::Own(pdf) = leaf.source() else {
            return Err(NO.into());
        };
        Ok(Text::of(&pdf.pages()[0]))
    }

    /// Reads a page to change its text.
    pub fn plan(&mut self, page: usize) -> Result<Plan, Spoken> {
        let bytes = self.content(page).ok_or(lang::Text::new(
            "这一页的内容读不出来，不能改字",
            "This page’s contents can’t be read, so its text can’t be edited",
        ))?;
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
            Err(Spoken::default())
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
    fn font(&self, page: usize, name: &[u8]) -> Option<(String, i64)> {
        let from = self.inherited(self.leaves()[page].id, b"Resources")?;
        let from = self.doc.dereference(&from).ok()?.1.as_dict().ok()?;
        Some(self.about(self.dict_in(self.dict_in(from, b"Font")?, name)?))
    }

    /// The name and the flags of a font.
    pub(super) fn about(&self, font: &Dictionary) -> (String, i64) {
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
        (called, flags.unwrap_or(0))
    }

    /// The piece of a line around a letter.
    pub fn piece(&self, page: usize, plan: &Plan, at: usize) -> Result<Piece, Spoken> {
        let letters = &plan.text.letters;
        let here = letters
            .get(at)
            .ok_or(lang::Text::new("这里没有字", "There’s no text here"))?;
        let show = |l: &Letter| plan.shows.get(l.by?.0 as usize);
        let first = show(here).ok_or(lang::Text::new(
            "这些字在图形或表单里，不能直接改",
            "This text is part of a graphic or a form and can’t be edited directly",
        ))?;
        if here.hidden {
            return Err(lang::Text::new(
                "这是扫描件，字在图片里，不能直接改",
                "This is a scan. The text is part of an image and can’t be edited directly",
            )
            .into());
        }
        if here.upright {
            return Err(lang::Text::new(
                "竖排的字不能直接改",
                "Vertical text can’t be edited directly",
            )
            .into());
        }
        let std::ops::Range {
            start: from,
            end: to,
        } = plan.text.piece(at, |l| l.by.is_some());
        if letters[from..to].iter().any(|l| l.text.is_empty()) {
            return Err(lang::Text::new(
                "这一行的字认不出是什么，不能直接改",
                "The text in this line can’t be recognized, so it can’t be edited directly",
            )
            .into());
        }
        let (called, flags) = self.font(page, &first.font).unwrap_or_default();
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
    ) -> Result<(), Spoken> {
        if new == piece.text {
            return Ok(());
        }
        let new = new.replace(['\n', '\r', '\t'], " ");
        self.change(page, |p| {
            let (shows, set) = p.respell(page, plan, piece, &new)?;
            let mut names = HashMap::new();
            for (font, id) in set.embed(p)? {
                names.insert(font, p.lend(page, "Font", id)?);
            }
            let mut parts: Vec<_> = shows
                .into_iter()
                .map(|(nth, line, end)| {
                    let show = &plan.shows[nth];
                    (show.span.clone(), show.write(&line, end, &names))
                })
                .collect();
            let mut marks = Vec::new();
            for (from, to) in &plan.aloud {
                let within = |at: &Range<usize>| from.end <= at.start && at.end <= to.start;
                if parts.iter().any(|(at, _)| within(at)) {
                    let (mark, new) = p.unmark(page, &plan.bytes[from.clone()])?;
                    marks.extend(mark);
                    parts.extend(new.map(|new| (from.clone(), new)));
                }
            }
            parts.sort_by_key(|p| p.0.start);
            let bytes = splice(&plan.bytes, &parts);
            let now = p.reread(page, bytes)?;
            unmoved(plan, piece, &now, &new)?;
            p.unsay(page, &marks);
            p.erase();
            p.renew(page)
        })
    }

    /// What begins a part, without the text that is said in the place of its letters; none when it has no such text.
    /// With it the number by which the document's outline knows the part.
    fn unmark(
        &mut self,
        page: usize,
        part: &[u8],
    ) -> Result<(Option<i64>, Option<Vec<u8>>), Spoken> {
        let mut read = Content::decode(part).map_err(|_| NO)?;
        let [_, about] = &mut read.operations.first_mut().ok_or(NO)?.operands[..] else {
            return Err(NO.into());
        };
        let mut dict = match about {
            Object::Dictionary(dict) => dict.clone(),
            Object::Name(name) => {
                let from = self.inherited(self.leaves()[page].id, b"Resources");
                let from = from.as_ref().and_then(|r| self.doc.dereference(r).ok());
                let from = from.and_then(|r| r.1.as_dict().ok());
                let all = from.and_then(|r| self.dict_in(r, b"Properties"));
                match all.and_then(|all| self.dict_in(all, name)) {
                    Some(dict) => dict.clone(),
                    None => return Ok((None, None)),
                }
            }
            _ => return Err(NO.into()),
        };
        let mark = dict.get_deref(b"MCID", &self.doc);
        let mark = mark.and_then(Object::as_i64).ok();
        if dict.remove(b"ActualText").is_none() {
            return Ok((mark, None));
        }
        // Others may use the one that has the name.
        *about = if matches!(about, Object::Name(_)) {
            let id = self.add(dict);
            Object::Name(self.lend(page, "Properties", id)?)
        } else {
            dict.into()
        };
        let new = read.encode().map_err(|_| NO)?;
        Ok((mark, Some(new)))
    }

    /// Gives a page a font or something else to draw with under a name it has not used.
    fn lend(&mut self, page: usize, kind: &str, font: ObjectId) -> Result<Vec<u8>, Spoken> {
        let id = self.leaves()[page].id;
        let from = self.inherited(id, b"Resources");
        let from = from.and_then(|r| self.doc.dereference(&r).ok()?.1.as_dict().ok().cloned());
        let mut from = from.unwrap_or_default();
        let fonts = self.dict_in(&from, kind.as_bytes()).cloned();
        let mut fonts = fonts.unwrap_or_default();
        let name = (0..)
            .map(|n| format!("FT{n}"))
            .find(|n| !fonts.has(n.as_bytes()));
        let name = name.ok_or(NO)?;
        fonts.set(name.clone(), font);
        from.set(kind, fonts);
        self.page(page, |d| d.set("Resources", from));
        Ok(name.into_bytes())
    }

    /// The outline of the document for those who hear it may say the old text of some parts as well, there or above.
    fn unsay(&mut self, page: usize, marks: &[i64]) {
        let id = self.leaves()[page].id;
        let on = |dict: &Dictionary| {
            let page = dict.get(b"Pg").and_then(Object::as_reference);
            page.ok().map(|p| p == id)
        };
        let has = |o: &Object| {
            let dict = o.as_dict().ok().filter(|d| d.has(b"S"))?;
            let one = |kid: &Object| match self.doc.dereference(kid).ok()?.1 {
                Object::Integer(n) => (on(dict)? && marks.contains(n)).then_some(()),
                // One within a drawing has a number of that.
                Object::Dictionary(part) if !part.has(b"Stm") => {
                    let n = part.get_deref(b"MCID", &self.doc).ok()?.as_i64().ok()?;
                    (on(part).or(on(dict))? && marks.contains(&n)).then_some(())
                }
                _ => None,
            };
            match dict.get_deref(b"K", &self.doc).ok()? {
                Object::Array(kids) => kids.iter().find_map(one),
                kid => one(kid),
            }
        };
        let all = self.doc.objects.iter().filter(|(_, o)| has(o).is_some());
        let all: Vec<_> = all.map(|(id, _)| *id).collect();
        let mut seen = std::collections::HashSet::new();
        for part in all {
            let mut next = Some(part);
            while let Some(id) = next.take().filter(|id| seen.insert((*id, *id == part))) {
                let Some(mut dict) = self.dict(id).cloned() else {
                    break;
                };
                next = dict.get(b"P").and_then(Object::as_reference).ok();
                let mut old = dict.remove(b"ActualText").is_some();
                // What is said about a table or a picture is not what its words say.
                if id == part && !super::paper::is(&dict, b"S", b"Figure") {
                    old |= dict.remove(b"Alt").is_some();
                }
                if old {
                    self.put(id, dict);
                }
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
    ) -> Result<(Vec<Written>, Set), Spoken> {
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
        let end = |i: usize| -> Result<f64, Spoken> {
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
        let (called, flags) = self.font(page, &show.font).unwrap_or_default();
        let mut set = Set::new(Style::like(&called, flags));
        let mut codes = HashMap::new();
        let mut own = |i: usize| -> Option<Vec<u8>> {
            let (op, nth) = letters[i].by?;
            let codes = codes.entry(op).or_insert_with(|| plan.codes(op as usize));
            codes.as_ref()?.get(nth as usize).cloned()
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
                .map_err(super::fonts::why)?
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
        let gone_to = match (items[head..tail].last(), after) {
            // A space that is none but a gap goes when what follows takes its place.
            (Some((Item::Gap, _)), Some(after)) => at(after),
            _ => gone.last().map_or(Ok(start), |i| end(*i))?,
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
pub(super) fn escaped(name: &[u8]) -> Vec<u8> {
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
fn unmoved(plan: &Plan, piece: &Piece, now: &Text, new: &str) -> Result<(), Spoken> {
    let old = &plan.text.letters;
    let after = old.len() - piece.letters.end;
    let range = piece.letters.start..now.letters.len().saturating_sub(after);
    let same = |a: &[Letter], b: &[Letter]| {
        a.len() == b.len()
            && a.iter().zip(b).all(|(a, b)| {
                a.text == b.text && (a.origin - b.origin).hypot() < 0.05 + a.size * 0.005
            })
    };
    let bare = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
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
        return Err(lang::Text::new(
            "改后太长了，超出版面的字会看不见",
            "The new text is too long. What’s past the edge of the page wouldn’t be seen",
        )
        .into());
    }
    Ok(())
}
