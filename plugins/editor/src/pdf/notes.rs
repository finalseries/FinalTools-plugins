//! What lies on top of a page: marks, words and pictures that were put there, here or by another program.

use std::io::Write;

use hayro::kurbo::{Affine, Point, Rect, Vec2};
use image::DynamicImage;
use lang::{Spoken, Text};
use lopdf::{Dictionary, Object, ObjectId};

use super::fonts::{self, Set, Style};
use super::paper::{array, array_of, is, name, numbers, rect, Paper};
use crate::photo;
use crate::word::breaks;

/// The height of a line of words, in heights of their font.
pub const LINE: f64 = 1.35;
/// Around words that were put on a page.
pub const PAD: f64 = 2.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Over a text, and not to be moved away from it.
    Mark,
    Words,
    Picture,
    Other,
}

/// How words look.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub text: String,
    pub size: f64,
    pub color: [f64; 3],
    /// What is behind them.
    pub fill: Option<[f64; 3]>,
    /// Where their lines end. Without it that is where the person ends them.
    pub wide: Option<f64>,
    pub style: Style,
}

impl Default for Look {
    fn default() -> Look {
        Look {
            text: String::new(),
            size: 14.,
            color: [0.; 3],
            fill: None,
            wide: None,
            style: Style::default(),
        }
    }
}

/// What was to be changed is not there any more.
const GONE: Text = Text::new("找不到这个批注", "This annotation can’t be found");

#[derive(Clone, Debug)]
pub struct Note {
    /// Which of the page's notes it is.
    pub nth: usize,
    pub kind: Kind,
    /// As the page is seen.
    pub rect: Rect,
    /// The parts of a mark.
    pub boxes: Vec<Rect>,
    /// What words say and how, when they can be typed on.
    pub look: Option<Look>,
}

/// A date as PDF files have it, in the time of Greenwich.
fn now() -> Object {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let now = now.map_or(0, |d| d.as_secs());
    let (days, rest) = ((now / 86400) as i64, now % 86400);
    // The days of years that begin in March.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let day = doy - (153 * mp + 2) / 5 + 1;
    Object::string_literal(format!(
        "D:{year:04}{month:02}{day:02}{:02}{:02}{:02}Z",
        rest / 3600,
        rest / 60 % 60,
        rest % 60
    ))
}

fn color(c: [f64; 3], with: &str) -> String {
    format!("{:.3} {:.3} {:.3} {with} ", c[0], c[1], c[2])
}

/// The lines of words, and how wide the widest is.
pub fn lines(set: &mut Set, look: &Look) -> (Vec<String>, f64) {
    let text: Vec<char> = look.text.replace('\t', "    ").chars().collect();
    let mut adv: Vec<f32> = text
        .iter()
        .map(|c| (set.wide(*c).unwrap_or(0.) * look.size) as f32)
        .collect();
    let right = look.wide.unwrap_or(1e9) as f32;
    let wide = breaks::wide(&text);
    let ranges = breaks::lines(&text, &wide, &mut adv, 0., 0., right, &|_, _, _| 0.);
    let widest = ranges.iter().map(|r| f64::from(r.width)).fold(0., f64::max);
    let lines = ranges.iter().map(|r| {
        let line: String = text[r.start..r.end].iter().collect();
        line.trim_end_matches(['\n', ' ']).to_owned()
    });
    (lines.collect(), widest)
}

impl Paper {
    /// The page's notes as they are in its dictionary, and the dictionary of each.
    fn raw(&self, page: usize) -> Vec<Object> {
        let page = self.dict(self.leaves()[page].id);
        let notes = page.and_then(|p| p.get_deref(b"Annots", &self.doc).ok()?.as_array().ok());
        notes.cloned().unwrap_or_default()
    }

    fn note_of<'a>(&'a self, object: &'a Object) -> Option<&'a Dictionary> {
        self.doc.dereference(object).ok()?.1.as_dict().ok()
    }

