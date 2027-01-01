//! How it looks: a dark disc full of small lamps. Those of the letters, of the arrow and of how much is done are lit.

use std::collections::HashMap;
use std::f32::consts::{SQRT_2, TAU};

use tiny_skia::{
    FilterQuality, LineCap, LineJoin, Paint, PathBuilder, Pixmap, PixmapPaint, Stroke, Transform,
};

use crate::letters;
use crate::motion::Now;
use crate::shape::{BIG, HALF, ICON, SMALL, WORDS};
use crate::text::{self, Mask};
use crate::{Icon, Part, Say};

type Colour = [u8; 3];

const LIT: Colour = [255, 147, 74];
const WHITE: Colour = [255, 247, 237];
const UNLIT: Colour = [70, 70, 72];
const DONE: Colour = [87, 230, 157];
const FAILED: Colour = [255, 89, 77];
/// Lamps around what is said, and how far out.
const AROUND: usize = 84;
const TRACE: f32 = 66.0;
/// Of those, how many are lit while it is not known how much is done, and how often they go round in a second.
const TAIL: f32 = 30.0;
const ROUNDS: f32 = 0.7;

/// All that is seen of one ring.
pub struct Scene<'a> {
    pub parts: &'a [Part],
    /// How many files there are.
    pub files: usize,
    pub now: Now,
    pub say: Option<&'a Say>,
    /// Seconds since it opened, and since that was said.
    pub time: f32,
    pub said: f32,
    pub dark: bool,
    pub scale: f32,
}

/// The unlit disc at its last size.
#[derive(Default)]
pub(crate) struct Background {
    cached: Option<([u32; 4], Pixmap)>,
}

/// Keeps what takes long and is the same in the next picture.
#[derive(Default)]
pub struct Painter {
    background: Background,
    words: HashMap<(String, u32, bool), Mask>,
    /// By where the picture is in memory, which it keeps, and the size.
    icons: HashMap<(usize, u32), (Icon, Pixmap)>,
}

/// Dots of its side, always even.
pub fn side(scale: f32) -> u32 {
    2 * (HALF * scale).ceil() as u32
}

impl Painter {
    pub fn forget(&mut self) {
        *self = Painter::default();
    }

    pub fn paint(&mut self, scene: &Scene) -> Option<Pixmap> {
        self.paint_on(scene, None)
    }

    /// The two windows bring their own backgrounds. Standalone pictures use the painter's.
    pub(crate) fn paint_on(
        &mut self,
        scene: &Scene,
        background: Option<&mut Background>,
    ) -> Option<Pixmap> {
        let now = &scene.now;
        let zoom = mix(0.62, 1.0, now.show);
        // A size nobody can tell from the last one is not drawn anew.
        let far = (now.size * scene.scale * zoom * 8.0).round() / 8.0;
        let small = ((BIG - now.size) / (BIG - SMALL)).clamp(0.0, 1.0);
        let grid = 1.0 - 0.44 * (small * 16.0).round() / 16.0;
        let key = [far, grid, scene.scale, f32::from(scene.dark)].map(f32::to_bits);
        let cached = &mut background.unwrap_or(&mut self.background).cached;
        if cached.as_ref().is_none_or(|d| d.0 != key) {
            *cached = Some((key, disc(scene.scale, far, grid, scene.dark)?));
        }
        let map = cached.as_ref()?.1.clone();
        let middle = (map.width() / 2) as f32;
        let mut on = On {
            map,
            words: &mut self.words,
            icons: &mut self.icons,
            middle,
            scale: scene.scale,
            zoom,
        };
        if now.parts > 0.01 {
            on.zoom = zoom * now.size / BIG;
            on.parts(scene, far);
        }
        on.zoom = zoom;
        on.trace(scene, (2.0 * small - 1.0).clamp(0.0, 1.0));
        let seen = now.words * (1.0 - 2.0 * now.parts).clamp(0.0, 1.0);
        if let (Some(say), true) = (scene.say, seen > 0.01) {
            on.say(say, scene.said, seen)?;
        }
        let covers = (now.show * 1.6).min(1.0);
        if covers < 1.0 {
            for dot in on.map.data_mut() {
                *dot = (f32::from(*dot) * covers) as u8;
            }
        }
        Some(on.map)
    }
}

/// Nothing is transparent this far from the middle: where there is nothing at all, files are not over a window.
pub fn reaches(map: &mut Pixmap, far: f32) {
    let side = map.width() as usize;
    let middle = side as f32 / 2.0;
    for (y, row) in map.data_mut().chunks_exact_mut(side * 4).enumerate() {
        let y = y as f32 + 0.5 - middle;
        let half = (far * far - y * y).max(0.0).sqrt();
        let from = (middle - half).max(0.0) as usize;
        let to = ((middle + half) as usize).min(side);
        for dot in row[from * 4..to.max(from) * 4].as_chunks_mut::<4>().0 {
            dot[3] = dot[3].max(1);
        }
    }
}

