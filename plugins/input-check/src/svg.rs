//! Draws the shapes of the devices, which are written as the paths of an SVG.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use gpui::{
    point, px, Background, Bounds, Corners, ElementId, Hsla, LineCap, LineJoin, Path, PathBuilder,
    PathStyle, Pixels, Point, RenderImage, Rgba, StrokeOptions, Window,
};
use image::{Frame, RgbaImage};

type P = (f32, f32);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Move(P),
    Line(P),
    /// Two that it is drawn to, and its end.
    Curve(P, P, P),
    Close,
}

fn number(path: &str, i: &mut usize) -> Option<f32> {
    let bytes = path.as_bytes();
    while bytes.get(*i).is_some_and(|c| b" ,\n".contains(c)) {
        *i += 1;
    }
    let from = *i;
    let mut dot = false;
    while let Some(&c) = bytes.get(*i) {
        let more = c.is_ascii_digit() || (c == b'-' && *i == from) || (c == b'.' && !dot);
        if !more {
            break;
        }
        dot |= c == b'.';
        *i += 1;
    }
    path[from..*i].parse().ok()
}

fn steps(path: &str) -> Vec<Step> {
    read(path).0
}

/// The commands `M L H V C S Q Z`, absolute and relative. Anything else ends it: then it is false that all was read.
fn read(path: &str) -> (Vec<Step>, bool) {
    let mut steps = Vec::new();
    let bytes = path.as_bytes();
    let (mut i, mut command) = (0, b' ');
    let (mut at, mut start): (P, P) = ((0., 0.), (0., 0.));
    // The second point of the curve before, for a smooth one.
    let mut handle = None;
    // A command without its numbers.
    let mut bare = false;
    loop {
        while bytes.get(i).is_some_and(|c| b" ,\n".contains(c)) {
            i += 1;
        }
        let Some(&c) = bytes.get(i) else { break };
        if c.is_ascii_alphabetic() {
            if bare {
                return (steps, false);
            }
            (command, i) = (c, i + 1);
            bare = !command.eq_ignore_ascii_case(&b'z');
            if !bare {
                steps.push(Step::Close);
                (at, handle) = (start, None);
            }
            continue;
        }
        let relative = command.is_ascii_lowercase();
        let from = if relative { at } else { (0., 0.) };
        let i = &mut i;
        let pair = |i: &mut usize| Some((from.0 + number(path, i)?, from.1 + number(path, i)?));
        let step = (move || {
            Some(match command.to_ascii_uppercase() {
                b'M' => Step::Move(pair(i)?),
                b'L' => Step::Line(pair(i)?),
                b'C' => Step::Curve(pair(i)?, pair(i)?, pair(i)?),
                b'S' => {
                    let h: P = handle.unwrap_or(at);
                    Step::Curve((2. * at.0 - h.0, 2. * at.1 - h.1), pair(i)?, pair(i)?)
                }
                b'Q' => {
                    let (q, end) = (pair(i)?, pair(i)?);
                    let near = |p: P| (p.0 + (q.0 - p.0) / 1.5, p.1 + (q.1 - p.1) / 1.5);
                    Step::Curve(near(at), near(end), end)
                }
                b'H' => Step::Line((from.0 + number(path, i)?, at.1)),
                b'V' => Step::Line((at.0, from.1 + number(path, i)?)),
                _ => return None,
            })
        })();
        let Some(step) = step else {
            return (steps, false);
        };
        (handle, bare) = (None, false);
        match step {
            Step::Move(p) => {
                (at, start) = (p, p);
                // More pairs after the first are lines.
                command = if relative { b'l' } else { b'L' };
            }
            Step::Line(p) => at = p,
            Step::Curve(_, h, p) => {
                // A smooth curve goes on from one of its own kind only.
                let same = matches!(command.to_ascii_uppercase(), b'C' | b'S');
                (at, handle) = (p, same.then_some(h));
            }
            Step::Close => {}
        }
        steps.push(step);
    }
    (steps, !bare)
}

/// The part of the curve from its start to `t`.
fn part_of(from: P, (a, b, to): (P, P, P), t: f32) -> (P, P, P) {
    let mix = |p: P, q: P| (p.0 + (q.0 - p.0) * t, p.1 + (q.1 - p.1) * t);
    let (ab, bc, cd) = (mix(from, a), mix(a, b), mix(b, to));
    let (abc, bcd) = (mix(ab, bc), mix(bc, cd));
    (ab, abc, mix(abc, bcd))
}