    /// Those that can be taken with the mouse, the uppermost last.
    pub fn notes(&self, page: usize) -> Vec<Note> {
        let view = self.leaves()[page].view;
        let mut out = Vec::new();
        for (nth, object) in self.raw(page).iter().enumerate() {
            let Some(dict) = self.note_of(object) else {
                continue;
            };
            let flags = dict.get(b"F").and_then(Object::as_i64).unwrap_or(0);
            let kind = dict
                .get(b"Subtype")
                .and_then(Object::as_name)
                .unwrap_or(b"");
            let kind = match kind {
                b"Link" | b"Widget" | b"Popup" | b"PrinterMark" | b"TrapNet" | b"" => continue,
                b"Highlight" | b"Underline" | b"StrikeOut" | b"Squiggly" => Kind::Mark,
                b"FreeText" => Kind::Words,
                b"Stamp" => Kind::Picture,
                _ => Kind::Other,
            };
            let Some(area) = dict.get(b"Rect").ok().and_then(|r| rect(&self.doc, r)) else {
                continue;
            };
            // Hidden, not for the screen, or not to be changed.
            if flags & (2 | 32 | 64 | 128) != 0 || area.width() + area.height() < 0.5 {
                continue;
            }
            let boxes = dict
                .get_deref(b"QuadPoints", &self.doc)
                .and_then(Object::as_array)
                .map(|all| {
                    all.as_chunks::<8>()
                        .0
                        .iter()
                        .filter_map(|q| {
                            let q: [f64; 8] = numbers(&self.doc, &Object::Array(q.to_vec()))?;
                            let p = |i| view * Point::new(q[i], q[i + 1]);
                            let one = Rect::from_points(p(0), p(2));
                            Some(one.union(Rect::from_points(p(4), p(6))))
                        })
                        .collect()
                })
                .unwrap_or_default();
            out.push(Note {
                nth,
                kind,
                rect: view.transform_rect_bbox(area),
                boxes,
                // The words of some may not be changed, but where they are may.
                look: (kind == Kind::Words && flags & 512 == 0)
                    .then(|| self.look(dict))
                    .flatten(),
            });
        }
        out
    }

    /// How words look that can be written again as they are. Those of other programs may have more than is known here:
    /// a line that leads somewhere, a frame, several fonts.
    fn look(&self, dict: &Dictionary) -> Option<Look> {
        let own = dict.get_deref(b"FTFont", &self.doc).ok();
        let own = own.and_then(|f| Style::from_code(&fonts::text_of(f.as_str().ok()?)));
        let style = match own {
            Some(style) => style,
            None => self.foreign(dict)?,
        };
        let text = dict.get_deref(b"Contents", &self.doc).ok()?.as_str().ok()?;
        let text = fonts::text_of(text)
            .replace("\r\n", "\n")
            .replace('\r', "\n");
        let mut look = Look {
            text,
            size: 12.,
            style,
            ..Look::default()
        };
        if let Ok(how) = dict.get_deref(b"DA", &self.doc).and_then(Object::as_str) {
            for op in super::tokens::read(how) {
                match (&*op.name, op.numbers::<1>(), op.numbers::<3>()) {
                    (b"rg", _, Some(c)) => look.color = c,
                    (b"g", Some([c]), _) => look.color = [c; 3],
                    (b"Tf", Some([size]), _) if size > 0. => look.size = size,
                    _ => {}
                }
            }
        }
        look.fill = dict.get(b"C").ok().and_then(|c| numbers(&self.doc, c));
        look.wide = dict.get(b"FTWide").ok().and_then(|w| w.as_float_f64().ok());
        Some(look)
    }

    /// The font of words another program wrote, when that is all there is to them.
    fn foreign(&self, dict: &Dictionary) -> Option<Style> {
        let number = |dict: &Dictionary, key: &[u8]| {
            let n = dict.get_deref(key, &self.doc).ok()?;
            n.as_float_f64().ok()
        };
        let frame = self.dict_in(dict, b"BS").and_then(|b| number(b, b"W"));
        let frame = frame.or_else(|| {
            let old = dict.get_deref(b"Border", &self.doc).ok()?;
            let wide = self.doc.dereference(old.as_array().ok()?.get(2)?).ok()?.1;
            wide.as_float_f64().ok()
        });
        let more = dict.has(b"CL") || dict.has(b"BE") || frame.is_some_and(|w| w > 0.);
        // In the middle or at the right.
        if more || number(dict, b"Q").is_some_and(|q| q != 0.) {
            return None;
        }
        let face = self
            .dict_in(dict, b"AP")
            .and_then(|a| self.dict_in(a, b"N"));
        let with = face.and_then(|f| self.dict_in(f, b"Resources"));
        let mut all = with.and_then(|r| self.dict_in(r, b"Font"))?.iter();
        let (Some((_, font)), None) = (all.next(), all.next()) else {
            return None;
        };
        let font = self.doc.dereference(font).ok()?.1.as_dict().ok()?;
        let (called, flags) = self.about(font);
        Style::known(&called, flags)
    }