fn mix(a: f32, b: f32, part: f32) -> f32 {
    a + (b - a) * part
}

/// `hypot` takes ten times as long, for numbers that are not here.
fn length(x: f32, y: f32) -> f32 {
    (x * x + y * y).sqrt()
}

fn between(a: Colour, b: Colour, part: f32) -> Colour {
    std::array::from_fn(|n| mix(a[n].into(), b[n].into(), part) as u8)
}

/// Puts a colour that covers so much over a dot.
fn over(dot: &mut [u8; 4], colour: Colour, covers: f32) {
    let a = (covers * 256.0) as u32;
    let mut one = |n: usize, new: u8| {
        dot[n] = ((u32::from(new) * a + u32::from(dot[n]) * (256 - a)) >> 8) as u8;
    };
    one(0, colour[0]);
    one(1, colour[1]);
    one(2, colour[2]);
    one(3, 255);
}

/// The disc with its unlit lamps and the shadow below.
fn disc(scale: f32, far: f32, grid: f32, dark: bool) -> Option<Pixmap> {
    let side = side(scale);
    let mut map = Pixmap::new(side, side)?;
    let middle = side as f32 / 2.0;
    // How much is covered of a shadow's edge there; as good as the real thing for a disc this large.
    let soft = |x: f32, y: f32, down: f32, by: f32| {
        let out = (length(x, y - down * scale) - far) / (by * scale);
        let part = (0.5 - out / 4.4).clamp(0.0, 1.0);
        part * part * (3.0 - 2.0 * part)
    };
    let top: Colour = if dark { [34, 35, 37] } else { [50, 51, 53] };
    let (low, end) = ([16, 17, 19], [25, 25, 27]);
    // One lamp and what is around it.
    let each = (4.0 * scale).round().max(3.0) as usize;
    let lamp: Vec<f32> = (0..each * each)
        .map(|n| {
            let off = |at: usize| at as f32 + 0.5 - each as f32 / 2.0;
            let out = off(n % each).hypot(off(n / each));
            (each as f32 * 0.283 - out + 0.5).clamp(0.0, 1.0) * 0.105 * grid
        })
        .collect();
    let start = each - (side as usize / 2 + each / 2) % each;
    let line = |y: usize, row: &mut [u8]| {
        let down = y as f32 + 0.5 - middle;
        let lamps = &lamp[(y + start) % each * each..][..each];
        for (x, dot) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let right = x as f32 + 0.5 - middle;
            let out = length(right, down);
            let inside = (far - out + 0.5).clamp(0.0, 1.0);
            if inside < 1.0 {
                let left = middle - right.abs().max(down.abs());
                let fades = (left / (24.0 * scale)).min(1.0);
                let shadow = if dark {
                    0.6 * soft(right, down, 16.0, 18.0)
                } else {
                    let near = 0.19 * soft(right, down, 3.0, 3.5);
                    1.0 - (1.0 - near) * (1.0 - 0.33 * soft(right, down, 16.0, 19.0))
                };
                over(dot, [10, 11, 14], shadow * fades);
                if inside == 0.0 {
                    continue;
                }
            }
            let part = (right / far * 0.17 + down / far * 0.5) / 1.1156 + 0.5;
            let part = part.clamp(0.0, 1.0);
            let colour = if part < 0.7 {
                between(top, low, part / 0.7)
            } else {
                between(low, end, (part - 0.7) / 0.3)
            };
            over(dot, colour, inside);
            let covers = lamps[(x + start) % each];
            let whole = (far - 5.0 * scale - out).clamp(0.0, 1.0);
            over(dot, [173, 172, 170], covers * whole);
            // A thin light edge.
            let edge = (scale.max(1.0) / 2.0 + 0.5 - (far - 0.5 * scale - out).abs()).max(0.0);
            over(dot, [255; 3], edge.min(1.0) * 0.21 * inside);
        }
    };
    // It is drawn for each picture while it opens and shrinks, and the drag waits as long.
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(4));
    let wide = side as usize * 4;
    let rows = (side as usize).div_ceil(threads);
    std::thread::scope(|all| {
        let bands = map.data_mut().chunks_mut(rows * wide).enumerate();
        for (n, band) in bands {
            let line = &line;
            all.spawn(move || {
                for (y, row) in band.chunks_exact_mut(wide).enumerate() {
                    line(n * rows + y, row);
                }
            });
        }
    });
    Some(map)
}

struct On<'a> {
    map: Pixmap,
    words: &'a mut HashMap<(String, u32, bool), Mask>,
    icons: &'a mut HashMap<(usize, u32), (Icon, Pixmap)>,
    middle: f32,
    scale: f32,
    zoom: f32,
}

