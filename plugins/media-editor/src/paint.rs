//! A picture with what was done to it, as dots: the part that is on the screen, or all of it for a file. Both are made here in
//! the same way, so that what is kept is what was seen.
//!
//! Colours count for as much as is seen of them everywhere here, as in [`tiny_skia`].

use std::thread;

use tiny_skia::{FillRule, LineCap, LineJoin, Paint, PathBuilder, PixmapMut, Stroke, Transform};

use crate::look::{mapped, Look, Mark, Rect, Shape};

/// Smaller copies are made until one is no longer than this.
const SMALL: u32 = 1024;
/// The side of a square of what is behind a picture that can be seen through.
const CHECK: usize = 8;

struct Level {
    w: u32,
    h: u32,
    dots: Vec<u8>,
}

/// A picture as it was opened, and again in half its size, and half of that.
pub struct Source {
    pub size: (u32, u32),
    /// Something may be seen through.
    pub clear: bool,
    levels: Vec<Level>,
    /// As it came, if something may be seen through: of a dot that is hardly seen little of the colour is left above.
    own: Vec<u8>,
}

impl Source {
    /// Of rows from the top, with how much is seen of each dot beside its colour.
    pub fn new(size: (u32, u32), mut rgba: Vec<u8>, clear: bool) -> Source {
        let own = if clear { rgba.clone() } else { Vec::new() };
        if clear {
            for dot in rgba.as_chunks_mut::<4>().0 {
                *dot = seen(*dot);
            }
        }
        let mut levels = vec![Level {
            w: size.0,
            h: size.1,
            dots: rgba,
        }];
        while let Some(last) = levels.last().filter(|l| l.w.max(l.h) > SMALL) {
            let half = half(last);
            levels.push(half);
        }
        Source {
            size,
            clear,
            levels,
            own,
        }
    }
}

/// A dot whose colours are as much as is seen of them.
fn seen([r, g, b, a]: [u8; 4]) -> [u8; 4] {
    [part(r, a), part(g, a), part(b, a), a]
}

/// `c` of 255 parts of `a`.
fn part(c: u8, a: u8) -> u8 {
    ((u32::from(c) * u32::from(a) + 127) / 255) as u8
}

/// So many threads at once: the others are for whoever else is at the computer.
fn threads() -> usize {
    thread::available_parallelism().map_or(2, |n| n.get().div_ceil(2).min(8))
}

/// Does all rows of a picture, each of `row` bytes, on a few threads.
fn rows(to: &mut [u8], row: usize, with: impl Fn(usize, &mut [u8]) + Sync) {
    if to.is_empty() || row == 0 {
        return;
    }
    let count = to.len() / row;
    // Not worth a thread.
    let threads = if to.len() < 1 << 18 { 1 } else { threads() };
    let each = count.div_ceil(threads);
    thread::scope(|scope| {
        for (n, some) in to.chunks_mut(each * row).enumerate() {
            let with = &with;
            let mut work = move || {
                for (y, row) in some.chunks_exact_mut(row).enumerate() {
                    with(n * each + y, row);
                }
            };
            match threads {
                1 => work(),
                _ => drop(scope.spawn(work)),
            }
        }
    });
}

fn half(of: &Level) -> Level {
    let (w, h) = (of.w.div_ceil(2), of.h.div_ceil(2));
    let from = of.dots.as_chunks::<4>().0;
    let wide = of.w as usize;
    let mut dots = vec![0; w as usize * h as usize * 4];
    rows(&mut dots, w as usize * 4, |y, row| {
        let one = &from[2 * y * wide..][..wide];
        let two = &from[(2 * y + 1).min(of.h as usize - 1) * wide..][..wide];
        for (x, to) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (a, b) = (2 * x, (2 * x + 1).min(wide - 1));
            for (c, to) in to.iter_mut().enumerate() {
                let sum = [one[a][c], one[b][c], two[a][c], two[b][c]];
                *to = ((sum.into_iter().map(u32::from).sum::<u32>() + 2) / 4) as u8;
            }
        }
    });
    Level { w, h, dots }
}

/// What is to be made: so many dots, each so many of those on the screen or in the file, of a part of what comes of a look.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    pub wide: u32,
    pub high: u32,
    /// The place in the whole where the first dot is, in dots of this size.
    pub left: f32,
    pub top: f32,
    /// How many of these dots one of the whole is, in both directions.
    pub zoom: (f32, f32),
    /// Dots that are seen as squares are to be squares.
    pub sharp: bool,
}

impl Part {
    /// All of it, as it is.
    pub fn all((wide, high): (u32, u32)) -> Part {
        Part {
            wide,
            high,
            left: 0.,
            top: 0.,
            zoom: (1., 1.),
            sharp: false,
        }
    }

    /// From the dots of the whole to those that are made.
    fn transform(&self) -> Transform {
        Transform::from_row(self.zoom.0, 0., 0., self.zoom.1, -self.left, -self.top)
    }

    pub fn of_picture(&self, look: &Look) -> Transform {
        look.transform().post_concat(self.transform())
    }
}

