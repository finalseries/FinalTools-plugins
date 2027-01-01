//! The letters of a page: what they say and where they are.

use hayro::hayro_interpret::font::{Glyph, GlyphRun};
use hayro::hayro_interpret::hayro_cmap::{BfString, WritingMode};
use hayro::hayro_interpret::{
    interpret_page, BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image,
    ImageDrawProps, InterpreterCache, InterpreterSettings, Paint, RenderContent, SoftMask,
};
use hayro::hayro_syntax::object::Dict;
use hayro::hayro_syntax::page::Page;
use hayro::kurbo::{Affine, BezPath, Point, Rect, Shape, Vec2};

/// What [`super::words`] marks an operator with, to know which letters are its.
pub const MARK: &[u8] = b"FinalToolsShow";

#[derive(Clone, Debug)]
pub struct Letter {
    pub text: Box<str>,
    /// Its box as the page is seen.
    pub rect: Rect,
    pub origin: Point,
    /// Which way it is written; the length is one.
    pub way: Vec2,
    /// The height of its font.
    pub size: f64,
    /// The size along the line: letters may be drawn wider than they are.
    pub em: f64,
    /// How far on the next one begins, in thousandths of that, by its font.
    pub wide: f64,
    pub code: u32,
    /// The operator that draws it, and which of its letters it is.
    pub by: Option<(u32, u32)>,
    pub color: [f64; 3],
    pub hidden: bool,
    pub upright: bool,
    /// Part of it is where the page shows nothing: past its edge, or past that of the frame it is in.
    pub cut: bool,
    /// There is a gap before it, as wide as a space.
    pub gap: bool,
    pub line: u32,
}

impl Letter {
    /// How far along its line it is.
    pub fn along(&self) -> f64 {
        self.origin.to_vec2().dot(self.way)
    }

    /// How far on the next one begins by its font.
    pub fn on(&self) -> f64 {
        self.wide / 1000. * self.em
    }
}

/// The letters of a page in the order they are drawn, which is the one they are read in for nearly all files.
#[derive(Debug, Default)]
pub struct Text {
    pub letters: Vec<Letter>,
    /// The first letter of each line and the union of its letters' boxes in drawing order.
    pub lines: Vec<(usize, Rect)>,
}

struct Reader {
    /// The frames that are open, each within the one before; the first is the page.
    frames: Vec<Rect>,
    letters: Vec<Letter>,
    marks: Vec<Option<u32>>,
    count: u32,
    /// The letters that were filled last, which are drawn again when they have an outline, too.
    last: Option<Vec<Drawn>>,
}

/// A letter as it is drawn: its number in the font, what it says and where.
type Drawn = (u32, String, [f64; 6]);

impl<'a> Device<'a> for Reader {
    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn push_clip_path(&mut self, clip: &ClipPath) {
        let last = self.frames.last().copied().unwrap_or(Rect::ZERO);
        self.frames.push(last.intersect(clip.path.bounding_box()));
    }
    fn push_transparency_group(
        &mut self,
        _: f32,
        _: Option<SoftMask<'a>>,
        _: BlendMode,
        _: bool,
        _: bool,
    ) {
    }
    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {}
    fn pop_clip(&mut self) {
        self.frames.pop();
    }
    fn pop_transparency_group(&mut self) {}

    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, mode: &DrawMode) {
        let by = self.marks.iter().rev().find_map(|m| *m);
        let glyphs = run.glyphs();
        if glyphs.is_empty() {
            return;
        }
        let drawn = glyphs.iter().map(|glyph| {
            let (text, code) = match &**glyph {
                Glyph::Outline(g) => (g.as_unicode(), g.char_code()),
                Glyph::Type3(g) => (g.as_unicode(), g.char_code()),
            };
            let to = props.transform * glyph.transform();
            (code, format!("{text:?}"), to.as_coeffs())
        });
        let this: Vec<_> = drawn.collect();
        if matches!(mode, DrawMode::Stroke(_)) {
            if self.last.take().is_some_and(|last| last == this) {
                return;
            }
        } else {
            self.last = matches!(mode, DrawMode::Fill(_)).then_some(this);
        }
        let color = match &props.paint {
            Paint::Color(c) => {
                let [r, g, b, _] = c.to_rgba().to_rgba8();
                [r, g, b].map(|n| f64::from(n) / 255.)
            }
            Paint::Pattern(_) => [0.; 3],
        };
        let upright = run.writing_mode() == WritingMode::Vertical;
        for glyph in glyphs {
            let (text, code, wide) = match &**glyph {
                Glyph::Outline(g) => (g.as_unicode(), g.char_code(), g.advance_width()),
                Glyph::Type3(g) => (g.as_unicode(), g.char_code(), g.advance_width()),
            };
            let text: Box<str> = match text {
                Some(BfString::Char(c)) => c.to_string().into(),
                Some(BfString::String(s)) => s.into(),
                None => "".into(),
            };
            let text = if text.chars().any(|c| c == '\0' || c == '\u{ad}') {
                text.replace('\0', "").replace('\u{ad}', "-").into()
            } else {
                text
            };
            let to = props.transform * glyph.transform();
            let [a, b, c, d, _, _] = to.as_coeffs();
            let (x, up) = (Vec2::new(a, b), Vec2::new(c, d));
            let wide = f64::from(wide.unwrap_or(500.));
            let shown = if upright { 1000. } else { wide };
            let rect = to.transform_rect_bbox(Rect::new(0., -200., shown, 850.));
            let way = if upright { -up } else { x };
            let way = way / way.hypot().max(1e-9);
            // Half as high as a small letter, at both its ends.
            let ends = [Point::new(shown * 0.1, 250.), Point::new(shown * 0.9, 250.)];
            let frame = self.frames.last().copied().unwrap_or(Rect::ZERO);
            let cut = !upright && ends.iter().any(|e| !frame.contains(to * *e));
            let n = self.count;
            self.count += 1;
            self.letters.push(Letter {
                text,
                rect,
                origin: to * Point::ZERO,
                way,
                size: up.hypot() * 1000.,
                em: if upright { up } else { x }.hypot() * 1000.,
                wide,
                code,
                by: by.map(|b| (b, n)),
                color,
                hidden: matches!(mode, DrawMode::Invisible),
                upright,
                cut,
                gap: false,
                line: 0,
            });
        }
    }

    fn begin_marked_content(&mut self, tag: &[u8], with: Option<&Dict<'_>>) {
        let nth = (tag == MARK).then(|| with?.get::<u32>(b"I")).flatten();
        if nth.is_some() {
            self.count = 0;
        }
        self.marks.push(nth);
    }

    fn end_marked_content(&mut self) {
        self.marks.pop();
    }
}