/// The middle of a lamp so that its edges are where dots end, however few dots it has.
fn sharp(at: f32, each: f32) -> f32 {
    if (each.round() as i32) % 2 == 0 {
        at.floor() + 0.5
    } else {
        at.round()
    }
}

impl On<'_> {
    /// From units to dots.
    fn at(&self, x: f32, y: f32) -> (f32, f32) {
        let by = self.scale * self.zoom;
        (self.middle + x * by, self.middle + y * by)
    }

    fn lamp(&mut self, (x, y): (f32, f32), far: f32, colour: Colour, covers: f32) {
        let side = self.map.width() as usize;
        let from = |at: f32| (at - far - 1.0).max(0.0) as usize;
        let to = |at: f32| ((at + far + 2.0).max(0.0) as usize).min(side);
        let (left, right) = (from(x), to(x));
        if left >= right {
            return;
        }
        for row in from(y)..to(y) {
            let start = row * side;
            let dots = self.map.data_mut().as_chunks_mut::<4>().0;
            for (n, dot) in dots[start + left..start + right].iter_mut().enumerate() {
                let (dx, dy) = ((left + n) as f32 + 0.5 - x, row as f32 + 0.5 - y);
                let part = (far - length(dx, dy) + 0.5).clamp(0.0, 1.0);
                if part > 0.0 {
                    over(dot, colour, part * covers);
                }
            }
        }
    }

    /// A word around this place. `each` is from one lamp to the next, in dots.
    fn word(&mut self, word: &str, at: (f32, f32), each: f32, colour: Colour, covers: f32) {
        let Some(lamps) = letters::lamps(word) else {
            // Letters of other scripts are written.
            let size = each * 7.0 / self.scale / self.zoom;
            let size = (size * 2.0).round() / 2.0;
            self.write(word, at, size, true, colour, covers);
            return;
        };
        let at = (sharp(at.0, each), sharp(at.1, each));
        for (x, y) in lamps {
            let to = (at.0 + x as f32 * each, at.1 + y as f32 * each);
            self.lamp(to, wide(each), colour, covers);
        }
    }

    /// Words with their middle there, `size` in units.
    fn write(
        &mut self,
        words: &str,
        at: (f32, f32),
        size: f32,
        strong: bool,
        colour: Colour,
        covers: f32,
    ) {
        self.grown(words, at, (size, 1.0), strong, colour, covers);
    }

    /// As [`On::write`], so many times as large. That is for what moves: letters of each size on the way would take long.
    fn grown(
        &mut self,
        words: &str,
        at: (f32, f32),
        (size, times): (f32, f32),
        strong: bool,
        colour: Colour,
        covers: f32,
    ) {
        let size = size * self.scale;
        let key = (words.to_owned(), size.to_bits(), strong);
        let make = || text::mask(words, size, strong);
        let mask = &*self.words.entry(key).or_insert_with(make);
        put(&mut self.map, mask, at, times * self.zoom, colour, covers);
    }

    /// A picture with its middle there. As with words it is made smaller once for each of a few sizes, `size` in units, and
    /// from there on the way to another.
    fn icon(&mut self, icon: &Icon, at: (f32, f32), (size, times): (f32, f32), covers: f32) {
        let side = (size * self.scale).round().max(1.0) as u32;
        let key = (std::sync::Arc::as_ptr(&icon.0) as usize, side);
        let made = self.icons.entry(key);
        let map = &made
            .or_insert_with(|| (icon.clone(), smaller(&icon.0, side)))
            .1;
        let times = times * self.zoom;
        let left = at.0 - map.width() as f32 / 2.0 * times;
        let top = at.1 - map.height() as f32 / 2.0 * times;
        let is_whole = (times - 1.0).abs() < 0.004;
        let to = match is_whole {
            true => Transform::from_translate(left.round(), top.round()),
            false => Transform::from_scale(times, times).post_translate(left, top),
        };
        let paint = PixmapPaint {
            opacity: covers.clamp(0.0, 1.0),
            quality: match is_whole {
                true => FilterQuality::Nearest,
                false => FilterQuality::Bilinear,
            },
            ..PixmapPaint::default()
        };
        self.map.draw_pixmap(0, 0, map.as_ref(), &paint, to, None);
    }

    /// The name of what is chosen, where no arrow is and no picture.
    fn name(&mut self, name: &str, covers: f32) {
        const ROOM: f32 = 74.0;
        let capital = name.to_uppercase();
        let each = (2.0 * self.scale).round().max(2.0);
        let wide = (6 * capital.chars().count()) as f32 * each;
        if wide <= ROOM * self.scale && letters::lamps(&capital).is_some() {
            let at = self.at(0.0, 0.0);
            self.word(&capital, at, each * self.zoom, LIT, covers);
            return;
        }
        let size = 13.0;
        let lines = lines(name, ROOM / size, ROOM / size);
        let up = 8.5 * (lines.len() as f32 - 1.0);
        for (n, line) in lines.iter().enumerate() {
            let at = self.at(0.0, 17.0 * n as f32 - up);
            self.write(line, at, size, true, LIT, covers);
        }
    }

    /// Everything there is to choose, and what is chosen.
    fn parts(&mut self, scene: &Scene, edge: f32) {
        let now = &scene.now;
        let parts = &scene.parts[..scene.parts.len().min(now.each.len())];
        let is_full = parts.len() > 4;
        // On a quick turn the arrow is nearer to what is lit than it would be on its own.
        let way = |n: usize| f32::from(parts[n].way);
        let most = (0..parts.len()).max_by(|a, b| now.each[*a].total_cmp(&now.each[*b]));
        let mut angle = now.way;
        if let Some(most) = most {
            let off = (way(most) - angle + 540.0).rem_euclid(360.0) - 180.0;
            angle += off * (1.4 * (now.each[most] - 0.23)).clamp(0.0, 1.0);
        }
        let (sin, cos) = angle.to_radians().sin_cos();
        let shown = now.far * now.any * now.parts;
        if shown > 0.01 {
            let at = self.at(88.0 * sin, -88.0 * cos);
            self.glow(at, edge - 2.0 * self.scale, shown);
        }
        for (n, part) in parts.iter().enumerate() {
            let lit = now.each[n];
            let way = part.way;
            let is_aslant = way % 90 != 0;
            let comes = (3.0 * now.show - n as f32 * 0.18).clamp(0.0, 1.0);
            let covers = (1.0 - 0.39 * now.any * (1.0 - lit)) * comes * now.parts;
            let grown = match way {
                0 | 180 => 1.37,
                90 | 270 => 1.19,
                _ => 1.15,
            };
            let size = mix(1.0, grown, lit);
            let has_note = !part.note.is_empty();
            let (sin, cos) = f32::from(way).to_radians().sin_cos();
            if let Some(icon) = &part.icon {
                // There is less room between eight of them.
                const GROWN: f32 = 1.24;
                let whole = if lit < 0.5 { 1.0 } else { GROWN };
                let size = (ICON * whole, mix(1.0, GROWN, lit) / whole);
                let at = self.at(WORDS * sin, -WORDS * cos);
                self.icon(icon, at, size, covers);
                continue;
            }
            let out = if is_aslant { 90.0 } else { WORDS };
            let (x, mut y) = (out * sin, -out * cos);
            if has_note && way == 90 {
                // The pointer would be on it.
                y -= 25.0 * lit;
            }
            let colour = between(WHITE, LIT, lit);
            let first = if is_full { 2.55 } else { 2.85 };
            let whole = |each: f32| (each * self.scale).round().max(2.0);
            let each = mix(whole(first), whole(first * grown), lit) * self.zoom;
            let up = if has_note { 7.0 * size } else { 0.0 };
            let at = self.at(x, y - up);
            self.word(&part.name, at, each, colour, covers);
            if has_note {
                let at = self.at(x, y + 14.0 * size);
                let whole = if lit < 0.5 { 1.0 } else { grown };
                let size = (11.5 * whole, size / whole);
                self.grown(&part.note, at, size, false, colour, covers);
            }
        }
        let has_icons = parts.iter().any(|p| p.icon.is_some());
        if shown > 0.01 {
            let rows = if has_icons { 1 } else { 3 };
            self.arrow((sin, cos), (now.far, rows), scene.time, shown);
        }
        if let (Some(most), true) = (most, has_icons) {
            // It changes at once when another is chosen, and not halfway.
            let clear = (2.0 * now.each[most] - 1.0).clamp(0.0, 1.0);
            if clear * now.parts > 0.01 {
                self.name(&parts[most].name, clear * now.parts);
            }
        }
        let covers = (1.0 - now.far * now.any) * now.parts * now.show;
        if scene.files > 1 && covers > 0.01 {
            let each = (2.0 * self.scale).round().max(3.0) * self.zoom;
            let at = self.at(0.0, -22.0);
            self.word(&scene.files.to_string(), at, each, LIT, covers);
        }
    }

    /// So many of them, the first the brightest, that shimmer.
    fn arrow(&mut self, (sin, cos): (f32, f32), (far, rows): (f32, i32), time: f32, covers: f32) {
        let each = (3.0 * self.scale).round().max(2.0) * self.zoom;
        // A single one is nearer to what it points at, for the name is in the middle.
        let start = if rows == 1 { 45.0 } else { 40.0 };
        let start = (start + 7.0 * far) * self.scale * self.zoom;
        let off = sharp(0.0, each);
        for row in 0..rows {
            let nth = row as f32;
            let light = 0.91 + 0.09 * (time * 7.0 + nth * 1.5).sin();
            for n in -4..=4_i32 {
                let x = n as f32 * each;
                let y = (n.abs() + 4 * row) as f32 * each - start.round();
                let at = (
                    self.middle + off + x * cos - y * sin,
                    self.middle + off + x * sin + y * cos,
                );
                self.lamp(at, wide(each), LIT, covers * (1.0 - nth * 0.23) * light);
            }
        }
    }

    /// The light of the lamps on what is around them, as far as the disc goes.
    fn glow(&mut self, (x, y): (f32, f32), edge: f32, covers: f32) {
        let by = self.scale * self.zoom;
        let (wide, high) = (58.0 * by, 43.0 * by);
        let side = self.map.width() as usize;
        let middle = self.middle;
        let span = |at: f32, half: f32| {
            let from = (at - half).max(0.0) as usize;
            from..((at + half + 1.0) as usize).min(side)
        };
        for row in span(y, high) {
            let dots = &mut self.map.data_mut().as_chunks_mut::<4>().0[row * side..][..side];
            let dy = row as f32 + 0.5;
            for column in span(x, wide) {
                let dx = column as f32 + 0.5;
                let out = length((dx - x) / wide, (dy - y) / high);
                let inside = edge - length(dx - middle, dy - middle) + 0.5;
                let part = 0.34 * (1.0 - out).max(0.0) * inside.clamp(0.0, 1.0);
                if part > 0.0 {
                    over(&mut dots[column], [255, 78, 0], part * covers);
                }
            }
        }
    }

    /// The lamps around what is said: as many are lit as there is done.
    fn trace(&mut self, scene: &Scene, covers: f32) {
        if covers < 0.01 {
            return;
        }
        let colour = match scene.say {
            Some(Say::Done { .. }) => DONE,
            Some(Say::Failed { .. }) => FAILED,
            _ => LIT,
        };
        let runs = match scene.say {
            None => true,
            Some(Say::Going { count, part, .. }) => count.is_none() && *part == 0.0,
            Some(Say::Opens { .. }) => true,
            Some(_) => false,
        };
        let head = (scene.time * ROUNDS).fract() * AROUND as f32;
        let done = (scene.now.done * AROUND as f32).round() as usize;
        let by = self.scale * self.zoom;
        for n in 0..AROUND {
            let (sin, cos) = (TAU * n as f32 / AROUND as f32).sin_cos();
            let at = self.at(TRACE * sin, -TRACE * cos);
            let lit = if n < done {
                1.0
            } else if runs {
                let behind = (head - n as f32).rem_euclid(AROUND as f32);
                (1.0 - behind / TAIL).max(0.0)
            } else {
                0.0
            };
            let far = mix(1.6, 1.9, lit) * by;
            self.lamp(at, far, between(UNLIT, colour, lit), covers);
        }
    }

    fn say(&mut self, say: &Say, since: f32, covers: f32) -> Option<()> {
        match say {
            Say::Going {
                count: None,
                part,
                what,
            } if *part == 0.0 => {
                let size = 15.0_f32.min(110.0 / ems(what).max(1.0));
                let at = self.at(0.0, 0.0);
                self.write(what, at, size, true, WHITE, covers);
            }
            Say::Going { count, part, what } => {
                let (done, all) = match count {
                    Some((done, all)) => (done.to_string(), format!(" / {all}")),
                    None => (((part * 100.0) as u32).to_string(), " %".into()),
                };
                // Two sizes on one line, together in the middle.
                let scale = self.scale;
                let mut units = |words: &str, size: f32| {
                    let size = size * scale;
                    let key = (words.to_owned(), size.to_bits(), true);
                    let make = || text::mask(words, size, true);
                    self.words.entry(key).or_insert_with(make).width as f32 / scale
                };
                let (left, right) = (units(&done, 27.0), units(&all, 16.0));
                let start = -(left + right) / 2.0;
                let at = self.at(start + left / 2.0, -9.0);
                self.write(&done, at, 27.0, true, WHITE, covers);
                let at = self.at(start + left + right / 2.0, -4.8);
                self.write(&all, at, 16.0, true, WHITE, covers * 0.75);
                let at = self.at(0.0, 17.0);
                self.write(what, at, 11.5, false, WHITE, covers * 0.85);
            }
            Say::Opens { what, icon } => {
                let has_icon = icon.is_some();
                if let Some(icon) = icon {
                    let at = self.at(0.0, -13.0);
                    self.icon(icon, at, (46.0, 1.0), covers);
                }
                let lines = lines(what, 8.4, 6.6);
                let start = if has_icon { 25.0 } else { 0.0 };
                for (n, line) in lines.iter().enumerate() {
                    let at = self.at(0.0, start + 15.0 * n as f32);
                    self.write(line, at, 12.0, true, WHITE, covers);
                }
            }
            Say::Done { what, then } | Say::Failed { what, then } | Say::Ask { what, then } => {
                let lines = lines(then, 8.6, 7.0);
                // One line more, and all of it is higher.
                let up = if lines.len() > 1 { 7.0 } else { 0.0 };
                self.sign(say, since, up, covers)?;
                let size = 14.5_f32.min(108.0 / ems(what).max(1.0));
                let at = self.at(0.0, 10.5 - up);
                self.write(what, at, size, true, WHITE, covers);
                for (n, line) in lines.iter().enumerate() {
                    let at = self.at(0.0, 28.5 - up + 15.0 * n as f32);
                    self.write(line, at, 11.5, false, WHITE, covers * 0.85);
                }
            }
        }
        Some(())
    }

    /// A tick that is drawn as one would, an arrow for what is to come, or that something is wrong.
    fn sign(&mut self, say: &Say, since: f32, up: f32, covers: f32) -> Option<()> {
        let mut line = PathBuilder::new();
        let is_failed = matches!(say, Say::Failed { .. });
        if matches!(say, Say::Done { .. }) {
            let (short, long) = (8.0 * SQRT_2, 16.5 * SQRT_2);
            let left = 1.0 - (since / 0.32).min(1.0);
            let drawn = (short + long) * (1.0 - left * left * left).max(0.02);
            line.move_to(-12.0, -20.5);
            let first = drawn.min(short) / SQRT_2;
            line.line_to(-12.0 + first, -20.5 + first);
            let second = (drawn - short).max(0.0) / SQRT_2;
            if second > 0.0 {
                line.line_to(-4.0 + second, -12.5 - second);
            }
        } else if !is_failed {
            line.move_to(0.0, -35.0);
            line.line_to(0.0, -14.5);
            line.move_to(-8.5, -23.0);
            line.line_to(0.0, -14.5);
            line.line_to(8.5, -23.0);
        } else {
            line.move_to(0.0, -34.0);
            line.line_to(0.0, -22.0);
            line.move_to(0.0, -13.6);
            line.line_to(0.0, -13.5);
        }
        let mut paint = Paint::default();
        let [r, g, b] = WHITE;
        paint.set_color_rgba8(r, g, b, (covers * 255.0) as u8);
        let stroke = Stroke {
            width: if is_failed { 4.6 } else { 4.2 },
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        let by = self.scale * self.zoom;
        let to = Transform::from_scale(by, by).post_translate(self.middle, self.middle);
        let to = to.pre_translate(0.0, -up);
        self.map
            .stroke_path(&line.finish()?, &paint, &stroke, to, None);
        Some(())
    }
}