/// Of which dots, and of how much of each, one is made.
struct Sums {
    /// The first of them, and where its parts begin.
    first: Vec<(u32, u32)>,
    parts: Vec<f32>,
    /// Each is one that is there, in order.
    plain: bool,
}

/// `count` dots along one side, the edges of which are at `at(0)`, `at(1)` and so on. Nothing beside `low..high` is taken: it
/// may have been cut off so that nobody sees it.
fn sums(count: u32, (low, high): (u32, u32), sharp: bool, at: impl Fn(f64) -> f64) -> Sums {
    let mut made = Sums {
        first: Vec::with_capacity(count as usize + 1),
        parts: Vec::new(),
        plain: true,
    };
    let (lowest, highest) = (i64::from(low), i64::from(high) - 1);
    for n in 0..count {
        let (a, b) = (at(f64::from(n)), at(f64::from(n) + 1.));
        let (a, b) = (a.min(b), a.max(b));
        let begins = made.parts.len() as u32;
        let wide = b - a;
        let middle = (a + b) / 2.;
        let exact = (wide - 1.).abs() < 1e-4 && (a - a.round()).abs() < 1e-3;
        if exact || (sharp && wide < 1.) {
            let one = (middle.floor() as i64).clamp(lowest, highest);
            made.first.push((one as u32, begins));
            made.parts.push(1.);
            made.plain &= exact && one == i64::from(low) + i64::from(n);
            continue;
        }
        made.plain = false;
        let mut take = |from: i64, to: i64, how: &dyn Fn(i64) -> f64| {
            let (first, last) = (from.clamp(lowest, highest), to.clamp(lowest, highest));
            let mut parts = vec![0.; (last - first + 1) as usize];
            for n in from..=to {
                parts[(n.clamp(lowest, highest) - first) as usize] += how(n);
            }
            let sum: f64 = parts.iter().sum();
            made.first.push((first as u32, begins));
            made.parts.extend(parts.iter().map(|p| (p / sum) as f32));
        };
        if wide >= 1. {
            // All that lies under it, each for as much as does.
            let to = ((b - 1e-6).ceil() as i64 - 1).max(a.floor() as i64);
            take(a.floor() as i64, to, &|n| {
                (b.min(n as f64 + 1.) - a.max(n as f64)).max(1e-9)
            });
        } else {
            // The curve of Catmull and Rom through the four around it.
            let from = (middle - 0.5).floor() as i64;
            take(from - 1, from + 2, &|n| {
                let x = (middle - 0.5 - n as f64).abs();
                match x {
                    x if x < 1. => 1.5 * x * x * x - 2.5 * x * x + 1.,
                    x if x < 2. => -0.5 * x * x * x + 2.5 * x * x - 4. * x + 2.,
                    _ => 0.,
                }
            });
        }
    }
    made.first.push((0, made.parts.len() as u32));
    made
}

impl Sums {
    fn count(&self) -> usize {
        self.first.len() - 1
    }

    fn of(&self, n: usize) -> (usize, &[f32]) {
        let (first, from) = self.first[n];
        let to = self.first[n + 1].1;
        (first as usize, &self.parts[from as usize..to as usize])
    }
}

/// The picture alone, without marks.
pub fn base(source: &Source, look: &Look, part: &Part) -> Vec<u8> {
    let (mut dots, level) = made(source, look, part, source.levels.len() - 1);
    let (crop, cell) = (look.crop, 1u32 << level);
    let whole = |n: u32, all: u32| n.is_multiple_of(cell) || n == all;
    if whole(crop.x, 0)
        && whole(crop.y, 0)
        && whole(crop.x + crop.w, source.size.0)
        && whole(crop.y + crop.h, source.size.1)
    {
        return dots;
    }
    // A dot of the smaller copy has some in it that are left and some that were cut off, and was not taken. Those that are
    // made of it, which are no more than these at each edge, are made of the picture itself.
    const EDGE: f32 = 3.;
    let size = look.size();
    let ends = |left: f32, zoom: f32, full: u32, count: u32| {
        let (low, high) = (-left, full as f32 * zoom - left);
        let clip = |n: f32| n.clamp(0., count as f32) as u32;
        [
            (clip(low.floor()), clip(low.floor() + EDGE)),
            (clip(high.ceil() - EDGE), clip(high.ceil())),
        ]
    };
    let x = ends(part.left, part.zoom.0, size.0, part.wide).map(|x| (x, (0, part.high)));
    let y = ends(part.top, part.zoom.1, size.1, part.high).map(|y| ((0, part.wide), y));
    for ((left, right), (top, bottom)) in x.into_iter().chain(y) {
        if left >= right || top >= bottom {
            continue;
        }
        let some = Part {
            wide: right - left,
            high: bottom - top,
            left: part.left + left as f32,
            top: part.top + top as f32,
            ..*part
        };
        let (edge, _) = made(source, look, &some, 0);
        let from = edge.chunks_exact(some.wide as usize * 4);
        let to = dots.chunks_exact_mut(part.wide as usize * 4);
        for (to, from) in to.skip(top as usize).zip(from) {
            to[left as usize * 4..right as usize * 4].copy_from_slice(from);
        }
    }
    dots
}

