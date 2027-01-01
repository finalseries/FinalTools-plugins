//! The pictures on the screen. Strokes are pixels that are made aside and go to the screen in pieces; all else is drawn anew
//! each time. While a stroke grows, only the pieces it touches are made again.

use gpui::{
    canvas, fill, font, linear_color_stop, linear_gradient, outline, size, BorderStyle, BoxShadow,
    ContentMask, CursorStyle, DispatchPhase, FontWeight, Hsla, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, PathBuilder, RenderImage, ScrollEvent, TextAlign, TextRun,
};
use image::imageops;

use super::*;
use crate::board::{named, seconds};
use crate::film;
use crate::ink::{self, Growing, Layers, Pixels as Part};
use crate::marks::Piece;
use crate::sheet::Words;
use crate::theme;

/// No picture has more pixels from left to right: nearer than that its pixels become larger.
const WIDEST: u32 = 2400;
/// How long the size has to stay before strokes are made in it.
const REST: Duration = Duration::from_millis(80);
/// No more pictures than this are kept that nobody sees.
const KEPT: usize = 60;
/// How round the corners of a picture are.
const ROUND: f32 = 6.;
const FACE: &str = "Microsoft YaHei UI";

/// What a picture looks like now.
#[derive(Default)]
pub(super) struct Cell {
    made: Option<Baked>,
    /// It is being made.
    job: Option<Task<()>>,
}

impl Cell {
    /// How many pixels it has.
    pub fn size(&self) -> Option<(u32, u32)> {
        self.made.as_ref().map(|b| b.layers.size())
    }
}

#[cfg(test)]
impl Cell {
    pub fn shown(&self) -> Option<(&Layers, &[Shown])> {
        self.made.as_ref().map(|b| (&b.layers, &b.tiles[..]))
    }
}

/// A part of a picture, and what is seen there unless that is nothing.
pub(super) type Shown = (Part, Option<Arc<RenderImage>>);

/// A picture as pixels.
struct Baked {
    picture: Arc<Picture>,
    show: Show,
    layers: Layers,
    tiles: Vec<Shown>,
    /// The reference, and where in the picture it lies, in pixels.
    under: Option<(Area, Arc<RenderImage>)>,
    /// It was moved as pixels, and does only until the strokes are made anew.
    rough: bool,
}

impl Baked {
    fn new(picture: Arc<Picture>, size: (u32, u32), show: Show) -> Baked {
        let layers = Layers::of(&picture, size);
        let tiles = ink::tiles(size);
        let tiles = tiles.map(|at| (at, layers.tile(at, show.draft, show.ink)));
        let under = picture.reference.as_ref().filter(|_| show.reference);
        Baked {
            tiles: tiles.collect(),
            under: under.and_then(|r| under_it(r, picture.opacity, size)),
            layers,
            picture,
            show,
            rough: false,
        }
    }

    fn images(self) -> impl Iterator<Item = Arc<RenderImage>> {
        let tiles = self.tiles.into_iter().filter_map(|t| t.1);
        tiles.chain(self.under.map(|u| u.1))
    }

    /// The layers have changed in a part. Gives the images that nobody needs any more.
    fn redo(&mut self, part: Part, old: &mut Vec<Arc<RenderImage>>) {
        retile(&mut self.tiles, &self.layers, self.show, part, old);
    }
}

/// Makes the pieces anew that something has changed in. Gives those that nobody needs any more to `old`.
pub(super) fn retile(
    tiles: &mut [Shown],
    layers: &Layers,
    show: Show,
    part: Part,
    old: &mut Vec<Arc<RenderImage>>,
) {
    for (at, image) in tiles.iter_mut().filter(|t| t.0.meets(&part)) {
        old.extend(image.take());
        *image = layers.tile(*at, show.draft, show.ink);
    }
}