/// Half of a lamp, in dots: there is always something between two.
fn wide(each: f32) -> f32 {
    (each * 0.46).min(each / 2.0 - 0.2)
}

/// About how wide words are, in sizes of their letters.
fn ems(words: &str) -> f32 {
    words.chars().map(em).sum()
}

fn em(c: char) -> f32 {
    if c.is_ascii() {
        0.58
    } else {
        1.0
    }
}

/// The same picture, no wider and no higher than this.
fn smaller(map: &Pixmap, side: u32) -> Pixmap {
    let most = map.width().max(map.height()).max(1) as f32;
    let by = side as f32 / most;
    let to = |n: u32| ((n as f32 * by).round() as u32).max(1);
    let (width, height) = (to(map.width()), to(map.height()));
    let mut made = Pixmap::new(width, height).expect("neither is nothing");
    let dots = map.data().as_chunks::<4>().0;
    // Of each line of dots, those from one place to another, and how much of each.
    let span = |n: u32, many: u32, of: u32| {
        let each = of as f32 / many as f32;
        let (from, to) = (n as f32 * each, (n + 1) as f32 * each);
        let last = (to.ceil() as u32).min(of);
        (from as u32..last).map(move |at| {
            let part = (to.min(at as f32 + 1.0) - from.max(at as f32)).max(0.0);
            (at as usize, part / each)
        })
    };
    for (n, dot) in made
        .data_mut()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .enumerate()
    {
        let (x, y) = (n as u32 % width, n as u32 / width);
        let mut all = [0.0_f32; 4];
        for (row, high) in span(y, height, map.height()) {
            for (column, wide) in span(x, width, map.width()) {
                let from = dots[row * map.width() as usize + column];
                for (sum, one) in all.iter_mut().zip(from) {
                    *sum += f32::from(one) * high * wide;
                }
            }
        }
        *dot = all.map(|sum| (sum + 0.5) as u8);
    }
    made
}