    fn set_notes(&mut self, page: usize, notes: Vec<Object>) -> Result<(), Spoken> {
        self.page(page, |d| {
            if notes.is_empty() {
                d.remove(b"Annots");
            } else {
                d.set("Annots", notes);
            }
        });
        self.renew(page)
    }

    fn add_note(&mut self, page: usize, mut note: Dictionary) -> Result<usize, Spoken> {
        note.set("Type", name("Annot"));
        // It is printed, too.
        note.set("F", 4);
        note.set("M", now());
        let id = self.doc.new_object_id();
        note.set(
            "NM",
            Object::string_literal(format!("ft-{}-{}", id.0, self.leaves()[page].rev)),
        );
        self.put(id, note);
        let mut notes = self.raw(page);
        notes.push(Object::Reference(id));
        let nth = notes.len() - 1;
        self.set_notes(page, notes)?;
        Ok(nth)
    }

    /// Changes the dictionary of a note, which gets a number of its own when it has none.
    fn alter(&mut self, page: usize, nth: usize, note: Dictionary) -> Result<(), Spoken> {
        let mut notes = self.raw(page);
        match notes.get(nth) {
            Some(Object::Reference(id)) => {
                let id = *id;
                self.put(id, note);
                self.renew(page)
            }
            Some(_) => {
                notes[nth] = Object::Reference(self.add(note));
                self.set_notes(page, notes)
            }
            None => Err(GONE.into()),
        }
    }

    /// What a note looks like. `draw` has its lower left corner at zero and goes up and right as the page is seen.
    fn face(&mut self, page: usize, size: (f64, f64), draw: &str, with: Dictionary) -> ObjectId {
        let back = self.leaves()[page].view.inverse();
        let turn = |v: Vec2| (back * v.to_point()) - (back * Point::ZERO);
        let (x, y) = (turn(Vec2::new(1., 0.)), turn(Vec2::new(0., -1.)));
        let mut form = Dictionary::new();
        form.set("Type", name("XObject"));
        form.set("Subtype", name("Form"));
        form.set("BBox", array([0., 0., size.0, size.1]));
        form.set("Matrix", array([x.x, x.y, y.x, y.y, 0., 0.]));
        form.set("Resources", with);
        self.add_stream(form, draw.as_bytes().to_vec())
    }

    fn area(&self, page: usize, rect: Rect) -> Rect {
        self.leaves()[page].view.inverse().transform_rect_bbox(rect)
    }

    /// Marks parts of a text with a colour.
    pub fn highlight(&mut self, page: usize, boxes: &[Rect], c: [f64; 3]) -> Result<usize, Spoken> {
        let Some(all) = boxes.iter().copied().reduce(|a, b| a.union(b)) else {
            return Err(Text::new("没有选中文字", "No text is selected").into());
        };
        self.change(page, |p| {
            let mut points = Vec::new();
            for b in boxes {
                for corner in [(b.x0, b.y0), (b.x1, b.y0), (b.x0, b.y1), (b.x1, b.y1)] {
                    let q = p.inside(page, corner.into());
                    points.extend([q.x, q.y]);
                }
            }
            let mut note = Dictionary::new();
            note.set("Subtype", name("Highlight"));
            note.set("Rect", array_of(p.area(page, all)));
            note.set("QuadPoints", array(points));
            p.paint_mark(page, &mut note, all, boxes, c)?;
            p.add_note(page, note)
        })
    }

    /// Replies and popups refer to the mark itself. Change only its colour and appearance.
    pub(super) fn recolor(&mut self, page: usize, mark: &Note, c: [f64; 3]) -> Result<(), Spoken> {
        self.change(page, |p| {
            let notes = p.raw(page);
            let old = notes.get(mark.nth).and_then(|n| p.note_of(n));
            let mut note = old.ok_or(GONE)?.clone();
            p.paint_mark(page, &mut note, mark.rect, &mark.boxes, c)?;
            note.set("M", now());
            p.alter(page, mark.nth, note)
        })
    }