fn under_it(
    reference: &Reference,
    opacity: u8,
    size: (u32, u32),
) -> Option<(Area, Arc<RenderImage>)> {
    let image = file::decode(&reference.bytes).ok()?;
    let at = export::placed(size, image.dimensions());
    // Not larger than it is: the screen does that.
    let (w, h) = (at.w.round() as u32, at.h.round() as u32);
    let mut image = if w < image.width() {
        imageops::thumbnail(&image, w.max(1), h.max(1))
    } else {
        image
    };
    for pixel in image.pixels_mut() {
        let [r, g, b, a] = pixel.0;
        pixel.0 = [b, g, r, (u32::from(a) * u32::from(opacity) / 100) as u8];
    }
    let (w, h) = image.dimensions();
    Some((at, ink::picture(w, h, image.into_raw())))
}

/// How far a stroke is on its layer.
pub(super) struct Growth {
    growing: Growing,
    /// It is another line than before, not a longer one.
    pub anew: bool,
    /// How many dots are drawn.
    drawn: usize,
}

impl Desk {
    /// Forgets what the pictures look like.
    pub(super) fn forget(&mut self) {
        let cells = self.cells.drain().filter_map(|c| c.1.made);
        self.old.extend(cells.flat_map(Baked::images));
    }

    /// The shots have other numbers: what the pictures look like goes with them.
    pub(super) fn rematch(&mut self) {
        let mut made: Vec<Baked> = self.cells.drain().filter_map(|c| c.1.made).collect();
        let mut prints: Vec<_> = self.prints.drain().collect();
        for shot in 0..self.board.shots.len() {
            for last in [false, true] {
                let slot = Slot { shot, last };
                let picture = self.board.picture(slot);
                if let Some(at) = made.iter().position(|b| Arc::ptr_eq(&b.picture, picture)) {
                    let made = Some(made.swap_remove(at));
                    self.cells.insert(slot, Cell { made, job: None });
                }
                while let Some(at) = prints.iter().position(|p| p.1.is(picture)) {
                    let ((_, kind), print) = prints.swap_remove(at);
                    // Pictures with nothing in them are all the same one.
                    let old = self.prints.insert((slot, kind), print);
                    self.old.extend(old.and_then(|p| p.image));
                }
            }
        }
        self.old.extend(made.into_iter().flat_map(Baked::images));
        let prints = prints.into_iter().filter_map(|p| p.1.image);
        self.old.extend(prints);
    }

    /// How many pixels a picture has on the screen, or will have when it has flown there.
    fn pixels(&self, scale: f32) -> (u32, u32) {
        let k = if self.fits {
            self.home().k
        } else {
            self.view.k
        };
        let w = (WIDE * k * scale).round();
        ink::size((w as u32).clamp(1, WIDEST), self.board.ratio())
    }

    /// Before a stroke. The picture has to be there as it is now, for the stroke is drawn on it.
    pub(super) fn growth(&mut self, slot: Slot, layer: Layer) -> Growth {
        let picture = self.board.picture(slot).clone();
        let show = self.show;
        let cell = self.cells.entry(slot).or_default();
        // What is being made would be without the stroke.
        cell.job = None;
        let old = cell.made.take();
        let now = |b: &Baked| Arc::ptr_eq(&b.picture, &picture) && b.show == show && !b.rough;
        let baked = match old {
            Some(baked) if now(&baked) => baked,
            old => {
                let size = old.as_ref().map_or((1000, 562), |o| o.layers.size());
                let size = ink::size(size.0, self.board.ratio());
                self.old.extend(old.into_iter().flat_map(Baked::images));
                Baked::new(picture, size, show)
            }
        };
        let growing = Growing::new(&baked.layers, layer);
        cell.made = Some(baked);
        Growth {
            growing,
            anew: false,
            drawn: 0,
        }
    }

    /// The strokes of a picture were moved as pixels. That is seen until they are made anew.
    pub(super) fn nearly(
        &mut self,
        slot: Slot,
        picture: Arc<Picture>,
        layers: Layers,
        tiles: Vec<Shown>,
    ) {
        let show = self.show;
        let cell = self.cells.entry(slot).or_default();
        // What is being made is without the move.
        cell.job = None;
        let mut old = cell.made.take();
        let size = layers.size();
        // The reference is where it was.
        let under = old.as_mut().filter(|o| o.layers.size() == size);
        let under = under.and_then(|o| o.under.take());
        self.old.extend(old.into_iter().flat_map(Baked::images));
        cell.made = Some(Baked {
            picture,
            show,
            layers,
            tiles,
            under,
            rough: true,
        });
    }