/// What fits into the disc on two lines at most, so many sizes of its letters wide.
fn lines(words: &str, first: f32, second: f32) -> Vec<String> {
    if words.is_empty() {
        return Vec::new();
    }
    if ems(words) <= first {
        return vec![words.into()];
    }
    let all: Vec<char> = words.chars().collect();
    let fits = |from: usize, room: f32| {
        let mut used = 0.0;
        let mut to = from;
        while to < all.len() && used + em(all[to]) <= room {
            used += em(all[to]);
            to += 1;
        }
        to
    };
    // About the same on both, and no more than there is room for.
    let half = ems(words) * 0.55;
    let mut cut = fits(0, half.max(ems(words) - second).min(first));
    // Not within a word or a number.
    let is_within =
        |at: usize| all[at - 1].is_ascii_alphanumeric() && all[at].is_ascii_alphanumeric();
    let whole = (1..=cut).rev().find(|at| !is_within(*at));
    cut = whole.unwrap_or(cut);
    let text = |part: &[char]| part.iter().collect::<String>().trim().to_owned();
    let end = fits(cut, second);
    let mut rest = text(&all[cut..end]);
    if end < all.len() {
        rest = text(&all[cut..fits(cut, second - 1.0)]) + "…";
    }
    vec![text(&all[..cut]), rest]
}