    fn paint_mark(
        &mut self,
        page: usize,
        note: &mut Dictionary,
        all: Rect,
        boxes: &[Rect],
        c: [f64; 3],
    ) -> Result<(), Spoken> {
        let points = note
            .get_deref(b"QuadPoints", &self.doc)
            .and_then(Object::as_array);
        if boxes.is_empty()
            || !points.is_ok_and(|q| q.len() == boxes.len() * 8)
            || boxes
                .iter()
                .chain([&all])
                .any(|b| !b.is_finite() || b.width() <= 0. || b.height() <= 0.)
        {
            return Err(Text::new(
                "批注的位置不完整，不能改变颜色",
                "This annotation’s position is incomplete, so its color can’t be changed",
            )
            .into());
        }
        let mut draw = String::from("/G gs ");
        let fill = is(note, b"Subtype", b"Highlight");
        draw += &color(c, if fill { "rg" } else { "RG" });
        for b in boxes {
            let (x, y) = (b.x0 - all.x0, all.y1 - b.y1);
            let (w, h) = (b.width(), b.height());
            if fill {
                draw += &format!("{x:.2} {y:.2} {w:.2} {h:.2} re ");
                continue;
            }
            let line = (h / 16.).clamp(0.5, 2.);
            let y = y + if is(note, b"Subtype", b"StrikeOut") {
                h * 0.5
            } else {
                line
            };
            draw += &format!("{line:.2} w {x:.2} {y:.2} m ");
            if is(note, b"Subtype", b"Squiggly") {
                let steps = (w / (line * 2.)).ceil().clamp(2., 512.) as usize;
                for i in 1..=steps {
                    let x = x + w * i as f64 / steps as f64;
                    let y = y + (i % 2) as f64 * line * 2.;
                    draw += &format!("{x:.2} {y:.2} l ");
                }
            } else {
                draw += &format!("{:.2} {y:.2} l ", x + w);
            }
            draw += "S ";
        }
        if fill {
            draw += "f";
        }
        let mut blend = Dictionary::new();
        blend.set("Type", name("ExtGState"));
        blend.set("BM", name("Multiply"));
        let mut states = Dictionary::new();
        states.set("G", blend);
        let mut with = Dictionary::new();
        with.set("ExtGState", states);
        let face = self.face(page, (all.width(), all.height()), &draw, with);
        let mut looks = self.dict_in(note, b"AP").cloned().unwrap_or_default();
        self.forget_face(note);
        looks.set("N", face);
        note.set("C", array(c));
        note.set("AP", looks);
        Ok(())
    }

    /// Words with their upper left corner at `at`, as the dictionary of a note.
    fn words(&mut self, page: usize, at: Point, look: &Look) -> Result<Dictionary, Spoken> {
        let mut set = Set::new(look.style);
        let (lines, widest) = lines(&mut set, look);
        let (up, down) = set.height();
        let row = LINE * look.size;
        let wide = look.wide.unwrap_or(0.).max(widest);
        let size = (wide + 2. * PAD, lines.len() as f64 * row + 2. * PAD);
        let mut draw = String::new();
        if let Some(fill) = look.fill {
            draw += &color(fill, "rg");
            draw += &format!("0 0 {:.2} {:.2} re f ", size.0, size.1);
        }
        draw += "BT ";
        draw += &color(look.color, "rg");
        let base = (LINE - up - down) / 2. * look.size + up * look.size;
        for (n, line) in lines.iter().enumerate() {
            let y = size.1 - PAD - n as f64 * row - base;
            let runs = set.runs(line).map_err(fonts::why)?;
            let mut x = PAD;
            for run in runs {
                let slant = if set.flat(run.font) { 0.21 } else { 0. };
                draw += &format!("1 0 {slant} 1 {x:.2} {y:.2} Tm ");
                x += run.wide * look.size;
                let hex: String = run.bytes.iter().map(|b| format!("{b:02X}")).collect();
                draw += &format!("/F{} {:.2} Tf <{hex}> Tj ", run.font, look.size);
            }
        }
        draw += "ET";
        let mut fonts = Dictionary::new();
        for (n, id) in set.embed(self)? {
            fonts.set(format!("F{n}"), id);
        }
        let mut with = Dictionary::new();
        with.set("Font", fonts);
        let face = self.face(page, size, &draw, with);
        let mut looks = Dictionary::new();
        looks.set("N", face);
        let mut border = Dictionary::new();
        border.set("W", 0);
        let area = Rect::from_origin_size(at, size);
        let mut note = Dictionary::new();
        note.set("Subtype", name("FreeText"));
        note.set("Rect", array_of(self.area(page, area)));
        note.set("Contents", fonts::text(&look.text));
        note.set(
            "DA",
            Object::string_literal(format!(
                "{}/Helv {:.2} Tf",
                color(look.color, "rg"),
                look.size
            )),
        );
        note.set("FTFont", Object::string_literal(look.style.code()));
        note.set("BS", border);
        note.set("AP", looks);
        if let Some(fill) = look.fill {
            note.set("C", array(fill));
        }
        if let Some(wide) = look.wide {
            note.set("FTWide", Object::Real(wide));
        }
        Ok(note)
    }