    /// Shows what the hand has done since the last time.
    pub(super) fn grow(&mut self, cx: &mut Context<Self>) {
        let holds = self.held.is_some() || self.carried.is_some() || self.pull.is_some();
        let holds = holds || self.holds_caught();
        if self.pan.is_some() || holds || self.player.holds() {
            cx.notify();
        }
        let Some(live) = &mut self.live else {
            return;
        };
        cx.notify();
        let (Mark::Stroke(stroke), Some(growth)) = (&live.mark, &mut live.growth) else {
            return;
        };
        if growth.drawn == stroke.dots.len() && !growth.anew {
            return;
        }
        let made = self.cells.get_mut(&live.slot).and_then(|c| c.made.as_mut());
        if let Some(baked) = made {
            let anew = std::mem::take(&mut growth.anew);
            growth.drawn = stroke.dots.len();
            if let Some(part) = growth.growing.grow(&mut baked.layers, stroke, anew) {
                baked.redo(part, &mut self.old);
            }
        }
    }

    /// The stroke is the last mark of its picture now.
    pub(super) fn grown(&mut self, slot: Slot, mut growth: Growth) {
        let picture = self.board.picture(slot).clone();
        let made = self.cells.get_mut(&slot).and_then(|c| c.made.as_mut());
        let (Some(baked), Some(mark)) = (made, picture.marks.last()) else {
            return;
        };
        if let Mark::Stroke(stroke) = &**mark {
            if let Some(part) = growth.growing.end(&mut baked.layers, stroke) {
                baked.redo(part, &mut self.old);
            }
        }
        baked.picture = picture;
    }

    /// Whether nothing is seen of a layer of a picture as it is on the screen.
    pub(super) fn cleared(&self, slot: Slot, layer: Layer) -> bool {
        let made = self.cells.get(&slot).and_then(|c| c.made.as_ref());
        made.is_some_and(|b| b.layers.empty(layer))
    }

    pub(super) fn ungrown(&mut self, slot: Slot, layer: Layer, mut growth: Growth) {
        if let Some(baked) = self.cells.get_mut(&slot).and_then(|c| c.made.as_mut()) {
            if let Some(part) = growth.growing.back(&mut baked.layers, layer) {
                baked.redo(part, &mut self.old);
            }
        }
    }

    /// Where something in the units of the picture is in the window.
    pub(super) fn place(&self, a: Area) -> Bounds<Pixels> {
        let v = self.view;
        Bounds {
            origin: point(px(v.x + a.x * v.k), px(v.y + a.y * v.k)),
            size: size(px(a.w * v.k), px(a.h * v.k)),
        }
    }

    /// Where another shot is, in the units of this one.
    fn beside(&self, shot: usize, frame: &Frame, shots: usize) -> Area {
        let (x, y) = frame.apart(self.on_wall(), self.slot.shot, shot, shots);
        Area {
            x,
            y,
            ..self.sheet()
        }
    }

    /// The other shots that are seen, and where. The one after the last is the place for a new one.
    pub(super) fn others(&self) -> Vec<(usize, Bounds<Pixels>)> {
        let some = self.skin() == Skin::Near || self.on_wall();
        if !some || self.film_seen().is_some() {
            return Vec::new();
        }
        // Finding the height of the sound lanes can visit every shot.
        let shots = self.count();
        let frame = self.frame();
        let all = (0..=shots).filter(|n| *n != self.slot.shot);
        let all = all.map(|n| (n, self.place(self.beside(n, &frame, shots))));
        all.filter(|a| a.1.intersects(&self.bounds)).collect()
    }

    /// The shot at a place in the window, where more than one is seen. The one after the last is a new one.
    pub(super) fn shot_at(&self, at: Point<Pixels>) -> Option<usize> {
        let other = self.others().into_iter().find(|a| a.1.contains(&at));
        let mine = self.on_wall() && self.place(self.sheet()).contains(&at);
        other.map(|a| a.0).or(mine.then_some(self.slot.shot))
    }