/// A mask with its middle there, so many times as large.
fn put(to: &mut Pixmap, mask: &Mask, at: (f32, f32), times: f32, colour: Colour, covers: f32) {
    let side = to.width() as i32;
    let dots = to.data_mut().as_chunks_mut::<4>().0;
    let (wide, high) = (mask.width as i32, mask.height as i32);
    let of = |x: i32, y: i32| {
        if (0..wide).contains(&x) && (0..high).contains(&y) {
            f32::from(mask.dots[(y * wide + x) as usize]) / 255.0
        } else {
            0.0
        }
    };
    let is_whole = (times - 1.0).abs() < 0.004;
    let times = if is_whole { 1.0 } else { times.max(0.05) };
    let left = at.0 - wide as f32 / 2.0 * times;
    let top = at.1 - high as f32 / 2.0 * times;
    let (left, top) = if is_whole {
        (left.round(), top.round())
    } else {
        (left, top)
    };
    let span = |from: f32, many: i32| {
        let to = (from + many as f32 * times).ceil() as i32 + 1;
        (from.floor() as i32).max(0)..to.min(side)
    };
    for y in span(top, high) {
        let v = (y as f32 + 0.5 - top) / times - 0.5;
        for x in span(left, wide) {
            let u = (x as f32 + 0.5 - left) / times - 0.5;
            let (column, row) = (u.floor(), v.floor());
            let (right, down) = (u - column, v - row);
            let (column, row) = (column as i32, row as i32);
            let part = if is_whole {
                of(column, row)
            } else {
                mix(
                    mix(of(column, row), of(column + 1, row), right),
                    mix(of(column, row + 1), of(column + 1, row + 1), right),
                    down,
                )
            };
            if part > 0.0 {
                over(&mut dots[(y * side + x) as usize], colour, part * covers);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty_ring() -> Scene<'static> {
        Scene {
            parts: &[],
            files: 0,
            now: crate::motion::Motion::opened(None).now(),
            say: None,
            time: 0.0,
            said: 0.0,
            dark: false,
            scale: 1.0,
        }
    }

    #[test]
    fn alternating_rings_keep_their_own_backgrounds() {
        let mut painter = Painter::default();
        let mut ring = Background::default();
        let mut after = Background::default();
        let big = empty_ring();
        let mut small = empty_ring();
        small.now.size = SMALL;
        small.scale = 1.5;
        let paint = |p: &mut Painter, scene: &Scene, background: &mut Background| {
            let map = p.paint_on(scene, Some(background)).unwrap();
            (map, background.cached.as_ref().unwrap().1.data().as_ptr())
        };
        let first = paint(&mut painter, &big, &mut ring);
        let second = paint(&mut painter, &small, &mut after);
        assert!(painter.background.cached.is_none());
        assert_eq!(paint(&mut painter, &big, &mut ring), first);
        assert_eq!(paint(&mut painter, &small, &mut after), second);

        small.scale = 0.0;
        assert!(painter.paint_on(&small, Some(&mut after)).is_none());
        small.scale = 1.5;
        assert_eq!(paint(&mut painter, &small, &mut after), second);
    }

    #[test]
    fn equal_radii_at_different_scales_need_different_backgrounds() {
        let mut painter = Painter::default();
        let mut scene = empty_ring();
        assert_eq!(painter.paint(&scene).unwrap().width(), side(1.0));
        // Partway through opening on another monitor, the radius in pixels can be the same.
        scene.scale = 1.25;
        scene.now.show = (1.0 / scene.scale - 0.62) / 0.38;
        assert_eq!(painter.paint(&scene), Painter::default().paint(&scene));
        painter.forget();
        assert!(painter.background.cached.is_none());
    }

    #[test]
    fn a_picture_is_as_light_when_it_is_smaller() {
        let map = |side: u32, dot: &dyn Fn(u32) -> [u8; 4]| {
            let dots = (0..side * side).flat_map(dot).collect();
            Icon::new(side, side, dots).unwrap()
        };
        let plain = map(100, &|_| [90, 60, 30, 120]);
        let small = smaller(&plain.0, 42);
        assert_eq!((small.width(), small.height()), (42, 42));
        assert!(small
            .data()
            .as_chunks::<4>()
            .0
            .iter()
            .all(|d| *d == [90, 60, 30, 120]));
        // Every other dot, and larger than it was.
        let every = map(64, &|n| if n % 2 == 0 { [200; 4] } else { [0; 4] });
        let half = smaller(&every.0, 32);
        assert!(half.data().iter().all(|d| *d == 100));
        assert_eq!(smaller(&every.0, 96).width(), 96);
        // More colour than what covers would not be a picture.
        assert_eq!(map(1, &|_| [255, 9, 255, 10]).0.data(), [10, 9, 10, 10]);
        assert!(Icon::new(0, 4, Vec::new()).is_none() && Icon::new(2, 2, vec![0; 3]).is_none());
    }

    #[test]
    fn long_words_are_on_two_lines() {
        let lines = |words: &str| lines(words, 8.6, 7.0);
        assert_eq!(lines(""), Vec::<String>::new());
        assert_eq!(lines("先去掉密码再转"), ["先去掉密码再转"]);
        let two = lines("这台电脑还不能解码 HEIC");
        assert_eq!(two, ["这台电脑还不", "能解码 HEIC"]);
        let long = lines("这台电脑还不能解码这种格式，要先安装别的东西");
        assert_eq!(long.len(), 2);
        assert!(long[1].ends_with('…'));
        for words in ["ABCDEFGHIJKLMNOPQRSTUVWXYZ", "图 ABCDEFGHIJKLMNOPQRSTU"] {
            assert_eq!(lines(words).len(), 2);
        }
    }

    #[test]
    fn a_long_name_ends_where_the_window_does() {
        for (way, name) in [
            (90, "HHHHHHHHHHHHHHHH"),
            (270, "很长很长很长很长很长的名字"),
        ] {
            let parts = [Part {
                id: 0,
                name: name.into(),
                note: name.into(),
                way,
                icon: None,
            }];
            let mut motion = crate::motion::Motion::opens();
            motion.chooses(Some((0, way)));
            for _ in 0..60 {
                motion.step(1.0 / 60.0);
            }
            let map = Painter::default().paint(&Scene {
                parts: &parts,
                files: 1_000_000_000,
                now: motion.now(),
                say: None,
                time: 0.0,
                said: 0.0,
                dark: false,
                scale: 1.0,
            });
            assert!(map.is_some());
        }
    }

    #[test]
    fn a_picture_is_what_its_colours_say() {
        // Colours are never more than what covers.
        let parts = ["JPG", "PNG", "PDF"].iter().zip([0, 90, 270]);
        let parts: Vec<Part> = parts
            .map(|(name, way)| Part {
                id: 0,
                name: (*name).into(),
                note: "各 1 份".into(),
                way,
                icon: (way == 90).then(|| Icon::new(64, 64, vec![200; 64 * 64 * 4]).unwrap()),
            })
            .collect();
        let mut painter = Painter::default();
        let mut motion = crate::motion::Motion::opens();
        motion.chooses(Some((1, 90)));
        for frame in 0..80 {
            if frame == 40 {
                motion.drops();
            }
            motion.step(1.0 / 60.0);
            let say = Say::Failed {
                what: "没有转成".into(),
                then: "文件不完整或已损坏".into(),
            };
            let mut map = painter
                .paint(&Scene {
                    parts: &parts,
                    files: 12,
                    now: motion.now(),
                    say: (frame >= 40).then_some(&say),
                    time: frame as f32 / 60.0,
                    said: 0.1,
                    dark: frame % 2 == 0,
                    scale: 1.25,
                })
                .unwrap();
            let is_right = |d: &[u8; 4]| d[..3].iter().all(|c| *c <= d[3]);
            assert!(map.data().as_chunks::<4>().0.iter().all(is_right));
            reaches(&mut map, 150.0);
            assert!(map.pixel(224, 80).unwrap().alpha() > 0);
        }
    }
}
