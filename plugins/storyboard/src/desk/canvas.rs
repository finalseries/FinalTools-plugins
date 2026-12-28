//! The page on the screen. Strokes are pixels that are made aside and go to the screen in pieces; all else is drawn anew each
//! time. While a stroke grows, only the pieces it touches are made again.

use std::cell::RefCell;

use gpui::{
    canvas, fill, font, outline, size, BorderStyle, ContentMask, CursorStyle, FontWeight, Hitbox,
    HitboxBehavior, Hsla, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PathBuilder,
    RenderImage, ScrollEvent, TextAlign, TextRun,
};
use image::imageops;

use super::*;
use crate::ink::{self, Growing, Layers, Pixels as Part};
use crate::marks::Piece;
use crate::sheet::Words;
use crate::theme;

/// No picture has more pixels from left to right: nearer than that its pixels become larger.
const WIDEST: u32 = 2400;
/// How long the size has to stay before strokes are made in it.
const CALM: Duration = Duration::from_millis(80);
/// Around the page.
const ROOM: f32 = 24.;
const FACE: &str = "Microsoft YaHei UI";

/// What a picture looks like now.
#[derive(Default)]
pub(super) struct Cell {
    made: Option<Baked>,
    /// It is being made.
    job: Option<Task<()>>,
}

#[cfg(test)]
impl Cell {
    pub fn shown(&self) -> Option<(&Layers, &[Shown])> {
        self.made.as_ref().map(|b| (&b.layers, &b.tiles[..]))
    }
}

/// A part of a picture, and what is seen there unless that is nothing.
type Shown = (Part, Option<Arc<RenderImage>>);