    /// The shot on the wall that is nearest to a place.
    pub(super) fn nearest_on_wall(&self, at: Point<Pixels>) -> Option<usize> {
        let shots = self.count();
        if shots == 1 {
            return Some(0);
        }
        let frame = self.frame();
        let far = |n: &usize| {
            let off = at - self.place(self.beside(*n, &frame, shots)).center();
            f32::from(off.x).hypot(f32::from(off.y) * 1.5)
        };
        (0..shots).min_by(|a, b| far(a).total_cmp(&far(b)))
    }

    /// The shot whose name is there, below it on the wall.
    pub(super) fn name_at(&self, at: Point<Pixels>) -> Option<usize> {
        if !self.wall {
            return None;
        }
        let shots = self.count();
        let frame = self.frame();
        (0..shots).find(|n| {
            let mut place = self.place(self.beside(*n, &frame, shots));
            place.origin.y += place.size.height + px(3.);
            place.size.height = px(31.);
            place.contains(&at)
        })
    }

    /// Before anything is drawn: pictures that are not there in this size are begun.
    pub(super) fn lay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let scale = window.scale_factor();
        let size = self.pixels(scale);
        let (show, flies, shots) = (self.show, self.fly.is_some(), self.count());
        let others = self.others().into_iter().filter(|a| a.0 < shots);
        let mut slots = vec![self.slot];
        slots.extend(others.map(|(shot, _)| Slot { shot, last: false }));
        if self.cells.len() > slots.len() + KEPT {
            let gone = self.cells.extract_if(|slot, _| !slots.contains(slot));
            let gone = gone.filter_map(|c| c.1.made).flat_map(Baked::images);
            self.old.extend(gone);
        }
        for slot in slots {
            if self.live.as_ref().is_some_and(|l| l.slot == slot) {
                continue;
            }
            let picture = self.board.picture(slot);
            let cell = self.cells.entry(slot).or_default();
            if cell.job.is_some() {
                continue;
            }
            let made = cell.made.as_ref();
            let same = |b: &Baked| Arc::ptr_eq(&b.picture, picture) && b.show == show && !b.rough;
            let same = made.is_some_and(same);
            if same && made.is_some_and(|b| b.layers.size() == size) {
                continue;
            }
            // Another size comes with each turn of the wheel. What is there is drawn larger until it stays.
            let wait = if same && !flies { REST } else { Duration::ZERO };
            cell.job = Some(cx.spawn(async move |this, cx| {
                if wait > Duration::ZERO {
                    cx.background_executor().timer(wait).await;
                }
                let what = this.update(cx, |desk, _| {
                    let size = desk.pixels(scale);
                    (desk.board.picture(slot).clone(), size, desk.show)
                });
                let Ok((picture, size, show)) = what else {
                    return;
                };
                let made = cx.background_spawn(async move { Baked::new(picture, size, show) });
                let made = made.await;
                let _ = this.update(cx, |desk, cx| desk.baked(slot, made, cx));
            }));
        }
        if self.slot.last && self.film_seen().is_none() {
            let first = Slot {
                last: false,
                ..self.slot
            };
            self.print(first, Print::Ghost, size.0.min(1600), cx);
        }
    }

    pub(super) fn drop_old(&mut self, window: &mut Window) {
        for image in self.old.drain(..) {
            let _ = window.drop_image(image);
        }
    }

    fn baked(&mut self, slot: Slot, made: Baked, cx: &mut Context<Self>) {
        let Some(cell) = self.cells.get_mut(&slot) else {
            return;
        };
        cell.job = None;
        // If it is another picture by now, that one is made next.
        if Arc::ptr_eq(&made.picture, self.board.picture(slot)) {
            let old = cell.made.replace(made);
            self.old.extend(old.into_iter().flat_map(Baked::images));
        }
        cx.notify();
    }

    fn paint(&self, window: &mut Window, cx: &mut App) {
        let shots = self.count();
        for (shot, at) in self.others() {
            if shot == shots {
                paint_new(at, window, cx);
                continue;
            }
            paper(at, window);
            self.paint_picture(Slot { shot, last: false }, at, window, cx);
            if self.on_wall() {
                self.paint_name(shot, at, window, cx);
            } else {
                window.paint_quad(fill(at, theme::desk().opacity(0.5)));
            }
        }
        if self.skin() == Skin::Near && !self.gone && self.film_seen().is_none() {
            self.paint_edges(window);
        }
        let mut at = self.place(self.sheet());
        if let Some((side, since)) = self.slide {
            let left = 1. - (since.elapsed().as_secs_f32() / 0.25).min(1.);
            at.origin.x += px(side * 70. * left.powi(3));
        }
        paper(at, window);
        if self.film_seen().is_some() {
            let mask = ContentMask { bounds: at };
            return window.with_content_mask(Some(mask), |window| self.paint_film(at, window));
        }
        self.paint_picture(self.slot, at, window, cx);
        self.paint_guides(at, window);
        self.paint_caught(window);
        let empty = self.board.shot(self.slot.shot).blank() && !self.slot.last;
        if empty && self.live.is_none() && self.note.is_none() && !self.on_wall() {
            let says = tr!(
                "从这里画起，也可以拖一张参考图进来",
                "Start drawing here, or drag in a reference image"
            );
            let words = plain_words(says, 15., 0xa9a9b0);
            let wide = says.chars().map(|c| letter(c, cx)).sum::<f32>() * 15.;
            let from = at.center() - point(px(wide / 2.), px(-5.));
            write(&words, from, 1., window, cx);
        }
        if self.on_wall() {
            self.paint_name(self.slot.shot, at, window, cx);
            let mut line = outline(at.dilate(px(3.)), theme::accent(), BorderStyle::Solid);
            line.border_widths = px(3.).into();
            window.paint_quad(line.corner_radii(px(8.)));
        }
        self.paint_tip(window);
    }

    /// What is beside the picture fades to the sides.
    fn paint_edges(&self, window: &mut Window) {
        let (wide, desk) = (px(130.), theme::desk());
        for (x, from, to) in [(px(0.), 1., 0.), (self.bounds.right() - wide, 0., 1.)] {
            let at = Bounds {
                origin: point(x, px(0.)),
                size: size(wide, self.bounds.size.height),
            };
            let stop = |part: f32, at| linear_color_stop(desk.opacity(part), at);
            window.paint_quad(fill(at, linear_gradient(90., stop(from, 0.), stop(to, 1.))));
        }
    }

    /// What a shot on the wall is, below it.
    fn paint_name(&self, shot: usize, at: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let is = self.board.shot(shot);
        let base = at.bottom_left() + point(px(2.), px(22.));
        let number = self.board.number(shot).to_string();
        let after = write_in(&number, 14., true, theme::text(), base, window, cx) + 10.;
        let time = match is.blank() {
            true => String::new(),
            false => trf!("{} 秒", "{} sec", seconds(film::long(is))),
        };
        let last = if is.last.blank() {
            ""
        } else {
            tr!("有尾帧", "+ Last Frame")
        };
        let all = [named(is.size), named(is.way), &time, last];
        let all: Vec<_> = all.into_iter().filter(|t| !t.is_empty()).collect();
        let room = f32::from(at.size.width) - after - 4.;
        let says = cut(&all.join(" · "), room / 13., cx);
        let from = base + point(px(after), px(0.));
        write_in(&says, 13., false, theme::faint(), from, window, cx);
    }

    /// Lines that help to see where things are. They are never handed over.
    fn paint_guides(&self, at: Bounds<Pixels>, window: &mut Window) {
        let (thirds, safe) = (self.store.thirds, self.store.safe);
        let (w, h) = (at.size.width, at.size.height);
        let dark = gpui::rgba(0x1c1c1e42);
        for (color, off) in [(gpui::rgba(0xffffff90), 1.), (dark, 0.)] {
            let from = at.origin + point(px(off), px(off));
            for part in [1. / 3., 2. / 3.].into_iter().filter(|_| thirds) {
                for (origin, size) in [
                    (from + point(w * part, px(0.)), size(px(1.), h)),
                    (from + point(px(0.), h * part), size(w, px(1.))),
                ] {
                    window.paint_quad(fill(Bounds { origin, size }, color));
                }
            }
            for (part, style) in [(0.05, BorderStyle::Solid), (0.1, BorderStyle::Dashed)]
                .into_iter()
                .filter(|_| safe)
            {
                let at = Bounds {
                    origin: from + point(w * part, h * part),
                    size: size(w * (1. - part * 2.), h * (1. - part * 2.)),
                };
                window.paint_quad(outline(at, color, style));
            }
        }
    }

    fn paint_picture(&self, slot: Slot, at: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let mask = ContentMask { bounds: at };
        window.with_content_mask(Some(mask), |window| {
            self.paint_strokes(slot, at, window);
            self.paint_marks(slot, at, window, cx);
        });
    }

    fn paint_strokes(&self, slot: Slot, at: Bounds<Pixels>, window: &mut Window) {
        let show = |window: &mut Window, at: Bounds<Pixels>, image: &Arc<RenderImage>| {
            let _ = window.paint_image(at, at, Default::default(), image.clone(), 0, false);
        };
        let made = self.cells.get(&slot).and_then(|c| c.made.as_ref());
        // Until the strokes are made there is the small picture of the row.
        let Some(baked) = made else {
            if let Some(image) = self.printed(slot, Print::Small) {
                show(window, at, &image);
            }
            return;
        };
        let wide = f32::from(at.size.width);
        let k = wide / baked.layers.size().0 as f32;
        let place = |x: f32, y: f32, w: f32, h: f32| Bounds {
            origin: at.origin + point(px(x * k), px(y * k)),
            size: size(px(w * k), px(h * k)),
        };
        if let Some((a, image)) = &baked.under {
            show(window, place(a.x, a.y, a.w, a.h), image);
        }
        if slot.last {
            let first = Slot {
                last: false,
                ..slot
            };
            if let Some(image) = self.printed(first, Print::Ghost) {
                show(window, at, &image);
            }
        }
        // While some of the strokes are held all of them are seen as they would be then.
        let made = (baked.layers.size().0, &baked.tiles[..]);
        let (pixels, tiles) = self.held_tiles(slot).unwrap_or(made);
        let k = wide / pixels as f32;
        for (p, image) in tiles {
            if let Some(image) = image {
                let (x, y) = (p.x as f32 * k, p.y as f32 * k);
                let size = size(px((p.r - p.x) as f32 * k), px((p.b - p.y) as f32 * k));
                let origin = at.origin + point(px(x), px(y));
                show(window, Bounds { origin, size }, image);
            }
        }
    }

    fn paint_marks(&self, slot: Slot, at: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        if !self.show.marks {
            return;
        }
        let k = f32::from(at.size.width) / WIDE;
        let middle = at.origin + point(px(0.), at.size.height / 2.);
        let live = self.live.iter().filter(|l| l.slot == slot).map(|l| &l.mark);
        let marks = &self.board.picture(slot).marks;
        let (there, high) = (marks.len(), self.sheet().h);
        let marks = marks.iter().map(|m| &**m);
        let mut lit = false;
        for (n, mark) in marks.chain(live).enumerate() {
            if self.note.as_ref().is_some_and(|w| w.hides(slot, n)) {
                continue;
            }
            let picked = self.picked == Some((slot, n));
            let held = self.held.as_ref().filter(|_| picked);
            let moved = match (held, mark) {
                (Some(held), _) => Some(held.mark(mark)),
                // It is seen as it will be.
                (None, Mark::Light(light)) if n >= there => {
                    Some(Mark::Light(marks::aimed(*light, high)))
                }
                _ => self.held_mark(slot, n, mark),
            };
            let mark = moved.as_ref().unwrap_or(mark);
            for piece in marks::pieces(mark) {
                paint_piece(piece, middle, k, 1., window);
            }
            if let Some(note) = marks::note(mark, high) {
                let words = export::words(&note);
                let from = middle + point(px(words.x * k), px(words.base * k));
                write(&words, from, k, window, cx);
            }
            if let Mark::Light(light) = mark {
                let moves = n >= there || held.is_some_and(|h| h.goes);
                if picked || moves {
                    self.paint_light_help(light, moves, middle, k, window, cx);
                }
                lit = true;
                continue;
            }
            if picked {
                let a = marks::area(mark, |note| Self::wide(note, cx));
                let around = Bounds {
                    origin: middle + point(px(a.x * k), px(a.y * k)),
                    size: size(px(a.w * k), px(a.h * k)),
                };
                let mut line = outline(around.dilate(px(4.)), theme::accent(), BorderStyle::Dashed);
                line.border_widths = px(1.5).into();
                window.paint_quad(line.corner_radii(px(4.)));
            }
        }
        if !lit {
            self.paint_sign(
                slot,
                middle,
                k,
                if k < 0.5 { 0.85 } else { 0.6 },
                window,
                cx,
            );
        }
    }

    pub(super) fn drawing(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let me = cx.entity();
        let page = canvas(
            |_, _, _| (),
            move |bounds, (), window, cx| {
                me.update(cx, |desk, cx| {
                    let mut mask = bounds;
                    mask.size.width -= px(desk.frame().panel());
                    let mask = ContentMask { bounds: mask };
                    window.with_content_mask(Some(mask), |window| desk.paint(window, cx));
                });
                // Wherever it is, and before anything that is there: a card that is open may close.
                let desk = me.clone();
                window.on_mouse_event(move |event: &MouseDownEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        desk.update(cx, |desk, cx| desk.pressed(event.position, cx));
                    }
                });
                // Also outside of it, as long as the button is held.
                let desk = me.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase.bubble() {
                        desk.update(cx, |desk, cx| desk.mouse_moved(event, window, cx));
                    }
                });
                let desk = me.clone();
                window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                    if phase.bubble() {
                        desk.update(cx, |desk, cx| {
                            // The other button holds the picture only.
                            if event.button != MouseButton::Right || desk.pan.is_some() {
                                desk.mouse_lifted(window, cx);
                            }
                        });
                    }
                });
            },
        );
        let over = self.over.filter(|_| self.wall);
        let look = match () {
            () if self.pan.is_some() || self.carried.is_some() => CursorStyle::ClosedHand,
            () if self.space.is_some() => CursorStyle::OpenHand,
            () if over.is_some_and(|at| self.name_at(at).is_some()) => CursorStyle::OpenHand,
            () if self.player.runs() || self.tool == Tool::Hand => CursorStyle::Arrow,
            () if self.hold.is_some() => CursorStyle::ClosedHand,
            () if self.tool == Tool::Lasso => {
                let over = self.over.map(|at| self.grip_look(at));
                over.unwrap_or(CursorStyle::Crosshair)
            }
            () if self.tool == Tool::Words => CursorStyle::IBeam,
            () => CursorStyle::Crosshair,
        };
        div()
            .id("drawing")
            .absolute()
            .size_full()
            .cursor(look)
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::mouse_down))
            .on_scroll(cx.listener(|desk, event: &ScrollEvent, _, cx| {
                let far = f32::from(event.delta.pixel_delta(px(40.)).y);
                desk.wheel(event.position, far, cx);
            }))
            .on_drop(cx.listener(|desk, paths: &ExternalPaths, window, cx| {
                desk.dropped(paths, window.mouse_position(), cx);
            }))
            .child(page.size_full())
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // What is pressed says who has the keyboard, and not the window around it.
        window.prevent_default();
        // Pressed by accident while the other one draws.
        if event.button == MouseButton::Right && self.live.is_some() {
            return;
        }
        window.focus(&self.focus, cx);
        // Whatever a pen did, it is not told of its end any more.
        self.touched = false;
        if event.button == MouseButton::Left {
            self.press(event.position, 0.5, false, window, cx);
        } else {
            self.grab(event.position, event.button == MouseButton::Right, cx);
        }
        cx.notify();
    }

    fn mouse_moved(&mut self, event: &MouseMoveEvent, _: &Window, cx: &mut Context<Self>) {
        self.hover(event.position, cx);
        let holds = self.held.is_some() || self.carried.is_some() || self.pull.is_some();
        let draws = self.live.is_some() || self.pan.is_some() || self.holds_caught();
        let holds = holds || self.player.holds() || self.sounds.holds();
        if self.touched || !draws && !holds {
            return;
        }
        // It was let go where nobody told of it.
        if event.pressed_button.is_none() {
            self.lift(cx);
            return;
        }
        self.drag(event.position, 0.5, event.modifiers, cx);
        self.grow(cx);
    }
}