/// The same, and of which of the copies it was made: of none that is smaller than `least`. Of what was cut off nothing is in it.
fn made(source: &Source, look: &Look, part: &Part, least: usize) -> (Vec<u8>, usize) {
    let back = part.of_picture(look).invert().unwrap_or_default();
    // Of the picture's two sides, which goes along the rows that are made?
    let turned = look.turns % 2 == 1;
    let (a, b) = (mapped(back, (0., 0.)), mapped(back, (1., 1.)));
    let step = (f64::from((b.0 - a.0).abs()), f64::from((b.1 - a.1).abs()));
    // The smallest copy that has at least as many dots as are made.
    let most = step.0.min(step.1).max(1.).log2().floor() as usize;
    let most = match part.zoom == (1., 1.) && part.wide == look.size().0 {
        true => 0,
        false => most.min(least),
    };
    let crop = look.crop;
    // Its dots that have nothing in them of what was cut off.
    let within = |level: usize, from: u32, long: u32, all: u32| {
        let to = from + long;
        let high = if to == all {
            to.div_ceil(1 << level)
        } else {
            to >> level
        };
        (from.div_ceil(1 << level), high)
    };
    let inside = |level: usize| {
        let x = within(level, crop.x, crop.w, source.size.0);
        let y = within(level, crop.y, crop.h, source.size.1);
        (x.0 < x.1 && y.0 < y.1).then_some((level, x, y))
    };
    // The picture itself always has some.
    let found = (0..=most).rev().find_map(inside);
    let (level, by_x, by_y) = found.expect("a part with a dot in it");
    let (of, less) = (&source.levels[level], f64::from(1u32 << level));
    // Edges by the numbers themselves: a large picture has more dots than such small numbers tell apart.
    let (full, seen) = (
        look.size(),
        if turned {
            (crop.h, crop.w)
        } else {
            (crop.w, crop.h)
        },
    );
    let along = |n: f64, left: f32, zoom: f32, full: u32, seen: u32, low: u32, other: bool| {
        let at = (n + f64::from(left)) / f64::from(zoom) * f64::from(seen) / f64::from(full);
        let at = if other { f64::from(seen) - at } else { at };
        (f64::from(low) + at) / less
    };
    let turns = look.turns % 4;
    let (low_x, low_y) = if turned {
        (crop.y, crop.x)
    } else {
        (crop.x, crop.y)
    };
    let (other_x, other_y) = (matches!(turns, 1 | 2), matches!(turns, 2 | 3));
    let columns = |n: f64| along(n, part.left, part.zoom.0, full.0, seen.0, low_x, other_x);
    let lines = |n: f64| along(n, part.top, part.zoom.1, full.1, seen.1, low_y, other_y);
    let (x, y) = if turned { (by_y, by_x) } else { (by_x, by_y) };
    let columns = sums(part.wide, x, part.sharp, columns);
    let lines = sums(part.high, y, part.sharp, lines);

    let (wide, row) = (of.w as usize, part.wide as usize * 4);
    let mut to = vec![0; row * part.high as usize];
    let from = of.dots.as_chunks::<4>().0;
    if !turned && columns.plain && lines.plain {
        rows(&mut to, row, |y, to| {
            let at = lines.of(y).0 * wide + columns.of(0).0;
            to.copy_from_slice(from[at..at + part.wide as usize].as_flattened());
        });
        return (to, level);
    }
    // Where the dot is that is so far along the one side and the other.
    let index = |along: usize, across: usize| match turned {
        false => across * wide + along,
        true => along * wide + across,
    };
    rows(&mut to, row, |y, to| {
        let (top, down) = lines.of(y);
        let to = to.as_chunks_mut::<4>().0;
        if let ([_], true) = (down, columns.parts.len() == columns.count()) {
            for (x, to) in to.iter_mut().enumerate() {
                *to = from[index(columns.of(x).0, top)];
            }
            return;
        }
        for (x, to) in to.iter_mut().enumerate() {
            let (left, right) = columns.of(x);
            let mut sum = [0f32; 4];
            for (n, down) in down.iter().enumerate() {
                let mut line = [0f32; 4];
                for (m, right) in right.iter().enumerate() {
                    let dot = from[index(left + m, top + n)];
                    for c in 0..4 {
                        line[c] += f32::from(dot[c]) * right;
                    }
                }
                for c in 0..4 {
                    sum[c] += line[c] * down;
                }
            }
            let seen = (sum[3] + 0.5).clamp(0., 255.);
            // No colour is more than is seen of it.
            *to = [sum[0], sum[1], sum[2], sum[3]].map(|c| (c + 0.5).clamp(0., seen) as u8);
        }
    });
    (to, level)
}