/// A picture as pixels.
struct Baked {
    picture: Arc<Picture>,
    show: Show,
    layers: Layers,
    tiles: Vec<Shown>,
    /// The reference, and where in the picture it lies, in pixels.
    under: Option<(Area, Arc<RenderImage>)>,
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
        }
    }

    fn images(self) -> impl Iterator<Item = Arc<RenderImage>> {
        let tiles = self.tiles.into_iter().filter_map(|t| t.1);
        tiles.chain(self.under.map(|u| u.1))
    }

    /// The layers have changed in a part. Gives the images that nobody needs any more.
    fn redo(&mut self, part: Part, old: &mut Vec<Arc<RenderImage>>) {
        for (at, image) in self.tiles.iter_mut().filter(|t| t.0.meets(&part)) {
            old.extend(image.take());
            *image = self.layers.tile(*at, self.show.draft, self.show.ink);
        }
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
        let per = per(self.board.layout);
        for n in self.page * per..(self.page + 1) * per {
            let slot = self.board.layout.slot(n);
            let picture = self.board.picture(slot);
            if let Some(at) = made.iter().position(|b| Arc::ptr_eq(&b.picture, picture)) {
                let made = Some(made.swap_remove(at));
                self.cells.insert(slot, Cell { made, job: None });
            }
        }
        self.old.extend(made.into_iter().flat_map(Baked::images));
    }

    /// How many pixels a picture has on the screen.
    fn pixels(&self, area: Area, scale: f32) -> (u32, u32) {
        let w = (area.w * self.view.k * scale).round();
        ink::size((w as u32).clamp(1, WIDEST), self.board.ratio())
    }

    /// Before a stroke. The picture has to be there as it is now, for the stroke is drawn on it.
    pub(super) fn growth(&mut self, slot: Slot) -> Growth {
        let picture = self.board.picture(slot).clone();
        let (layer, show) = (self.layer, self.shows());
        let cell = self.cells.entry(slot).or_default();
        // What is being made would be without the stroke.
        cell.job = None;
        let old = cell.made.take();
        let now = |b: &Baked| Arc::ptr_eq(&b.picture, &picture) && b.show == show;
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

    /// Shows what the hand has done since the last time.
    pub(super) fn grow(&mut self, cx: &mut Context<Self>) {
        if self.pan.is_some() || self.held.is_some() || self.carried.is_some() {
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

    /// The page as large as the window lets it be.
    fn fit(&mut self, sheet: &Sheet) {
        let (w, h) = (
            f32::from(self.bounds.size.width),
            f32::from(self.bounds.size.height),
        );
        let first = self.page * per(self.board.layout);
        let cell = self.board.layout.cell(self.slot) - first;
        let a = match sheet.cells.get(cell).filter(|_| self.alone) {
            Some(cell) => *cell,
            None => Area {
                x: 0.,
                y: 0.,
                w: sheet.w,
                h: sheet.h,
            },
        };
        let k = ((w - ROOM * 2.) / a.w).min((h - ROOM * 2.) / a.h).max(0.05);
        self.view = View {
            x: (w - a.w * k) / 2. - a.x * k,
            y: (h - a.h * k) / 2. - a.y * k,
            k,
        };
    }

    /// Where something on the page is in the window.
    fn place(&self, a: Area) -> Bounds<Pixels> {
        let v = self.view;
        let o = self.bounds.origin;
        Bounds {
            origin: point(o.x + px(v.x + a.x * v.k), o.y + px(v.y + a.y * v.k)),
            size: size(px(a.w * v.k), px(a.h * v.k)),
        }
    }

    /// Before the page is drawn: everything has its place, and pictures that are not there in this size are begun.
    fn lay(
        &mut self,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Sheet {
        let (sheet, show) = (self.sheet(), self.shows());
        self.bounds = bounds;
        if self.fits && self.live.is_none() {
            self.fit(&sheet);
        }
        self.drop_old(window);
        let scale = window.scale_factor();
        let first = self.page * per(self.board.layout);
        for (n, area) in sheet.cells.iter().enumerate() {
            let slot = self.board.layout.slot(first + n);
            let hidden = !self.place(*area).intersects(&bounds);
            if hidden || self.live.as_ref().is_some_and(|l| l.slot == slot) {
                continue;
            }
            let size = self.pixels(*area, scale);
            let picture = self.board.picture(slot);
            let cell = self.cells.entry(slot).or_default();
            if cell.job.is_some() {
                continue;
            }
            let made = cell.made.as_ref();
            let same = made.is_some_and(|b| Arc::ptr_eq(&b.picture, picture) && b.show == show);
            if same && made.is_some_and(|b| b.layers.size() == size) {
                continue;
            }
            // Another size comes with each turn of the wheel. What is there is drawn larger until it stays.
            let wait = if same { CALM } else { Duration::ZERO };
            cell.job = Some(cx.spawn(async move |this, cx| {
                if wait > Duration::ZERO {
                    cx.background_executor().timer(wait).await;
                }
                let what = this.update(cx, |desk, _| {
                    let area = desk.area(slot)?;
                    let size = desk.pixels(area, scale);
                    Some((desk.board.picture(slot).clone(), size, desk.shows()))
                });
                let Ok(Some((picture, size, show))) = what else {
                    return;
                };
                let made = cx.background_spawn(async move { Baked::new(picture, size, show) });
                let made = made.await;
                let _ = this.update(cx, |desk, cx| desk.baked(slot, made, cx));
            }));
        }
        sheet
    }

    pub(super) fn drop_old(&mut self, window: &mut Window) {
        for image in self.old.drain(..) {
            let _ = window.drop_image(image);
        }
    }

    /// Where a picture is on the page, if it is on this one.
    pub(super) fn area(&self, slot: Slot) -> Option<Area> {
        let first = self.page * per(self.board.layout);
        let n = self.board.layout.cell(slot).checked_sub(first)?;
        self.sheet().cells.get(n).copied()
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

    fn paint(&self, sheet: &Sheet, window: &mut Window, cx: &mut App) {
        let k = self.view.k;
        let whole = Area {
            x: 0.,
            y: 0.,
            w: sheet.w,
            h: sheet.h,
        };
        let page = self.place(whole);
        window.paint_quad(fill(page, plain(0xffffff)));
        window.paint_quad(outline(page, theme::line(), BorderStyle::Solid));
        let first = self.page * per(self.board.layout);
        for (n, area) in sheet.cells.iter().enumerate() {
            let slot = self.board.layout.slot(first + n);
            let at = self.place(*area);
            if at.intersects(&self.bounds) {
                let mask = ContentMask { bounds: at };
                window.with_content_mask(Some(mask), |window| {
                    self.paint_picture(slot, at, window, cx);
                });
            }
        }
        for rule in &sheet.rules {
            // At least a pixel wide, and on whole ones: half of one would come and go with the size.
            let scale = window.scale_factor();
            let at = self.place(rule.area());
            let thick = ((rule.width * k * scale).round().max(1.)) / scale;
            let whole = |v: Pixels| px((f32::from(v) * scale).round() / scale);
            let long = |v: Pixels| px(f32::from(v).max(thick));
            let mut at = Bounds {
                origin: at.origin.map(whole),
                size: at.size.map(long),
            };
            if rule.from.0 == rule.to.0 {
                at.size.width = px(thick);
            } else {
                at.size.height = px(thick);
            }
            window.paint_quad(fill(at, plain(rule.color)));
        }
        let mut end = 0.;
        for words in &sheet.words {
            let x = words.after.map_or(words.x, |gap| end + gap);
            let from = self.place(at_base(x, words)).origin;
            end = x + write(words, from, k, window, cx) / k;
        }
        for block in &sheet.blocks {
            for words in block.wrapped(|c| letter(c, cx)) {
                let from = self.place(at_base(words.x, &words)).origin;
                write(&words, from, k, window, cx);
            }
        }
        if let Some(area) = self.area(self.slot).filter(|_| !self.alone) {
            let mut at = self.place(area).dilate(px(1.5 * k.max(1.)));
            at.origin.x = at.origin.x.round();
            at.origin.y = at.origin.y.round();
            let mut line = outline(at, theme::accent(), BorderStyle::Solid);
            line.border_widths = px(2.).into();
            window.paint_quad(line);
        }
        self.paint_carried(sheet, window, cx);
        self.paint_tip(sheet, window);
    }

    /// The shot that is held, and where it would go.
    fn paint_carried(&self, sheet: &Sheet, window: &mut Window, cx: &mut App) {
        let Some((carried, (_, line))) = self.carried.as_ref().and_then(|c| Some((c, c.to?)))
        else {
            return;
        };
        let first = self.page * sheet.shots.len();
        let from = carried.shot.checked_sub(first);
        if let Some(from) = from.and_then(|n| sheet.shots.get(n)) {
            window.paint_quad(fill(self.place(*from), plain(0xffffff).opacity(0.6)));
        }
        let mut at = self.place(line.area());
        at.size.width = at.size.width.max(px(3.));
        at.size.height = at.size.height.max(px(3.));
        window.paint_quad(fill(at, theme::accent()).corner_radii(px(1.5)));
        let words = Words {
            text: format!("镜头 {}", carried.shot + 1),
            x: 0.,
            base: 0.,
            size: 13.,
            bold: true,
            color: 0xffffff,
            after: None,
        };
        let from = carried.at + point(px(22.), px(26.));
        let wide = words.text.chars().map(|c| letter(c, cx)).sum::<f32>() * words.size;
        let behind = Bounds {
            origin: from - point(px(9.), px(18.)),
            size: size(px(wide + 20.), px(26.)),
        };
        window.paint_quad(fill(behind, theme::accent()).corner_radii(px(7.)));
        write(&words, from, 1., window, cx);
    }

    fn paint_picture(&self, slot: Slot, at: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        if let Some(baked) = self.cells.get(&slot).and_then(|c| c.made.as_ref()) {
            let k = f32::from(at.size.width) / baked.layers.size().0 as f32;
            let place = |x: f32, y: f32, w: f32, h: f32| Bounds {
                origin: at.origin + point(px(x * k), px(y * k)),
                size: size(px(w * k), px(h * k)),
            };
            let mut show = |at: Bounds<Pixels>, image: &Arc<RenderImage>| {
                let _ = window.paint_image(at, at, Default::default(), image.clone(), 0, false);
            };
            if let Some((a, image)) = &baked.under {
                show(place(a.x, a.y, a.w, a.h), image);
            }
            for (p, image) in &baked.tiles {
                if let Some(image) = image {
                    let (x, y) = (p.x as f32, p.y as f32);
                    show(place(x, y, p.r as f32 - x, p.b as f32 - y), image);
                }
            }
        }
        if !self.shows().marks {
            return;
        }
        let k = f32::from(at.size.width) / WIDE;
        let middle = at.origin + point(px(0.), at.size.height / 2.);
        let live = self.live.iter().filter(|l| l.slot == slot).map(|l| &l.mark);
        let marks = self.board.picture(slot).marks.iter().map(|m| &**m);
        for (n, mark) in marks.chain(live).enumerate() {
            if self.note.as_ref().is_some_and(|w| w.hides(slot, n)) {
                continue;
            }
            let picked = self.picked == Some((slot, n));
            let held = self.held.as_ref().filter(|_| picked);
            let moved = held.map(|h| marks::moved(mark, h.by));
            let mark = moved.as_ref().unwrap_or(mark);
            for piece in marks::pieces(mark) {
                paint_piece(piece, middle, k, window);
            }
            if let Mark::Words(note) = mark {
                let words = export::words(note);
                let from = middle + point(px(words.x * k), px(words.base * k));
                write(&words, from, k, window, cx);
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
    }

    pub(super) fn drawing(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let me = cx.entity();
        let page = canvas(
            {
                let me = me.clone();
                move |bounds, window, cx| {
                    me.update(cx, |desk, cx| {
                        let sheet = desk.lay(bounds, window, cx);
                        let beside = desk.beside(&sheet, window);
                        (sheet, beside)
                    })
                }
            },
            move |bounds, (sheet, beside), window, cx| {
                let mask = ContentMask { bounds };
                for (look, at) in &beside {
                    window.set_cursor_style(*look, at);
                }
                window.with_content_mask(Some(mask), |window| {
                    me.update(cx, |desk, cx| desk.paint(&sheet, window, cx));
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
                            // The other button holds the page only.
                            if event.button != MouseButton::Right || desk.pan.is_some() {
                                desk.mouse_lifted(window, cx);
                            }
                        });
                    }
                });
            },
        );
        let look = match () {
            () if self.pan.is_some() || self.carried.is_some() => CursorStyle::ClosedHand,
            () if self.space => CursorStyle::OpenHand,
            () if self.tool == Tool::Hand => CursorStyle::Arrow,
            () if self.tool == Tool::Words => CursorStyle::IBeam,
            () => CursorStyle::Crosshair,
        };
        let note = self.note.as_ref().zip(self.note_place()).map(|(note, at)| {
            let at = Bounds {
                origin: at.origin - self.bounds.origin,
                ..at
            };
            div()
                .absolute()
                .left(at.origin.x)
                .top(at.origin.y)
                .w(at.size.width)
                .h(at.size.height)
                .px(px(9.))
                .rounded(px(7.))
                .border_1()
                .border_color(theme::accent())
                .bg(theme::bar())
                .shadow_md()
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(note.field.clone())
        });
        div()
            .id("drawing")
            .relative()
            .overflow_hidden()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(theme::desk())
            .cursor(look)
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::mouse_down))
            .on_scroll(cx.listener(|desk, event: &ScrollEvent, _, cx| {
                let far = f32::from(event.delta.pixel_delta(px(40.)).y);
                desk.zoom(event.position, (far * 0.0025).exp(), cx);
            }))
            .on_drop(cx.listener(|desk, paths: &ExternalPaths, window, cx| {
                desk.dropped(paths, window.mouse_position(), cx);
            }))
            .child(page.size_full())
            .children(note)
    }

    /// What is held or written in beside the pictures, and what the mouse looks like there.
    fn beside(&self, sheet: &Sheet, window: &mut Window) -> Vec<(CursorStyle, Hitbox)> {
        if self.space || self.pan.is_some() || self.carried.is_some() {
            return Vec::new();
        }
        let grips = sheet.grips.iter().map(|g| (CursorStyle::OpenHand, *g));
        let fields = sheet.fields.iter().map(|f| (CursorStyle::IBeam, f.0));
        let all = grips.chain(fields).map(|(look, area)| {
            let at = self.place(area).intersect(&self.bounds);
            (look, window.insert_hitbox(at, HitboxBehavior::Normal))
        });
        all.collect()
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
            self.grab(event.position, cx);
        }
        cx.notify();
    }

    fn mouse_moved(&mut self, event: &MouseMoveEvent, _: &Window, cx: &mut Context<Self>) {
        self.hover(event.position, cx);
        let holds = self.held.is_some() || self.carried.is_some();
        if self.touched || self.live.is_none() && self.pan.is_none() && !holds {
            return;
        }
        // It was let go where nobody told of it.
        if event.pressed_button.is_none() {
            self.lift(cx);
            return;
        }
        self.drag(event.position, 0.5, event.modifiers.alt);
        self.grow(cx);
    }
}

/// Where on the page words begin.
fn at_base(x: f32, words: &Words) -> Area {
    Area {
        x,
        y: words.base,
        ..Default::default()
    }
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

/// Writes words, `k` times as large, whose letters stand here. Says how wide they are.
fn write(words: &Words, at: Point<Pixels>, k: f32, window: &mut Window, cx: &mut App) -> f32 {
    let mut face = font(FACE);
    if words.bold {
        face.weight = FontWeight::BOLD;
    }
    let run = TextRun {
        len: words.text.len(),
        font: face,
        color: plain(words.color),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let text = SharedString::from(&words.text);
    let system = window.text_system();
    let line = system.shape_line(text, px(words.size * k), &[run], None);
    let top = at - point(px(0.), line.ascent);
    let height = line.ascent + line.descent;
    let _ = line.paint(top, height, TextAlign::Left, None, window, cx);
    f32::from(line.width)
}

fn plain(color: u32) -> Hsla {
    gpui::rgb(color).into()
}

fn paint_piece(piece: Piece, middle: Point<Pixels>, k: f32, window: &mut Window) {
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
        window.paint_path(path, color);
    }
}