/// White paper with a shadow.
fn paper(at: Bounds<Pixels>, window: &mut Window) {
    let dark = if theme::dark() { 0.5 } else { 0.16 };
    let shadow = BoxShadow::new(px(0.), px(4.), gpui::black().opacity(dark)).blur_radius(px(20.));
    window.paint_drop_shadows(at, px(ROUND).into(), &[shadow]);
    window.paint_quad(fill(at, gpui::white()).corner_radii(px(ROUND)));
}

/// The place for a new shot.
fn paint_new(at: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
    let mut line = outline(at, theme::pale(), BorderStyle::Dashed);
    line.border_widths = px(1.5).into();
    window.paint_quad(line.corner_radii(px(ROUND)));
    let from = at.center() + point(px(-8.), px(9.));
    write_in("+", 26., false, theme::pale(), from, window, cx);
}

thread_local! {
    /// What [`letter`] has said before. A page full of text asks for each of its letters whenever it is drawn.
    static LETTERS_WIDE: RefCell<HashMap<char, f32>> = RefCell::default();
}

/// How wide a letter is that is 1 high.
pub(super) fn letter(letter: char, cx: &App) -> f32 {
    if let Some(wide) = LETTERS_WIDE.with_borrow(|all| all.get(&letter).copied()) {
        return wide;
    }
    let system = cx.text_system();
    let font = system.resolve_font(&font(FACE));
    let wide = system.advance(font, px(100.), letter);
    let wide = wide.map_or(1., |s| f32::from(s.width) / 100.);
    LETTERS_WIDE.with_borrow_mut(|all| all.insert(letter, wide));
    wide
}