/// Draws marks on what [`base`] made of the same part.
pub fn marks<'a>(
    dots: &mut [u8],
    look: &Look,
    part: &Part,
    marks: impl IntoIterator<Item = &'a Mark>,
) {
    let to = part.of_picture(look);
    let all: Vec<&Mark> = marks.into_iter().collect();
    let mut on = |mark: &Mark| draw(dots, (part.wide, part.high), to, mark, look);
    for (n, mark) in all.iter().enumerate() {
        if matches!(mark.shape, Shape::Mosaic(..)) {
            // What a cover above it hides is not to be in the colour of its squares, which are seen beside the cover.
            let above = all[n + 1..].iter();
            above
                .filter(|m| matches!(m.shape, Shape::Cover(..)))
                .for_each(|m| on(m));
        }
        on(mark);
    }
}

/// [`base`] has already made dots of the picture as it is, those beside
/// a cover of what is below it too where the picture is made larger: [`Look::drawn`] has all of these, so they are
/// covered as well. The test `what_is_hidden_changes_nothing_beside_it` compares every dot.
fn draw(dots: &mut [u8], (wide, high): (u32, u32), to: Transform, mark: &Mark, look: &Look) {
    let all = Rect::of((0., 0.), (wide as f32, high as f32));
    let at = look.drawn(mark).through(to);
    if at.right < all.left || at.bottom < all.top || at.left > all.right || at.top > all.bottom {
        return;
    }
    match mark.shape {
        Shape::Mosaic(..) => return mosaic(dots, wide, high, to, look.block(mark), at),
        Shape::Cover(..) => return cover(dots, wide, high, at),
        _ => {}
    }
    let Some(mut place) = PixmapMut::from_bytes(dots, wide, high) else {
        return;
    };
    let [r, g, b] = mark.color;
    let mut paint = Paint::default();
    paint.set_color_rgba8(r, g, b, 255);
    let stroke = Stroke {
        width: mark.stroke(),
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Default::default()
    };
    let mut path = PathBuilder::new();
    match &mark.shape {
        Shape::Pen(all) => match all.as_slice() {
            [] => return,
            [(x, y)] => {
                path.push_circle(*x, *y, mark.stroke() / 2.);
                if let Some(path) = path.finish() {
                    place.fill_path(&path, &paint, FillRule::Winding, to, None);
                }
                return;
            }
            [first, .., last] => {
                path.move_to(first.0, first.1);
                // Through the middle between each two, so that it has no corners.
                for two in all[1..].windows(2) {
                    let (a, b) = (two[0], two[1]);
                    path.quad_to(a.0, a.1, (a.0 + b.0) / 2., (a.1 + b.1) / 2.);
                }
                path.line_to(last.0, last.1);
            }
        },
        Shape::Arrow(from, tip) => {
            let (long, half) = mark.head();
            let (x, y) = (tip.0 - from.0, tip.1 - from.1);
            let far = x.hypot(y).max(1e-3);
            let (x, y) = (x / far, y / far);
            let neck = (tip.0 - x * long, tip.1 - y * long);
            let mut head = PathBuilder::new();
            head.move_to(tip.0, tip.1);
            head.line_to(neck.0 - y * half, neck.1 + x * half);
            head.line_to(neck.0 + y * half, neck.1 - x * half);
            head.close();
            if let Some(head) = head.finish() {
                place.fill_path(&head, &paint, FillRule::Winding, to, None);
            }
            path.move_to(from.0, from.1);
            // A little into the head, or a line would be seen between the two.
            path.line_to(neck.0 + x * long * 0.3, neck.1 + y * long * 0.3);
        }
        Shape::Frame(a, b) => {
            let r = Rect::of(*a, *b);
            path.move_to(r.left, r.top);
            path.line_to(r.right, r.top);
            path.line_to(r.right, r.bottom);
            path.line_to(r.left, r.bottom);
            path.close();
        }
        Shape::Words { letters, .. } => {
            if let Some(path) = &letters.path {
                let to = to.pre_concat(mark.letters_to_picture());
                place.fill_path(path, &paint, FillRule::Winding, to, None);
            }
            return;
        }
        Shape::Cover(..) | Shape::Mosaic(..) => return,
    }
    if let Some(path) = path.finish() {
        place.stroke_path(&path, &paint, &stroke, to, None);
    }
}

/// The whole dots a place touches, of those that are there: from where to where, in both directions.
fn whole(at: Rect, wide: u32, high: u32) -> [usize; 4] {
    // What only touches one by a hair is not on it.
    let low = |n: f32, most: u32| (n + 0.01).floor().clamp(0., most as f32) as usize;
    let high_ = |n: f32, most: u32| (n - 0.01).ceil().clamp(0., most as f32) as usize;
    [
        low(at.left, wide),
        low(at.top, high),
        high_(at.right, wide),
        high_(at.bottom, high),
    ]
}

/// Every dot it touches is of one colour: at an edge that is half as dark something could still be made out.
fn cover(dots: &mut [u8], wide: u32, high: u32, at: Rect) {
    let [left, top, right, bottom] = whole(at, wide, high);
    let dots = dots.as_chunks_mut::<4>().0;
    for y in top..bottom {
        let row = y * wide as usize;
        dots[row + left..(row + right).max(row + left)].fill([17, 17, 17, 255]);
    }
}