    pub fn write_words(&mut self, page: usize, at: Point, look: &Look) -> Result<usize, Spoken> {
        self.change(page, |p| {
            let note = p.words(page, at, look)?;
            p.add_note(page, note)
        })
    }

    /// Writes other words where a note has some.
    pub fn rewrite(
        &mut self,
        page: usize,
        nth: usize,
        at: Point,
        look: &Look,
    ) -> Result<(), Spoken> {
        self.change(page, |p| {
            let notes = p.raw(page);
            let old = notes.get(nth).and_then(|n| p.note_of(n)).cloned();
            let mut old = old.ok_or(GONE)?;
            p.forget_face(&old);
            let new = p.words(page, at, look)?;
            for key in [&b"C"[..], b"FTWide", b"RC", b"DS", b"RD", b"CL", b"BE"] {
                old.remove(key);
            }
            for (key, value) in new.iter() {
                old.set(key.clone(), value.clone());
            }
            old.set("M", now());
            p.alter(page, nth, old)
        })
    }

    /// What a note looked like is not needed any more.
    fn forget_face(&mut self, note: &Dictionary) {
        let looks = self.dict_in(note, b"AP");
        match looks.map(|l| l.get(b"N").and_then(Object::as_reference)) {
            Some(Ok(id)) => self.drop(id),
            Some(Err(_)) => self.erase(),
            None => {}
        }
    }

    /// Puts a picture on a page.
    pub fn stick(&mut self, page: usize, area: Rect, bytes: &[u8]) -> Result<usize, Spoken> {
        self.change(page, |p| {
            let picture = p.picture(bytes).ok_or(Text::new(
                "这不是能放进来的图片",
                "This isn’t an image that can be added",
            ))?;
            let mut pictures = Dictionary::new();
            pictures.set("P", picture);
            let mut with = Dictionary::new();
            with.set("XObject", pictures);
            let (w, h) = (area.width(), area.height());
            let draw = format!("q {w:.2} 0 0 {h:.2} 0 0 cm /P Do Q");
            let face = p.face(page, (w, h), &draw, with);
            let mut looks = Dictionary::new();
            looks.set("N", face);
            let mut note = Dictionary::new();
            note.set("Subtype", name("Stamp"));
            note.set("Rect", array_of(p.area(page, area)));
            note.set("AP", looks);
            p.add_note(page, note)
        })
    }

    pub(super) fn picture(&mut self, bytes: &[u8]) -> Option<ObjectId> {
        let (bytes, kind, (w, h)) = photo::ready(bytes)?;
        let mut dict = Dictionary::new();
        dict.set("Type", name("XObject"));
        dict.set("Subtype", name("Image"));
        dict.set("Width", i64::from(w));
        dict.set("Height", i64::from(h));
        dict.set("BitsPerComponent", 8);
        let parts = (kind == "jpeg").then(|| jpeg_parts(&bytes)).flatten();
        if let Some(parts @ (1 | 3)) = parts {
            dict.set(
                "ColorSpace",
                name(if parts == 1 {
                    "DeviceGray"
                } else {
                    "DeviceRGB"
                }),
            );
            dict.set("Filter", name("DCTDecode"));
            return Some(self.add_stream(dict, bytes));
        }
        let (_, _, image) = photo::read(&bytes)?;
        let image = DynamicImage::ImageRgba8(image.to_rgba8());
        let all = image.as_rgba8()?;
        if all.pixels().any(|p| p.0[3] < 255) {
            let mut mask = dict.clone();
            mask.set("ColorSpace", name("DeviceGray"));
            mask.set("Filter", name("FlateDecode"));
            let clear: Vec<u8> = all.pixels().map(|p| p.0[3]).collect();
            let mask = self.add_stream(mask, packed(&clear)?);
            dict.set("SMask", mask);
        }
        dict.set("ColorSpace", name("DeviceRGB"));
        dict.set("Filter", name("FlateDecode"));
        let colors = image.to_rgb8().into_raw();
        Some(self.add_stream(dict, packed(&colors)?))
    }