/// What there is room for of a text, which is so many times as wide as a letter is high.
pub(super) fn cut(text: &str, room: f32, cx: &App) -> String {
    let mut wide = 0.;
    let mut end = None;
    for (at, c) in text.char_indices() {
        wide += letter(c, cx);
        if wide > room - 1. && end.is_none() {
            end = Some(at);
        }
        if wide > room {
            return format!("{}…", &text[..end.unwrap_or(at)]);
        }
    }
    text.into()
}

fn plain_words(text: &str, size: f32, color: u32) -> Words {
    Words {
        text: text.into(),
        x: 0.,
        base: 0.,
        size,
        bold: false,
        color,
        after: None,
    }
}

/// Writes words, `k` times as large, whose letters stand here. Says how wide they are.
pub(super) fn write(
    words: &Words,
    at: Point<Pixels>,
    k: f32,
    window: &mut Window,
    cx: &mut App,
) -> f32 {
    let color = plain(words.color);
    write_in(
        &words.text,
        words.size * k,
        words.bold,
        color,
        at,
        window,
        cx,
    )
}

pub(super) fn write_in(
    text: &str,
    size: f32,
    bold: bool,
    color: Hsla,
    at: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) -> f32 {
    let mut face = font(FACE);
    if bold {
        face.weight = FontWeight::BOLD;
    }
    let run = TextRun {
        len: text.len(),
        font: face,
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let text = SharedString::from(text.to_string());
    let line = window
        .text_system()
        .shape_line(text, px(size), &[run], None);
    let top = at - point(px(0.), line.ascent);
    let height = line.ascent + line.descent;
    let _ = line.paint(top, height, TextAlign::Left, None, window, cx);
    f32::from(line.width)
}

pub(super) fn plain(color: u32) -> Hsla {
    gpui::rgb(color).into()
}

pub(super) fn paint_piece(
    piece: Piece,
    middle: Point<Pixels>,
    k: f32,
    alpha: f32,
    window: &mut Window,
) {
    let place = |(x, y): &(f32, f32)| middle + point(px(x * k), px(y * k));
    let (points, mut path, closed, color) = match piece {
        Piece::Fill(points, color, alpha) => {
            let color = plain(color).opacity(alpha);
            (points, PathBuilder::fill(), true, color)
        }
        Piece::Line(points, width, color, closed) => {
            let width = px((width * k).max(1.));
            (points, PathBuilder::stroke(width), closed, plain(color))
        }
    };
    let points: Vec<_> = points.iter().map(place).collect();
    path.add_polygon(&points, closed);
    if let Ok(path) = path.build() {
        window.paint_path(path, color.opacity(alpha));
    }
}