fn mosaic(dots: &mut [u8], wide: u32, high: u32, to: Transform, block: f32, at: Rect) {
    let [left, top, right, bottom] = whole(at, wide, high);
    if left >= right || top >= bottom {
        return;
    }
    // The squares are those of the picture, so they stay where they are when it is moved, and are the same in the file. Only
    // those that are seen are made.
    let other = to.invert().unwrap_or_default();
    let seen = Rect::of((left as f32, top as f32), (right as f32, bottom as f32)).through(other);
    let along = |from: f32, to: f32| (from / block).floor() as i32..=(to / block).floor() as i32;
    let dots = dots.as_chunks_mut::<4>().0;
    let wide = wide as usize;
    let edge = |n: f32, low: usize, high: usize| (n.round().max(0.) as usize).clamp(low, high);
    for y in along(seen.top, seen.bottom) {
        for x in along(seen.left, seen.right) {
            let from = (x as f32 * block, y as f32 * block);
            let square = Rect::of(from, (from.0 + block, from.1 + block)).through(to);
            let (x0, x1) = (
                edge(square.left, left, right),
                edge(square.right, left, right),
            );
            let (y0, y1) = (
                edge(square.top, top, bottom),
                edge(square.bottom, top, bottom),
            );
            let count = ((x1 - x0) * (y1 - y0)) as u64;
            if count == 0 {
                continue;
            }
            let mut sum = [count / 2; 4];
            for row in y0..y1 {
                for dot in &dots[row * wide + x0..row * wide + x1] {
                    for c in 0..4 {
                        sum[c] += u64::from(dot[c]);
                    }
                }
            }
            let one = sum.map(|c| (c / count) as u8);
            for row in y0..y1 {
                dots[row * wide + x0..row * wide + x1].fill(one);
            }
        }
    }
}

/// All of it for a file, with how much is seen of each dot beside its whole colour.
pub fn whole_picture(source: &Source, look: &Look) -> Vec<u8> {
    let part = Part::all(look.size());
    let mut dots = base(source, look, &part);
    marks(&mut dots, look, &part, look.marks.iter().map(|m| &**m));
    if source.clear {
        let back = look.transform().invert().unwrap_or_default();
        let own = source.own.as_chunks::<4>().0;
        let own = |x: usize, y: usize| {
            let (x, y) = mapped(back, (x as f32 + 0.5, y as f32 + 0.5));
            own[y as usize * source.size.0 as usize + x as usize]
        };
        let full = look.is_full_size();
        // In a mosaic the colour of a dot can be that of its square by chance, and is not to be told more exactly.
        let mosaics = look.marks.iter();
        let mosaics: Vec<_> = mosaics
            .filter(|m| matches!(m.shape, Shape::Mosaic(..)))
            .map(|m| {
                whole(
                    look.drawn(m).through(look.transform()),
                    part.wide,
                    part.high,
                )
            })
            .collect();
        rows(&mut dots, part.wide as usize * 4, |y, row| {
            let mosaics = mosaics.iter().filter(|m| (m[1]..m[3]).contains(&y));
            let mosaics: Vec<_> = mosaics.map(|m| m[0]..m[2]).collect();
            for (x, dot) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let of = u32::from(dot[3]);
                if of == 0 {
                    // The colour of what nobody sees is not told.
                    continue;
                }
                // Where nothing was done it is what it was.
                let own_ = full && !mosaics.iter().any(|m| m.contains(&x));
                let was = if own_ { own(x, y) } else { [0; 4] };
                *dot = match seen(was) == *dot {
                    true => was,
                    false => {
                        let whole = |c: u8| ((u32::from(c) * 255 + of / 2) / of).min(255) as u8;
                        [whole(dot[0]), whole(dot[1]), whole(dot[2]), dot[3]]
                    }
                };
            }
        });
    }
    dots
}