/// Device drawings have a small, nearly fixed sequence of static outlines.
/// A slot is only a lookup hint. Check the shape and the exact transform before reuse.
#[derive(Default)]
struct Paths {
    next: usize,
    saved: Vec<Outline>,
}

const MAX_PATHS: usize = 32;

struct Outline {
    shape: Shape,
    steps: Vec<Step>,
    to: [u32; 6],
    path: Path,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Shape {
    Fill(&'static str),
    Line(&'static str, u32),
    Dashes(&'static str, [u32; 3]),
    DashedRing([u32; 6]),
}

/// What is drawn on: the numbers of an SVG, and where they are in the window.
#[derive(Clone, Copy)]
pub struct Sheet<'a> {
    paths: Option<&'a RefCell<Paths>>,
    /// `x' = 0x + 2y + 4`, `y' = 1x + 3y + 5`, as in an SVG.
    to: [f32; 6],
}

impl Sheet<'_> {
    /// The view box begins at `corner`, and one of its units is `scale` pixels.
    pub fn new(bounds: Bounds<Pixels>, corner: P, scale: f32) -> Sheet<'static> {
        let x = f32::from(bounds.origin.x) - corner.0 * scale;
        let y = f32::from(bounds.origin.y) - corner.1 * scale;
        Sheet {
            paths: None,
            to: [scale, 0., 0., scale, x, y],
        }
    }

    fn with(&self, [a, b, c, d, e, f]: [f32; 6]) -> Self {
        let t = self.to;
        let turn = |x: f32, y: f32| (t[0] * x + t[2] * y, t[1] * x + t[3] * y);
        let ((a, b), (c, d), (e, f)) = (turn(a, b), turn(c, d), turn(e, f));
        Sheet {
            paths: self.paths,
            to: [a, b, c, d, e + t[4], f + t[5]],
        }
    }

    pub fn moved(&self, x: f32, y: f32) -> Self {
        self.with([1., 0., 0., 1., x, y])
    }

    /// Left and right changed, about the line at `x`.
    pub fn mirrored(&self, x: f32) -> Self {
        self.with([-1., 0., 0., 1., 2. * x, 0.])
    }

    /// Turned by quarters, clockwise.
    pub fn turned(&self, middle: P, quarters: usize) -> Self {
        let (sin, cos) = [(0., 1.), (1., 0.), (0., -1.), (-1., 0.)][quarters % 4];
        let (x, y) = middle;
        let (e, f) = (x - x * cos + y * sin, y - x * sin - y * cos);
        self.with([cos, sin, -sin, cos, e, f])
    }

    fn at(&self, (x, y): P) -> Point<Pixels> {
        let t = self.to;
        point(
            px(t[0] * x + t[2] * y + t[4]),
            px(t[1] * x + t[3] * y + t[5]),
        )
    }

    fn scale(&self) -> f32 {
        self.to[0].hypot(self.to[1])
    }

    /// GPUI keeps this state for consecutive frames of this drawing in this window.
    pub fn with_paths(
        &self,
        id: ElementId,
        window: &mut Window,
        draw: impl FnOnce(&Sheet, &mut Window),
    ) {
        window.with_global_id(id, |id, window| {
            window.with_element_state(id, |paths: Option<Paths>, window| {
                let paths = RefCell::new(paths.unwrap_or_default());
                let sheet = Sheet {
                    paths: Some(&paths),
                    to: self.to,
                };
                draw(&sheet, window);
                let mut paths = paths.into_inner();
                paths.saved.truncate(paths.next);
                paths.next = 0;
                ((), paths)
            });
        });
    }

    fn build(&self, steps: &[Step], mut path: PathBuilder) -> Option<Path> {
        for step in steps {
            match *step {
                Step::Move(p) => path.move_to(self.at(p)),
                Step::Line(p) => path.line_to(self.at(p)),
                Step::Curve(a, b, p) => path.cubic_bezier_to(self.at(p), self.at(a), self.at(b)),
                Step::Close => path.close(),
            }
        }
        path.build().ok()
    }

    fn draw(
        &self,
        steps: &[Step],
        pen: PathBuilder,
        color: impl Into<Background>,
        window: &mut Window,
    ) {
        if let Some(path) = self.build(steps, pen) {
            window.paint_path(path, color);
        }
    }

    fn outline(
        &self,
        shape: Shape,
        steps: impl FnOnce() -> Vec<Step>,
        pen: impl FnOnce() -> PathBuilder,
    ) -> Option<Path> {
        let Some(paths) = self.paths else {
            return self.build(&steps(), pen());
        };
        let mut paths = paths.borrow_mut();
        let index = paths.next;
        if index == MAX_PATHS {
            return self.build(&steps(), pen());
        }
        let to = self.to.map(f32::to_bits);
        if let Some(old) = paths.saved.get_mut(index).filter(|old| old.shape == shape) {
            // During a resize or slide only the parsed SVG commands carry over.
            if old.to != to {
                old.path = self.build(&old.steps, pen())?;
                old.to = to;
            }
        } else {
            let steps = steps();
            let path = self.build(&steps, pen())?;
            paths.saved.truncate(index);
            paths.saved.push(Outline {
                shape,
                steps,
                to,
                path,
            });
        }
        paths.next += 1;
        Some(paths.saved[index].path.clone())
    }

    pub fn fill(&self, path: &'static str, color: impl Into<Background>, window: &mut Window) {
        if let Some(path) = self.outline(Shape::Fill(path), || steps(path), PathBuilder::fill) {
            window.paint_path(path, color);
        }
    }

    fn pen(&self, width: f32) -> PathBuilder {
        PathBuilder::fill().with_style(PathStyle::Stroke(StrokeOptions {
            line_width: width * self.scale(),
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Default::default()
        }))
    }

    pub fn line(&self, path: &'static str, width: f32, color: Hsla, window: &mut Window) {
        let shape = Shape::Line(path, width.to_bits());
        if let Some(path) = self.outline(shape, || steps(path), || self.pen(width)) {
            window.paint_path(path, color);
        }
    }

    fn dashed_pen(&self, width: f32, dash: [f32; 2]) -> PathBuilder {
        let dash = dash.map(|d| px(d * self.scale()));
        PathBuilder::stroke(px(width * self.scale())).dash_array(&dash)
    }

    pub fn dashes(
        &self,
        path: &'static str,
        width: f32,
        dash: [f32; 2],
        color: Hsla,
        window: &mut Window,
    ) {
        let shape = Shape::Dashes(path, [width, dash[0], dash[1]].map(f32::to_bits));
        if let Some(path) = self.outline(shape, || steps(path), || self.dashed_pen(width, dash)) {
            window.paint_path(path, color);
        }
    }

    /// The first part of a path that is one curve.
    pub fn line_to(&self, path: &str, part: f32, width: f32, color: Hsla, window: &mut Window) {
        if let [Step::Move(from), Step::Curve(a, b, to)] = steps(path)[..] {
            let (a, b, to) = part_of(from, (a, b, to), part.clamp(0., 1.));
            let steps = [Step::Move(from), Step::Curve(a, b, to)];
            self.draw(&steps, self.pen(width), color, window);
        }
    }

    pub fn disc(&self, middle: P, r: f32, color: impl Into<Background>, window: &mut Window) {
        self.draw(&circle(middle, r), PathBuilder::fill(), color, window);
    }

    pub fn ring(&self, middle: P, r: f32, width: f32, color: Hsla, window: &mut Window) {
        self.draw(&circle(middle, r), self.pen(width), color, window);
    }

    pub fn dashed_ring(
        &self,
        middle: P,
        r: f32,
        width: f32,
        dash: [f32; 2],
        color: Hsla,
        window: &mut Window,
    ) {
        let shape =
            Shape::DashedRing([middle.0, middle.1, r, width, dash[0], dash[1]].map(f32::to_bits));
        if let Some(path) = self.outline(
            shape,
            || circle(middle, r).to_vec(),
            || self.dashed_pen(width, dash),
        ) {
            window.paint_path(path, color);
        }
    }

    /// Through points, and what is inside if it is closed.
    pub fn trace(&self, points: &[P], width: f32, color: Hsla, window: &mut Window) {
        let Some((first, rest)) = points.split_first() else {
            return;
        };
        let mut steps = vec![Step::Move(*first)];
        steps.extend(rest.iter().map(|p| Step::Line(*p)));
        self.draw(&steps, self.pen(width), color, window);
        if first == &points[points.len() - 1] && points.len() > 2 {
            self.draw(&steps, PathBuilder::fill(), color.opacity(0.09), window);
        }
    }

    /// A soft shadow of a shape, which GPUI has only for boxes. It is made once and then a picture like any other.
    pub fn shadow(&self, path: &'static str, color: Hsla, window: &mut Window) {
        thread_local! {
            static MADE: RefCell<HashMap<(usize, u32), Shadow>> = RefCell::default();
        }
        let which = (path.as_ptr() as usize, u32::from(Rgba::from(color)));
        let shadow = MADE.with(|made| {
            let mut made = made.borrow_mut();
            let new = || Shadow::new(&steps(path), color);
            made.entry(which).or_insert_with(new).clone()
        });
        let sheet = self.moved(0., 20.);
        let (x, y) = shadow.corner;
        let bounds = Bounds::from_corners(
            sheet.at((x, y)),
            sheet.at((x + shadow.size.0, y + shadow.size.1)),
        );
        let _ = window.paint_image(bounds, bounds, Corners::default(), shadow.picture, 0, false);
    }
}

#[derive(Clone)]
struct Shadow {
    /// Where it lies among the numbers of the shape, one pixel for each.
    corner: P,
    size: P,
    picture: Arc<RenderImage>,
}

impl Shadow {
    fn new(steps: &[Step], color: Hsla) -> Shadow {
        /// Half of what each of three passes takes together, which is as good as a bell of 20.
        const REACH: usize = 19;
        const ROOM: f32 = 3. * REACH as f32;
        let points = outline(steps);
        let least = |f: fn(&P) -> f32| points.iter().map(f).fold(f32::MAX, f32::min).floor();
        let most = |f: fn(&P) -> f32| points.iter().map(f).fold(f32::MIN, f32::max).ceil();
        let corner = (least(|p| p.0) - ROOM, least(|p| p.1) - ROOM);
        let size = (
            most(|p| p.0) + ROOM - corner.0,
            most(|p| p.1) + ROOM - corner.1,
        );
        let (w, h) = (size.0 as usize, size.1 as usize);
        let mut dark = inside(&points, corner, w, h);
        blur(&mut dark, w, REACH);
        let Rgba { r, g, b, a } = color.into();
        let byte = |v: f32| (v * 255.).round() as u8;
        let ink = [byte(b), byte(g), byte(r)];
        let pixels = dark.iter().flat_map(|d| {
            let [b, g, r] = ink;
            [b, g, r, byte(a * d)]
        });
        let picture = RgbaImage::from_raw(w as u32, h as u32, pixels.collect());
        let frames = vec![Frame::new(picture.unwrap_or_default())];
        Shadow {
            corner,
            size,
            picture: Arc::new(RenderImage::new(frames)),
        }
    }
}

/// The corners of the shape, with curves of 16 lines. Of one that is a single line round.
fn outline(steps: &[Step]) -> Vec<P> {
    let mut points: Vec<P> = Vec::new();
    for step in steps {
        match *step {
            Step::Move(p) | Step::Line(p) => points.push(p),
            Step::Curve(a, b, p) => {
                let from = points.last().copied().unwrap_or(a);
                points.extend((1..=16).map(|n| part_of(from, (a, b, p), n as f32 / 16.).2));
            }
            Step::Close => {}
        }
    }
    points
}

/// 1 for each pixel whose middle is within, 0 for the others.
fn inside(points: &[P], corner: P, w: usize, h: usize) -> Vec<f32> {
    let mut pixels = vec![0.; w * h];
    let mut cuts = Vec::new();
    for (row, line) in pixels.chunks_exact_mut(w).enumerate() {
        let y = corner.1 + row as f32 + 0.5;
        let next = points.iter().cycle().skip(1);
        let crossings = (points.iter().zip(next))
            .filter(|(p, q)| (p.1 <= y) != (q.1 <= y))
            .map(|(p, q)| p.0 + (y - p.1) / (q.1 - p.1) * (q.0 - p.0) - corner.0);
        cuts.clear();
        cuts.extend(crossings);
        cuts.sort_by(f32::total_cmp);
        for cut in cuts.as_chunks::<2>().0 {
            let (from, to) = (cut[0].round() as usize, cut[1].round() as usize);
            line[from.min(w)..to.min(w)].fill(1.);
        }
    }
    pixels
}

/// Three box blurs. Keep the sum for each column so both passes read whole rows.
fn blur(pixels: &mut [f32], w: usize, reach: usize) {
    // Add, average, then subtract in the same order on both axes.
    let slide = |sum: &mut f32, entering: f32, leaving: f32| {
        *sum += entering;
        let mean = (*sum / (2 * reach + 1) as f32).clamp(0., 1.);
        *sum -= leaving;
        mean
    };
    // Leave a zero border on each side of a row, and above and below the image.
    let mut padded = vec![0.; w + 2 * reach];
    let mut rows = vec![0.; pixels.len() + 2 * reach * w];
    let mut sums = vec![0.; w];
    for _ in 0..3 {
        let middle = &mut rows[reach * w..reach * w + pixels.len()];
        for (row, out) in pixels.chunks_exact(w).zip(middle.chunks_exact_mut(w)) {
            padded[reach..reach + w].copy_from_slice(row);
            let mut sum: f32 = row.iter().take(reach).sum();
            for (x, dst) in out.iter_mut().enumerate() {
                *dst = slide(&mut sum, padded[x + 2 * reach], padded[x]);
            }
        }

        sums.fill(0.);
        for row in middle.chunks_exact(w).take(reach) {
            for (sum, value) in sums.iter_mut().zip(row) {
                *sum += value;
            }
        }
        for (y, out) in pixels.chunks_exact_mut(w).enumerate() {
            let entering = &rows[(y + 2 * reach) * w..][..w];
            let leaving = &rows[y * w..][..w];
            for x in 0..w {
                out[x] = slide(&mut sums[x], entering[x], leaving[x]);
            }
        }
    }
}

fn circle((x, y): P, r: f32) -> [Step; 6] {
    // How far the handles of a quarter are.
    let h = r * 0.5523;
    [
        Step::Move((x + r, y)),
        Step::Curve((x + r, y + h), (x + h, y + r), (x, y + r)),
        Step::Curve((x - h, y + r), (x - r, y + h), (x - r, y)),
        Step::Curve((x - r, y - h), (x - h, y - r), (x, y - r)),
        Step::Curve((x + h, y - r), (x + r, y - h), (x + r, y)),
        Step::Close,
    ]
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Whether all of a path is understood.
    pub fn is_whole(path: &str) -> bool {
        let (steps, whole) = read(path);
        whole && !steps.is_empty()
    }

    #[test]
    fn an_outline_needs_the_same_shape_and_exact_transform() {
        let paths = RefCell::new(Paths::default());
        let sheet = Sheet {
            paths: Some(&paths),
            to: [1., 0., 0., 1., 20., 20.],
        };
        const TRIANGLE: &str = "M0 0L8 0L0 8Z";
        let fill = Shape::Fill(TRIANGLE);
        let first = sheet
            .outline(fill, || steps(TRIANGLE), PathBuilder::fill)
            .unwrap();
        paths.borrow_mut().next = 0;
        let reused = sheet
            .outline(fill, || panic!("parsed twice"), || panic!("built twice"))
            .unwrap();
        let curves = |path| {
            let mask = gpui::ContentMask {
                bounds: Bounds::from_corners(point(px(0.), px(0.)), point(px(100.), px(100.))),
            };
            let painted = gpui::PaintedPath::new(path, 1.25, mask, gpui::black().into());
            let mut curves = Vec::new();
            painted.append_to(&mut Vec::new(), &mut curves, &mut Vec::new());
            assert!(!curves.is_empty());
            curves
        };
        assert_eq!(curves(first), curves(reused));
        for changed in [
            sheet.moved(0.125, 0.),
            sheet.mirrored(2.),
            sheet.turned((2., 2.), 1),
        ] {
            paths.borrow_mut().next = 0;
            let actual = changed
                .outline(fill, || panic!("parsed again"), PathBuilder::fill)
                .unwrap();
            let expected = changed
                .build(&steps(TRIANGLE), PathBuilder::fill())
                .unwrap();
            assert_eq!(curves(actual), curves(expected));
        }
        paths.borrow_mut().next = 0;
        let line = Shape::Line(TRIANGLE, 1_f32.to_bits());
        let actual = sheet
            .outline(line, || steps(TRIANGLE), || sheet.pen(1.))
            .unwrap();
        let expected = sheet.build(&steps(TRIANGLE), sheet.pen(1.)).unwrap();
        assert_eq!(curves(actual), curves(expected));
    }

    #[test]
    fn paths_beyond_the_limit_are_still_built() {
        let paths = RefCell::new(Paths::default());
        let sheet = Sheet {
            paths: Some(&paths),
            to: [1., 0., 0., 1., 0., 0.],
        };
        for n in 0..MAX_PATHS + 2 {
            let path = "M0 0H5V5Z";
            assert!(sheet
                .moved(n as f32, 0.)
                .outline(Shape::Fill(path), || steps(path), PathBuilder::fill)
                .is_some());
        }
        assert_eq!(paths.borrow().saved.len(), MAX_PATHS);
    }

    #[test]
    fn paths_are_read() {
        use Step::*;
        let all = steps("M1 2h3v-1.5l.5.5zM0,0L-1-1");
        let line = [Line((4., 2.)), Line((4., 0.5)), Line((4.5, 1.))];
        assert_eq!(all[0], Move((1., 2.)));
        assert_eq!(all[1..4], line);
        assert_eq!(all[4..], [Close, Move((0., 0.)), Line((-1., -1.))]);
        let two = steps("M10 10c1 0 2 1 2 2 0 1 0 2-1 3S5 5 6 6");
        assert_eq!(two[1], Curve((11., 10.), (12., 11.), (12., 12.)));
        assert_eq!(two[2], Curve((12., 13.), (12., 14.), (11., 15.)));
        assert_eq!(two[3], Curve((10., 16.), (5., 5.), (6., 6.)));
        let smooth = steps("M0 0Q3 3 6 0S9 0 12 0");
        assert_eq!(smooth[2], Curve((6., 0.), (9., 0.), (12., 0.)));
        assert!(is_whole("M0 0Q1 1 2 0Z") && is_whole("M0 0h1 2 "));
        for cut in [
            "M0 0 1 1A1 1 0 0 0 2 2",
            "M0 0L1",
            "M0 0L",
            "M0 0LZ",
            "M0 0Z1",
            "",
        ] {
            assert!(!is_whole(cut), "{cut}");
        }
    }

    #[test]
    fn sheets_are_turned_and_mirrored() {
        let sheet = Sheet {
            paths: None,
            to: [2., 0., 0., 2., 10., 0.],
        };
        let at = |s: Sheet, p| {
            let p = s.at(p);
            (f32::from(p.x), f32::from(p.y))
        };
        assert_eq!(at(sheet, (1., 1.)), (12., 2.));
        assert_eq!(at(sheet.mirrored(5.), (1., 1.)), (28., 2.));
        assert_eq!(at(sheet.turned((5., 5.), 1), (5., 0.)), (30., 10.));
        assert_eq!(at(sheet.turned((5., 5.), 3), (5., 0.)), (10., 10.));
        assert_eq!(at(sheet.moved(1., 2.), (0., 0.)), (12., 4.));
        let half = part_of((0., 0.), ((0., 1.), (2., 1.), (2., 0.)), 0.5);
        assert_eq!(half.2, (1., 0.75));
    }

    #[test]
    fn a_dot_in_the_corner_blurs_into_the_zero_border() {
        let mut pixels = [0.; 5 * 3];
        pixels[10] = 1.;
        blur(&mut pixels, 5, 1);
        // Three sums of three starting from [1, 0, ...] give [1, 1, ...],
        // then [2, 2, 1, ...], then [4, 5, 3, 1, ...] on each axis.
        for (row, vertical) in pixels.as_chunks::<5>().0.iter().zip([3., 5., 4.]) {
            for (pixel, horizontal) in row.iter().zip([4., 5., 3., 1., 0.]) {
                let expected = horizontal * vertical / 3_f32.powi(6);
                assert!((pixel - expected).abs() < f32::EPSILON);
            }
        }
    }

    #[test]
    fn a_shadow_is_dark_in_the_middle_and_gone_at_the_rim() {
        let square = steps("M0 0H200V200H0Z");
        let color = gpui::black().opacity(0.6);
        let shadow = Shadow::new(&square, color);
        assert_eq!((shadow.corner, shadow.size), ((-57., -57.), (314., 314.)));
        let pixels = shadow.picture.as_bytes(0).unwrap();
        let dark = |x: usize, y: usize| pixels[(y * 314 + x) * 4 + 3];
        assert_eq!(dark(157, 157), 153);
        assert_eq!(dark(0, 157), 0);
        // Half of it at the edge of the shape, on all sides alike.
        assert!(dark(57, 157).abs_diff(76) < 3, "{}", dark(57, 157));
        assert!(dark(157, 256).abs_diff(76) < 3, "{}", dark(157, 256));
        assert!(dark(157, 57) > dark(157, 40));
    }
}