impl Text {
    pub fn of(page: &Page<'_>) -> Text {
        let cache = InterpreterCache::new();
        Text::with(page, &cache)
    }

    pub fn with<'a>(page: &Page<'a>, cache: &InterpreterCache<'a>) -> Text {
        let settings = InterpreterSettings {
            // Notes are not the text of the page.
            render_content: RenderContent::PAGE,
            ..Default::default()
        };
        let (w, h) = page.render_dimensions();
        let area = Rect::new(0., 0., w.into(), h.into());
        let view = Affine::new(page.initial_transform(true).as_coeffs());
        let mut context = Context::new(view, area, cache, page.xref(), settings);
        let mut reader = Reader {
            frames: vec![area],
            letters: Vec::new(),
            marks: Vec::new(),
            count: 0,
            last: None,
        };
        interpret_page(page, &mut context, &mut reader);
        let mut text = Text {
            letters: reader.letters,
            lines: Vec::new(),
        };
        text.letters
            .retain(|l| l.size > 0.01 && l.size.is_finite() && l.origin.is_finite());
        text.rule();
        text
    }

    /// Finds the lines and the gaps between words.
    fn rule(&mut self) {
        let mut line = 0;
        for i in 0..self.letters.len() {
            if i == 0 {
                self.lines.push((0, self.letters[0].rect));
                continue;
            }
            let (before, rest) = self.letters.split_at_mut(i);
            let (a, b) = (&before[i - 1], &mut rest[0]);
            let to = b.origin - a.origin;
            let on = to.dot(a.way) - a.on();
            let off = to.cross(a.way).abs();
            let same =
                a.way.dot(b.way) > 0.99 && off < 0.6 * a.size.max(b.size) && on > -1.5 * a.size;
            if same {
                b.line = line;
                let rect = &mut self.lines[line as usize].1;
                *rect = rect.union(b.rect);
            } else {
                line += 1;
                b.line = line;
                self.lines.push((i, b.rect));
            }
        }
        for nth in 0..self.lines.len() {
            let range = self.line(nth);
            let letters = &mut self.letters[range];
            let gaps = |w: &[Letter]| {
                let gap = w[1].along() - w[0].along() - w[0].on();
                gap / w[0].em.max(1e-6)
            };
            let mut all: Vec<f64> = letters.windows(2).map(gaps).collect();
            let gaps = all.clone();
            all.sort_by(f64::total_cmp);
            // Letters may be set apart all along the line.
            let usual = all.get(all.len() / 2).map_or(0., |g| g.max(0.));
            let usual = if all.len() > 3 { usual } else { 0. };
            for (i, gap) in gaps.into_iter().enumerate() {
                let empty = blank(&letters[i].text) || blank(&letters[i + 1].text);
                letters[i + 1].gap = gap > usual + 0.18 && !empty;
            }
        }
    }

    /// The letters of a line.
    pub fn line(&self, nth: usize) -> std::ops::Range<usize> {
        let end = self.lines.get(nth + 1).map_or(self.letters.len(), |l| l.0);
        self.lines[nth].0..end
    }

    /// The place between two letters nearest to a point.
    pub fn at(&self, p: Point) -> usize {
        let near = |rect: &Rect| {
            let x = (rect.x0 - p.x).max(p.x - rect.x1).max(0.);
            let y = (rect.y0 - p.y).max(p.y - rect.y1).max(0.);
            // A line beside the mouse is meant more than one above it.
            x + 3. * y
        };
        let lines = self.lines.iter().enumerate();
        let best = lines.min_by(|a, b| near(&a.1 .1).total_cmp(&near(&b.1 .1)));
        let Some((nth, _)) = best else { return 0 };
        let range = self.line(nth);
        for i in range.clone() {
            let l = &self.letters[i];
            let half = l.on() / 2.;
            if (p - l.origin).dot(l.way) < half {
                return i;
            }
        }
        range.end
    }

    /// The letter of the line at a point, or of the nearest one where the point is between lines.
    pub fn near(&self, p: Point) -> Option<usize> {
        if let Some(at) = self.under(p) {
            return Some(at);
        }
        let away = |rect: &Rect| (rect.y0 - p.y).max(p.y - rect.y1).max(0.);
        let lines = self.lines.iter().enumerate();
        let beside = lines.filter(|(_, (_, rect))| {
            let most = (rect.width().min(rect.height()) * 0.6).max(3.);
            (rect.x0 - 3. ..=rect.x1 + 3.).contains(&p.x) && away(rect) < most
        });
        let (nth, _) = beside.min_by(|a, b| away(&a.1 .1).total_cmp(&away(&b.1 .1)))?;
        let line = self.line(nth);
        let of = |i: &usize| {
            let rect = self.letters[*i].rect;
            (rect.x0 - p.x).max(p.x - rect.x1).max(0.) + away(&rect)
        };
        line.min_by(|a, b| of(a).total_cmp(&of(b)))
    }

    /// The letters around one that are read as one piece: those of its line that no wide gap parts, as between columns.
    /// Only letters that `may` are in it.
    pub fn piece(&self, at: usize, may: impl Fn(&Letter) -> bool) -> std::ops::Range<usize> {
        let letters = &self.letters;
        let joined = |a: usize, b: usize| {
            let (a, b) = (&letters[a], &letters[b]);
            let gap = b.along() - a.along() - a.on();
            a.line == b.line && may(a) && may(b) && gap.abs() < 1.6 * a.size.max(b.size)
        };
        let (mut from, mut to) = (at, at + 1);
        while from > 0 && joined(from - 1, from) {
            from -= 1;
        }
        while to < letters.len() && joined(to - 1, to) {
            to += 1;
        }
        // Spaces at the ends are of no use to anybody.
        let empty = |i: usize| letters[i].text.trim().is_empty();
        while to > at + 1 && empty(to - 1) {
            to -= 1;
        }
        while from < at && empty(from) {
            from += 1;
        }
        from..to
    }

    /// The letter under a point.
    pub fn under(&self, p: Point) -> Option<usize> {
        // A gap in a later line can reveal a letter drawn underneath it.
        for (nth, &(start, rect)) in self.lines.iter().enumerate().rev() {
            if !rect.contains(p) {
                continue;
            }
            let letters = &self.letters[self.line(nth)];
            if let Some(i) = letters.iter().rposition(|l| l.rect.contains(p)) {
                return Some(start + i);
            }
        }
        None
    }

    /// The word around a letter.
    pub fn word(&self, at: usize) -> (usize, usize) {
        let Some(l) = self.letters.get(at) else {
            return (at, at);
        };
        let kind = |l: &Letter| {
            let c = l.text.chars().next().unwrap_or(' ');
            (c.is_alphanumeric(), c.is_whitespace(), (c as u32) < 0x2E80)
        };
        let of = kind(l);
        let (mut from, mut to) = (at, at + 1);
        while from > 0 {
            let (a, b) = (&self.letters[from - 1], &self.letters[from]);
            if b.gap || a.line != b.line || kind(a) != of {
                break;
            }
            from -= 1;
        }
        while to < self.letters.len() {
            let b = &self.letters[to];
            if b.gap || b.line != l.line || kind(b) != of {
                break;
            }
            to += 1;
        }
        (from, to)
    }

    /// What letters say, one line below another.
    pub fn words(&self, range: std::ops::Range<usize>) -> String {
        let mut out = String::new();
        for i in range.clone() {
            let l = &self.letters[i];
            if i > range.start {
                if self.letters[i - 1].line != l.line {
                    out.push('\n');
                } else if l.gap {
                    out.push(' ');
                }
            }
            out.push_str(&l.text);
        }
        out
    }

    /// The boxes around letters, one for each part of a line.
    pub fn boxes(&self, range: std::ops::Range<usize>) -> Vec<Rect> {
        if range.is_empty() {
            return Vec::new();
        }
        let first = self.letters[range.start].line as usize;
        let last = self.letters[range.end - 1].line as usize;
        (first..last + 1)
            .map(|nth| {
                let line = self.line(nth);
                if range.start <= line.start && line.end <= range.end {
                    return self.lines[nth].1;
                }
                let start = line.start.max(range.start);
                let end = line.end.min(range.end);
                self.letters[start + 1..end]
                    .iter()
                    .fold(self.letters[start].rect, |rect, l| rect.union(l.rect))
            })
            .collect()
    }

    /// What the page says, to look for something in it.
    pub fn index(&self) -> Index {
        let (mut text, mut from) = (String::new(), Vec::new());
        for (i, l) in self.letters.iter().enumerate() {
            let broken = i > 0 && self.letters[i - 1].line != l.line;
            if (l.gap || broken) && !text.ends_with(' ') {
                // The end of a line is no space between ideographs.
                let wide = |t: &str| t.chars().any(|c| c as u32 >= 0x2E80);
                if !(broken && wide(&l.text) && wide(&self.letters[i - 1].text)) {
                    from.push((text.len() as u32, i as u32));
                    text.push(' ');
                }
            }
            for c in l.text.chars() {
                // Several spaces are one, as in what is looked for.
                if !c.is_whitespace() {
                    from.push((text.len() as u32, i as u32));
                    text.extend(c.to_lowercase());
                } else if !text.ends_with(' ') {
                    from.push((text.len() as u32, i as u32));
                    text.push(' ');
                }
            }
        }
        Index { text, from }
    }
}