    /// Moves a note, or makes a picture another size. Words get lines of another width.
    pub fn place(&mut self, page: usize, nth: usize, to: Rect) -> Result<(), Spoken> {
        let note = self.notes(page).into_iter().find(|n| n.nth == nth);
        let note = note.ok_or(GONE)?;
        let by = to.origin() - note.rect.origin();
        let same = (to.size() - note.rect.size()).to_vec2().hypot() < 0.01;
        if let (Some(look), false) = (&note.look, same) {
            let look = Look {
                wide: Some((to.width() - 2. * PAD).max(look.size)),
                ..look.clone()
            };
            return self.rewrite(page, nth, to.origin(), &look);
        }
        if note.kind != Kind::Picture && !same {
            return Err(Text::new(
                "这个批注只能整个移动",
                "This annotation can only be moved as a whole",
            )
            .into());
        }
        self.change(page, |p| {
            let notes = p.raw(page);
            let old = notes.get(nth).and_then(|n| p.note_of(n)).cloned();
            let mut dict = old.ok_or(GONE)?;
            if same {
                let view = p.leaves()[page].view;
                let on = view.inverse() * Affine::translate(by) * view;
                for key in [
                    &b"Rect"[..],
                    b"QuadPoints",
                    b"L",
                    b"Vertices",
                    b"CL",
                    b"InkList",
                ] {
                    if let Ok(value) = dict.get_deref(key, &p.doc).cloned() {
                        dict.set(key, moved(p, &value, on));
                    }
                }
            } else {
                dict.set("Rect", array_of(p.area(page, to)));
            }
            p.alter(page, nth, dict)
        })
    }

    /// Takes a note away.
    pub fn unnote(&mut self, page: usize, nth: usize) -> Result<(), Spoken> {
        self.change(page, |p| {
            let mut notes = p.raw(page);
            if nth >= notes.len() {
                return Err(GONE.into());
            }
            let gone = notes.remove(nth);
            match &gone {
                Object::Reference(id) => {
                    // The window that says more about it, and answers to it with theirs.
                    let mut all = vec![*id];
                    let mut next = 0;
                    while let Some(id) = all.get(next).copied() {
                        next += 1;
                        notes.retain(|n| {
                            let of = p
                                .note_of(n)
                                .filter(|d| is(d, b"Subtype", b"Popup") || d.has(b"IRT"));
                            let gone = of.is_some_and(|d| {
                                [&b"Parent"[..], b"IRT"].iter().any(|k| {
                                    d.get(k)
                                        .and_then(Object::as_reference)
                                        .is_ok_and(|r| r == id)
                                })
                            });
                            all.extend(n.as_reference().ok().filter(|_| gone));
                            !gone
                        });
                    }
                    all.into_iter().for_each(|id| p.drop(id));
                }
                _ => p.erase(),
            }
            p.set_notes(page, notes)
        })
    }
}

fn moved(p: &Paper, value: &Object, on: Affine) -> Object {
    let list = |v: &Object| p.doc.dereference(v).ok()?.1.as_array().ok().cloned();
    let Some(list) = list(value) else {
        return value.clone();
    };
    let deeper = |v: &Object| matches!(p.doc.dereference(v), Ok((_, Object::Array(_))));
    if list.iter().any(deeper) {
        return Object::Array(list.iter().map(|v| moved(p, v, on)).collect());
    }
    let all = list.as_chunks::<2>().0.iter().flat_map(|pair| {
        let [x, y] = numbers(&p.doc, &Object::Array(pair.to_vec())).unwrap_or_default();
        let to = on * Point::new(x, y);
        [to.x, to.y]
    });
    array(all)
}

fn packed(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut coder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    coder.write_all(bytes).ok()?;
    coder.finish().ok()
}

/// How many colours a JPEG file has.
fn jpeg_parts(bytes: &[u8]) -> Option<u8> {
    let mut at = 2;
    loop {
        let head = bytes.get(at..at + 4)?;
        if head[0] != 0xFF {
            return None;
        }
        match head[1] {
            0xFF => at += 1,
            0xC0..=0xCF if !matches!(head[1], 0xC4 | 0xC8 | 0xCC) => {
                return bytes.get(at + 9).copied()
            }
            0x01 | 0xD0..=0xD9 => at += 2,
            _ => at += 2 + usize::from(u16::from_be_bytes([head[2], head[3]])),
        }
    }
}