/// Dots as the screen takes them, on squares where something is seen through. `x` and `y` are where the first is, so that the
/// squares of two parts meet.
pub fn for_screen(dots: &mut [u8], wide: u32, clear: bool, (x, y): (usize, usize), dark: bool) {
    let tones = if dark { [44, 58] } else { [255, 232] };
    rows(dots, wide as usize * 4, |row, dots| {
        for (n, dot) in dots.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let [r, g, b, a] = *dot;
            *dot = [b, g, r, 255];
            if clear && a < 255 {
                let tone = tones[((x + n) / CHECK + (y + row) / CHECK) % 2];
                let behind = part(tone, 255 - a);
                *dot = [b, g, r, 255].map(|c| c.saturating_add(behind));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::look::tests::mark;

    /// Each dot says where it is.
    fn source(w: u32, h: u32) -> Source {
        let dot = |n: u32| [(n % w) as u8, (n / w) as u8, 99, 255];
        let dots = (0..w * h).flat_map(dot).collect();
        Source::new((w, h), dots, false)
    }

    fn flat(size: (u32, u32), color: [u8; 4]) -> Source {
        let dots = color.repeat((size.0 * size.1) as usize);
        Source::new(size, dots, color[3] < 255)
    }

    fn dot(dots: &[u8], wide: u32, x: u32, y: u32) -> [u8; 4] {
        dots.as_chunks::<4>().0[(y * wide + x) as usize]
    }

    #[test]
    fn nothing_done_changes_no_dot() {
        let source = source(60, 40);
        let dots = whole_picture(&source, &Look::new((60, 40)));
        assert_eq!(dots, source.levels[0].dots);
    }

    #[test]
    fn a_part_of_it_turned_has_the_same_dots() {
        let source = source(60, 40);
        let mut look = Look::new((60, 40));
        look.cut(Rect::of((10., 5.), (40., 25.)));
        let dots = whole_picture(&source, &look);
        assert_eq!(dot(&dots, 30, 0, 0), [10, 5, 99, 255]);
        assert_eq!(dot(&dots, 30, 29, 19), [39, 24, 99, 255]);
        // Top left, top right and bottom left, after each quarter.
        for three in [
            [(10, 24), (10, 5), (39, 24)],
            [(39, 24), (10, 24), (39, 5)],
            [(39, 5), (39, 24), (10, 5)],
        ] {
            look.turn();
            let (w, h) = look.size();
            let dots = whole_picture(&source, &look);
            for ((x, y), is) in [(0, 0), (w - 1, 0), (0, h - 1)].into_iter().zip(three) {
                assert_eq!(
                    dot(&dots, w, x, y)[..2],
                    [is.0, is.1],
                    "{} quarters",
                    look.turns
                );
            }
        }
    }

    #[test]
    fn one_colour_stays_it_at_any_size() {
        let source = flat((1500, 900), [200, 100, 50, 255]);
        let mut look = Look::new((1500, 900));
        look.cut(Rect::of((3., 7.), (1400., 801.)));
        for wide in [1, 90, 700, 1050, 1397, 2100] {
            look.widen(wide);
            let dots = whole_picture(&source, &look);
            assert!(
                dots.as_chunks::<4>()
                    .0
                    .iter()
                    .all(|d| *d == [200, 100, 50, 255]),
                "{wide}"
            );
        }
    }

    #[test]
    fn half_the_size_is_the_middle_of_four() {
        let source = Source::new(
            (2, 2),
            [[0; 3], [100; 3], [200; 3], [100; 3]]
                .map(|c| [c[0], c[1], c[2], 255])
                .concat(),
            false,
        );
        let mut look = Look::new((2, 2));
        look.widen(1);
        assert_eq!(whole_picture(&source, &look), [100, 100, 100, 255]);
    }

    #[test]
    fn what_was_cut_off_is_not_seen_at_the_edge() {
        // White, and black from the 20th on.
        let dots: Vec<u8> = (0..40 * 4u32)
            .flat_map(|n| {
                if n % 40 < 20 {
                    [255; 4]
                } else {
                    [0, 0, 0, 255]
                }
            })
            .collect();
        let source = Source::new((40, 4), dots, false);
        let mut look = Look::new((40, 4));
        look.cut(Rect::of((0., 0.), (20., 4.)));
        for wide in [7, 13, 33, 77] {
            look.widen(wide);
            assert!(
                whole_picture(&source, &look).iter().all(|c| *c == 255),
                "{wide}"
            );
        }
    }

    #[test]
    fn what_was_cut_off_is_not_seen_from_afar() {
        // White, and black around it.
        let (w, h) = (2048, 1500);
        let dot = |n: u32| {
            let (x, y) = (n % w, n / w);
            let inside = (1..w - 1).contains(&x) && (1..h - 1).contains(&y);
            [if inside { 255 } else { 0 }; 3]
        };
        let dots = (0..w * h).flat_map(|n| {
            let [r, g, b] = dot(n);
            [r, g, b, 255]
        });
        let source = Source::new((w, h), dots.collect(), false);
        let mut look = Look::new((w, h));
        look.cut(Rect::of((1., 1.), (2047., 1499.)));
        let part = Part {
            wide: 1023,
            high: 749,
            zoom: (0.5, 0.5),
            ..Part::all(look.size())
        };
        assert!(base(&source, &look, &part).iter().all(|c| *c == 255));
    }

    #[test]
    fn what_is_left_at_the_edge_is_seen_from_afar() {
        // One line of white beside what was cut off, on each side.
        let (w, h) = (2048, 1024);
        let dot = |n: u32| {
            let (x, y) = (n % w, n / w);
            let line = x == 1 || x == w - 2 || y == 1 || y == h - 2;
            let c = if line { 255 } else { 0 };
            [c, c, c, 255]
        };
        let source = Source::new((w, h), (0..w * h).flat_map(dot).collect(), false);
        for turns in 0..4 {
            let mut look = Look::new((w, h));
            look.cut(Rect::of((1., 1.), (2047., 1023.)));
            look.turns = turns;
            let (wide, high) = look.size();
            let part = Part {
                wide: wide / 2,
                high: high / 2,
                zoom: (0.5, 0.5),
                ..Part::all((wide, high))
            };
            let dots = base(&source, &look, &part);
            for (x, y) in [
                (0, 200),
                (200, 0),
                (part.wide - 1, 200),
                (200, part.high - 1),
            ] {
                let is = dot_of(&dots, part.wide, x, y);
                assert!(is.abs_diff(128) < 2, "{is} at {x}, {y}, {turns} turns");
            }
            assert_eq!(dot_of(&dots, part.wide, 200, 200), 0);
        }
    }

    fn dot_of(dots: &[u8], wide: u32, x: u32, y: u32) -> u8 {
        dot(dots, wide, x, y)[0]
    }

    #[test]
    fn a_mosaic_hides_in_a_small_picture_and_in_one_that_is_hardly_seen() {
        // White and black, one beside the other.
        let board = |n: u32| match (n % 640 / 10 + n / 640 / 10).is_multiple_of(2) {
            true => [255; 4],
            false => [0, 0, 0, 255],
        };
        let source = Source::new((640, 400), (0..640 * 400).flat_map(board).collect(), false);
        let mut look = Look::new((640, 400));
        let hides = |a, b| Arc::new(mark(Shape::Mosaic(a, b)));
        look.marks.push(hides((0., 0.), (640., 400.)));
        look.widen(64);
        let dots = whole_picture(&source, &look);
        let inside = dots.as_chunks::<4>().0.iter();
        assert!(inside.clone().filter(|d| (64..192).contains(&d[0])).count() > 64 * 40 * 9 / 10);

        // Both colours are the same when so little is seen of them, and stay so.
        let faint = |n: u32| [if n.is_multiple_of(2) { 100 } else { 0 }, 0, 0, 1];
        let source = Source::new((40, 40), (0..1600).flat_map(faint).collect(), true);
        let mut look = Look::new((40, 40));
        look.marks.push(hides((10., 10.), (30., 30.)));
        let dots = whole_picture(&source, &look);
        assert_eq!(dot(&dots, 40, 20, 20), dot(&dots, 40, 21, 20));
        assert_ne!(dot(&dots, 40, 2, 2), dot(&dots, 40, 3, 2));
    }

    #[test]
    fn what_is_hardly_seen_keeps_its_colour() {
        let dot = |n: u8| [100 + n, 4 * n, 250, n % 5];
        let dots: Vec<u8> = (0..60).flat_map(dot).collect();
        let source = Source::new((10, 6), dots.clone(), true);
        let was = dots.as_chunks::<4>().0;
        let mut look = Look::new((10, 6));
        look.cut(Rect::of((2., 1.), (10., 6.)));
        for turns in 0..4 {
            look.turns = turns;
            let made = whole_picture(&source, &look);
            for (n, dot) in made.as_chunks::<4>().0.iter().enumerate() {
                let n = n as u32;
                let (x, y) = (n % look.size().0, n / look.size().0);
                let (x, y) = look.back((x as f32 + 0.5, y as f32 + 0.5));
                let was = was[y as usize * 10 + x as usize];
                assert_eq!(*dot, if was[3] == 0 { [0; 4] } else { was });
            }
        }
    }

    #[test]
    fn a_cover_leaves_nothing_at_any_size() {
        let source = source(200, 120);
        let mut look = Look::new((200, 120));
        look.marks
            .push(Arc::new(mark(Shape::Cover((20.4, 30.6), (80.2, 60.3)))));
        for wide in [200, 133, 61, 350] {
            look.widen(wide);
            let (w, h) = look.size();
            let dots = whole_picture(&source, &look);
            let k = w as f32 / 200.;
            for y in (30.6 * k) as u32..=((60.3 * k) as u32).min(h - 1) {
                for x in (20.4 * k) as u32..=(80.2 * k) as u32 {
                    assert_eq!(dot(&dots, w, x, y), [17, 17, 17, 255], "{x}, {y} of {w}");
                }
            }
            assert_eq!(dot(&dots, w, 0, 0)[2], 99);
        }
    }

    #[test]
    fn what_is_hidden_changes_nothing_beside_it() {
        // The same but for what is hidden, the dots that are only half hidden too.
        let other = |change: bool| {
            let dot = |n: u32| {
                let (x, y) = (n % 90, n / 90);
                let hidden = (20..41).contains(&x) && (15..31).contains(&y);
                match hidden && change {
                    true => [255 - (x * 97 + y * 31) as u8, 0, 255, 255],
                    false => [(x * 7) as u8, (y * 9) as u8, 99, 255],
                }
            };
            Source::new((90, 60), (0..90 * 60).flat_map(dot).collect(), false)
        };
        let (one, two) = (other(false), other(true));
        let hides = ((20.5, 15.), (40.005, 30.7));
        for (shape, below) in [
            (Shape::Cover(hides.0, hides.1), None),
            (Shape::Mosaic(hides.0, hides.1), None),
            (
                Shape::Cover(hides.0, hides.1),
                Some(Shape::Mosaic((12., 9.), (60., 50.))),
            ),
        ] {
            let solid = matches!(shape, Shape::Cover(..));
            let mut look = Look::new((90, 60));
            let marks = below.into_iter().chain([shape]);
            look.marks = marks.map(|s| Arc::new(mark(s))).collect();
            look.cut(Rect::of((3., 2.), (85., 57.)));
            for turns in 0..4 {
                look.turns = turns;
                for to in [7, 23, 41, 54, 55, 56, 81, 82, 83, 100, 163, 331, 700] {
                    look.widen(to);
                    let (wide, high) = look.size();
                    let (a, b) = (whole_picture(&one, &look), whole_picture(&two, &look));
                    let hides = look.marks.last().unwrap();
                    let at = look.drawn(hides).through(look.transform());
                    let [left, top, right, bottom] = whole(at, wide, high);
                    for (n, (a, b)) in a.as_chunks::<4>().0.iter().zip(b.as_chunks().0).enumerate()
                    {
                        let (x, y) = (n % wide as usize, n / wide as usize);
                        let on = (left..right).contains(&x) && (top..bottom).contains(&y);
                        assert!(
                            a == b || (on && !solid),
                            "{x}, {y} of {wide}, {turns} turns"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn what_hides_only_what_was_cut_off_is_not_seen() {
        let source = flat((90, 60), [200, 100, 50, 255]);
        let mut look = Look::new((90, 60));
        look.cut(Rect::of((20., 10.), (70., 50.)));
        for (a, b) in [
            ((10., 20.), (20., 30.)),
            ((70., 20.), (80., 30.)),
            ((30., 2.), (40., 9.4)),
            ((30., 50.), (40., 58.)),
        ] {
            look.marks = vec![Arc::new(mark(Shape::Cover(a, b)))];
            for turns in 0..4 {
                look.turns = turns;
                for to in [20, 40, 50, 200] {
                    look.widen(to);
                    let dots = whole_picture(&source, &look);
                    let dots = dots.as_chunks::<4>().0;
                    assert!(dots.iter().all(|d| *d == [200, 100, 50, 255]), "{a:?} {to}");
                }
            }
        }
    }

    #[test]
    fn a_mosaic_hides_what_is_below_it_marks_too() {
        let source = flat((180, 180), [255; 4]);
        let mut look = Look::new((180, 180));
        let line = Shape::Pen(vec![(0., 90.), (180., 90.)]);
        look.marks.push(Arc::new(mark(line)));
        look.marks
            .push(Arc::new(mark(Shape::Mosaic((36., 36.), (144., 144.)))));
        let dots = whole_picture(&source, &look);
        let inside = |x, y| dot(&dots, 180, x, y);
        // One square is one colour: some of the line, some of the white around it.
        assert_eq!(inside(40, 73), inside(53, 89));
        assert!(inside(40, 89)[1] > 54 && inside(40, 89)[1] < 255);
        // Beside it the line is as it was.
        assert_eq!(dot(&dots, 180, 20, 90), [232, 54, 45, 255]);
    }

    #[test]
    fn the_screen_shows_what_the_file_has() {
        let source = source(240, 160);
        let mut look = Look::new((240, 160));
        look.marks = [
            Shape::Arrow((20., 20.), (200., 120.)),
            Shape::Frame((30., 40.), (90., 100.)),
            Shape::Mosaic((100., 30.), (170., 90.)),
            Shape::Cover((10., 120.), (60., 150.)),
        ]
        .map(|s| Arc::new(mark(s)))
        .into();
        look.turn();
        let whole = whole_picture(&source, &look);
        let part = Part {
            wide: 50,
            high: 70,
            left: 40.,
            top: 30.,
            ..Part::all(look.size())
        };
        let mut some = base(&source, &look, &part);
        marks(&mut some, &look, &part, look.marks.iter().map(|m| &**m));
        let mut apart = 0;
        for y in 0..70 {
            for x in 0..50 {
                let (a, b) = (
                    dot(&some, 50, x, y),
                    dot(&whole, look.size().0, x + 40, y + 30),
                );
                // A square of a mosaic that is only half on the screen is of that half.
                apart += u32::from((0..4).any(|c| a[c].abs_diff(b[c]) > 24));
            }
        }
        assert!(apart < 20, "{apart} dots are others");
    }

    #[test]
    fn what_is_seen_through_stays_so() {
        let source = flat((20, 20), [200, 100, 50, 128]);
        let mut look = Look::new((20, 20));
        look.marks
            .push(Arc::new(mark(Shape::Pen(vec![(0., 10.), (20., 10.)]))));
        let dots = whole_picture(&source, &look);
        let edge = dot(&dots, 20, 0, 0);
        assert!(edge[3] == 128 && edge[0].abs_diff(200) < 2 && edge[2].abs_diff(50) < 2);
        assert_eq!(dot(&dots, 20, 10, 10), [232, 54, 45, 255]);
        let mut shown = base(&source, &look, &Part::all((20, 20)));
        for_screen(&mut shown, 20, true, (0, 0), false);
        // Half of it, half of the white behind it, as blue, green and red.
        let first = dot(&shown, 20, 0, 0);
        assert!(first[2].abs_diff(227) < 3 && first[0].abs_diff(152) < 3 && first[3] == 255);
        assert_ne!(first, dot(&shown, 20, 8, 0));
    }
}