/// The text of a page in small letters, and which letter of the page each part of it is.
#[derive(Debug, Default)]
pub struct Index {
    text: String,
    from: Vec<(u32, u32)>,
}

impl Index {
    /// Where something is said, whatever its capitals and wherever its lines end. `what` is in small letters.
    pub fn find(&self, what: &str) -> Vec<(usize, usize)> {
        let what = what.split_whitespace().collect::<Vec<_>>().join(" ");
        if what.is_empty() {
            return Vec::new();
        }
        let letter = |at: usize| {
            let n = self.from.partition_point(|f| f.0 as usize <= at);
            self.from[n.max(1) - 1].1 as usize
        };
        self.text
            .match_indices(&what)
            .map(|(at, _)| (letter(at), letter(at + what.len() - 1) + 1))
            .collect()
    }
}

fn blank(text: &str) -> bool {
    text.chars().all(char::is_whitespace)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn letter(x: f64, y: f64) -> Letter {
        Letter {
            text: "a".into(),
            rect: Rect::new(x, y, x + 8., y + 10.),
            origin: Point::new(x, y + 8.),
            way: Vec2::new(1., 0.),
            size: 10.,
            em: 10.,
            wide: 800.,
            code: 97,
            by: None,
            color: [0.; 3],
            hidden: false,
            upright: false,
            cut: false,
            gap: false,
            line: 0,
        }
    }

    #[test]
    fn selection_boxes_match_the_selected_letters_on_each_line() {
        let mut text = Text::default();
        assert!(text.boxes(0..0).is_empty());
        for y in [20., 0., 10.] {
            text.letters
                .extend([letter(0., y), letter(6., y + 2.), letter(24., y)]);
        }
        text.rule();
        assert_eq!(text.lines.len(), 3);
        for start in 0..=text.letters.len() {
            for end in start..=text.letters.len() {
                let expected: Vec<_> = text.letters[start..end]
                    .chunk_by(|a, b| a.line == b.line)
                    .map(|line| {
                        line.iter()
                            .map(|l| l.rect)
                            .reduce(|a, b| a.union(b))
                            .unwrap()
                    })
                    .collect();
                assert_eq!(text.boxes(start..end), expected, "{start}..{end}");
            }
        }
    }

    #[test]
    fn hit_testing_sees_through_gaps_in_overlapping_lines() {
        let mut text = Text::default();
        assert_eq!(text.under(Point::ZERO), None);
        text.letters = vec![
            letter(7., 0.),
            letter(0., 0.),
            letter(4., 0.),
            letter(16., 0.),
        ];
        text.rule();
        assert_eq!(text.lines.len(), 2);
        assert_eq!(text.under(Point::new(7., 0.)), Some(2));
        assert_eq!(text.under(Point::new(12., 0.)), Some(0));
        for x in -1..=25 {
            for y in [-1., 0., 9., 10.] {
                let p = Point::new(f64::from(x), y);
                let expected = text.letters.iter().rposition(|l| l.rect.contains(p));
                assert_eq!(text.under(p), expected, "{p:?}");
            }
        }
    }
}
