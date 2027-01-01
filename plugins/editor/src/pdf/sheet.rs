//! Drawing the pages, the small ones beside them, and what is chosen on them.

use std::sync::Arc;

use gpui::prelude::*;
use gpui::{
    canvas, div, fill, outline, point, px, rgb, size, AnyElement, BorderStyle, Bounds, ContentMask,
    Context, MouseButton, Pixels, RenderImage, ScrollDelta, ScrollEvent, TextAlign, TextRun,
    Window,
};
use hayro::kurbo::{Point, Rect};
use image::{Frame, RgbaImage};
use lang::{tr, trf, Spoken, Text};
use lopdf::ObjectId;

use super::paper::Leaf;
use super::press::{Done, Job, Key, Shot};
use super::view::{tuple, Drag, PdfView, Tool};
use crate::desk::tools::{icon, tip};
use crate::word::Moved;
use crate::{icons, theme};

/// Around the pages, and between them.
pub const EDGE: f32 = 16.;
pub const GAP: f32 = 12.;
/// The pages beside: how wide all of it is, and the most a page has.
pub const PANEL: f32 = 164.;
const THUMB: (f32, f32) = (104., 140.);
/// The number of a page beside and the space around both.
const FOOT: f32 = 36.;
/// The row of buttons above them.
const HEAD: f32 = 36.;
/// A page of more pixels is drawn as far as it is seen.
const MOST: u32 = 6_000_000;
/// The bytes of all pictures that are kept.
const KEPT: usize = 120 << 20;

struct Kept {
    id: ObjectId,
    shot: Shot,
    image: Arc<RenderImage>,
    /// When it was shown last.
    seen: u64,
}

/// The pictures of pages that are drawn already.
#[derive(Default)]
pub struct Shots {
    all: Vec<Kept>,
    now: u64,
}

impl Kept {
    fn bytes(&self) -> usize {
        self.shot.area.2 as usize * self.shot.area.3 as usize * 4
    }
}

impl Shots {
    fn has(&self, shot: &Shot) -> bool {
        self.all.iter().any(|k| k.shot == *shot)
    }

    /// The colour at a point of a page, when it was drawn.
    pub fn color(&self, rev: u64, p: Point) -> Option<gpui::Rgba> {
        self.all.iter().filter(|k| k.shot.rev == rev).find_map(|k| {
            let (x0, y0, w, h) = k.shot.area;
            let on = |v: f64| (v.max(0.) * f64::from(k.shot.scale) / 1000.) as u32;
            let (x, y) = (on(p.x).checked_sub(x0)?, on(p.y).checked_sub(y0)?);
            if x >= w || y >= h {
                return None;
            }
            let at = (y * w + x) as usize * 4;
            let [b, g, r, _]: [u8; 4] = k.image.as_bytes(0)?.get(at..at + 4)?.try_into().ok()?;
            Some(rgb(u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b)))
        })
    }

    /// Lets go of what was not shown for the longest time.
    fn sweep(&mut self, window: &mut Window) {
        let mut size: usize = self.all.iter().map(Kept::bytes).sum();
        self.all.sort_by_key(|k| k.seen);
        while size > KEPT && self.all[0].seen < self.now {
            let old = self.all.remove(0);
            size -= old.bytes();
            let _ = window.drop_image(old.image);
        }
    }
}

/// A picture as the window draws it.
pub fn picture(mut pixels: RgbaImage) -> Arc<RenderImage> {
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Arc::new(RenderImage::new(vec![Frame::new(pixels)]))
}

impl PdfView {
    /// A thread has done something.
    pub(super) fn came(&mut self, done: Done, cx: &mut Context<Self>) {
        match done {
            Done::Unavailable => {
                self.waiting = None;
                self.tell(
                    Text::new(
                        "无法启动 PDF 处理线程，请重新打开文件",
                        "The PDF engine couldn’t start. Open the file again",
                    ),
                    true,
                    cx,
                );
            }
            Done::Failed(key) => {
                let (rev, why) = match key {
                    Key::Draw(shot) => (shot.rev, Text::new("无法显示", "can’t be shown")),
                    Key::Read(rev) => (
                        rev,
                        Text::new(
                            "无法读取文字，不能完成查找",
                            "has text that can’t be read, so the search isn’t complete",
                        ),
                    ),
                };
                if let Some(n) = self.paper.leaves().iter().position(|l| l.rev == rev) {
                    if matches!(key, Key::Read(_)) {
                        self.waiting = None;
                    }
                    self.tell(
                        Spoken::of(|| trf!("PDF 第 {} 页{why}", "Page {} of the PDF {why}", n + 1)),
                        true,
                        cx,
                    );
                }
            }
            Done::Drawn(shot, pixels) => {
                let leaf = self.paper.leaves().iter().find(|l| l.rev == shot.rev);
                let pixels = RgbaImage::from_raw(shot.area.2, shot.area.3, pixels);
                if let (Some(leaf), Some(pixels)) = (leaf, pixels) {
                    if !self.shots.has(&shot) {
                        self.shots.all.push(Kept {
                            id: leaf.id,
                            shot,
                            // Its bytes are in the window's order already.
                            image: Arc::new(RenderImage::new(vec![Frame::new(pixels)])),
                            seen: self.shots.now,
                        });
                    }
                }
            }
            Done::Read(rev, text, index) => {
                let page = self.paper.leaves().iter().position(|l| l.rev == rev);
                if page.is_some_and(|n| self.near.contains(&n)) {
                    self.texts.entry(rev).or_insert_with(|| text.into());
                }
                self.indexed(rev, index, page);
                self.resume_find(cx);
                cx.emit(Moved);
            }
        }
        cx.notify();
    }

    /// The picture of a page at the size it is shown, as far as that is seen.
    fn shot(&self, leaf: &Leaf, scale: f32, frame: (f32, f32), window: &Window) -> Shot {
        let sharp = window.scale_factor();
        let scale = (scale * sharp * 1000.).round().max(1.) as u32;
        let long = |n: f64| ((n * f64::from(scale) / 1000.).round() as u32).max(1);
        let (w, h) = (long(leaf.size.0), long(leaf.size.1));
        let mut area = (0, 0, w.min(60000), h.min(60000));
        if u64::from(w) * u64::from(h) > u64::from(MOST) || w.max(h) > 60000 {
            // In steps, so that it is not drawn anew with every pixel it moves.
            let part = |from: f32, room: f32, all: u32| {
                let step = 512.;
                let a = ((from * sharp / step).floor() * step).max(0.) as u32;
                let b = (((from + room) * sharp / step).ceil() * step).max(0.) as u32;
                let a = a.min(all - 1);
                (a, b.clamp(a + 1, all) - a)
            };
            let x = part(
                f32::from(self.bounds.left()) - frame.0,
                self.bounds.size.width.into(),
                w,
            );
            let y = part(
                f32::from(self.bounds.top()) - frame.1,
                self.bounds.size.height.into(),
                h,
            );
            area = (x.0, y.0, x.1, y.1);
        }
        Shot {
            rev: leaf.rev,
            scale,
            area,
        }
    }

    /// Draws what there is of a page, the best last.
    fn paint_page(&mut self, id: ObjectId, shot: Shot, at: Bounds<Pixels>, window: &mut Window) {
        let now = self.shots.now;
        let mut fit: Vec<usize> = (0..self.shots.all.len())
            .filter(|i| self.shots.all[*i].shot.rev == shot.rev)
            .collect();
        if fit.is_empty() {
            // As it was before it was changed, until the new one comes.
            let old = (0..self.shots.all.len())
                .rev()
                .filter(|i| self.shots.all[*i].id == id);
            fit = old.take(1).collect();
        }
        let good = |k: &Kept| (k.shot == shot, k.shot.scale.abs_diff(shot.scale));
        fit.sort_by_key(|i| {
            let (exact, off) = good(&self.shots.all[*i]);
            (exact, std::cmp::Reverse(off))
        });
        let exact = fit.last().is_some_and(|i| self.shots.all[*i].shot == shot);
        let whole = |k: &Kept| k.shot.area.0 == 0 && k.shot.area.1 == 0;
        // One of the whole page lies below a part that does not reach as far.
        if exact && whole(&self.shots.all[fit[fit.len() - 1]]) || fit.len() > 3 {
            fit.drain(..fit.len() - if exact { 1 } else { 3 });
        }
        for i in fit {
            let kept = &mut self.shots.all[i];
            kept.seen = now;
            let s = kept.shot.scale as f32 / shot.scale as f32 * window.scale_factor();
            let (x, y, w, h) = kept.shot.area;
            let part = Bounds::new(
                at.origin + point(px(x as f32 / s), px(y as f32 / s)),
                size(px(w as f32 / s), px(h as f32 / s)),
            );
            let image = kept.image.clone();
            let _ = window.paint_image(part, part, Default::default(), image, 0, false);
        }
    }

    pub(super) fn paint(
        &mut self,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let first = self.bounds.size.width == px(0.);
        let moved = self.bounds != bounds;
        self.bounds = bounds;
        self.lay();
        if moved {
            // What is typed is placed before this is drawn.
            let me = cx.entity();
            cx.defer(move |cx| {
                me.update(cx, |_, cx| {
                    cx.notify();
                    if first {
                        cx.emit(Moved);
                    }
                })
            });
        }
        self.look_for(cx);
        self.shots.now += 1;
        let sharp = window.scale_factor();
        let even = |n: f32| (n * sharp).round() / sharp;
        let scale = self.scale();
        let (top, bottom) = (self.scroll.1, self.scroll.1 + f32::from(bounds.size.height));
        let from = self.tops.partition_point(|t| *t <= top).max(1) - 1;
        let count = self.paper.leaves().len();
        let to = self.tops[..count]
            .partition_point(|t| *t < bottom)
            .max(from + 1);
        self.near = from.saturating_sub(4)..to + 4;
        let mut jobs = Vec::new();
        for page in from..to {
            let leaf = self.paper.leaves()[page].clone();
            let (x, y, w, h) = self.frame(page);
            let (x, y) = (even(x), even(y));
            let at = Bounds::new(point(px(x), px(y)), size(px(w), px(h)));
            window.paint_quad(fill(at, rgb(0xffffff)));
            let shot = self.shot(&leaf, scale, (x, y), window);
            if !self.shots.has(&shot) {
                jobs.push(Job::Draw(shot, leaf.source()));
            }
            window.with_content_mask(Some(ContentMask { bounds: at }), |window| {
                self.paint_page(leaf.id, shot, at, window);
            });
            window.paint_quad(outline(at, theme::line(), BorderStyle::Solid));
            self.paint_marks(page, window);
        }
        for page in from..to {
            let leaf = &self.paper.leaves()[page];
            if !self.texts.contains_key(&leaf.rev) || !self.indexes.contains_key(&leaf.rev) {
                jobs.push(Job::Read(leaf.rev, leaf.source()));
            }
        }
        self.paint_chosen(window);
        self.want_thumbs(&mut jobs, window);
        // The pages before and after these.
        for page in [to, from.wrapping_sub(1)] {
            if let Some(leaf) = self.paper.leaves().get(page) {
                let (x, y, ..) = self.frame(page);
                let shot = self.shot(leaf, scale, (x, y), window);
                if !self.shots.has(&shot) {
                    jobs.push(Job::Draw(shot, leaf.source()));
                }
            }
        }
        if !self.finding.is_empty() && self.press.can_search(self.paper.leaves()) {
            let from = self.first_unread();
            let rest = self.paper.leaves()[from..].iter();
            let rest = rest.filter(|l| !self.indexes.contains_key(&l.rev));
            jobs.extend(rest.take(16).map(|l| Job::Read(l.rev, l.source())));
        }
        self.press.want(jobs);
        self.texts.retain(|rev, _| {
            let page = self.paper.leaves().iter().position(|l| l.rev == *rev);
            page.is_some_and(|p| self.near.contains(&p))
        });
        self.shots.sweep(window);
        self.paint_held(window);
        if let Some((y, len)) = self.bar() {
            let at = point(bounds.right() - px(9.), bounds.top() + px(y));
            let bar = Bounds::new(at, size(px(6.), px(len)));
            window.paint_quad(fill(bar, theme::faint().opacity(0.5)).corner_radii(px(3.)));
        }
        let strip = self.chosen().map(|c| tuple(c.1.origin));
        if strip != self.strip {
            // The buttons beside it are drawn before the pages are.
            self.strip = strip;
            let me = cx.entity();
            cx.defer(move |cx| me.update(cx, |_, cx| cx.emit(Moved)));
        }
    }

    /// What was found and what is chosen on a page.
    fn paint_marks(&mut self, page: usize, window: &mut Window) {
        let hits = self.hits.clone();
        let from = hits.partition_point(|h| h.0 < page);
        let to = hits.partition_point(|h| h.0 <= page);
        let any = self
            .sel
            .is_some_and(|(a, b)| (a.0.min(b.0)..=a.0.max(b.0)).contains(&page));
        if from == to && !any {
            return;
        }
        let text = self.text(page);
        let count = text.letters.len();
        for (_, a, b) in &hits[from..to] {
            for part in text.boxes((*a).min(count)..(*b).min(count)) {
                window.paint_quad(fill(self.boxed(page, part), theme::marked()));
            }
        }
        for part in text.boxes(self.chosen_on(page, count)) {
            // The one of all that were found.
            let color = if self.finding.is_empty() {
                gpui::Hsla::from(rgb(0x3b82f6)).opacity(0.3)
            } else {
                theme::hit()
            };
            window.paint_quad(fill(self.boxed(page, part), color));
        }
    }

    /// The note that is chosen, and the line under the mouse that can be changed.
    fn paint_chosen(&mut self, window: &mut Window) {
        let blue = theme::button();
        if self.tool == Tool::Retype && self.typing.is_none() {
            let spot = self
                .mouse
                .filter(|m| self.bounds.contains(m))
                .and_then(|m| self.spot(m));
            if let Some((page, p)) = spot {
                let text = self.text(page);
                let piece = text.near(p).map(|at| text.boxes(text.piece(at, |_| true)));
                for rect in piece.into_iter().flatten().take(1) {
                    let at = self.boxed(page, rect.inflate(2., 1.));
                    window.paint_quad(fill(at, blue.opacity(0.08)));
                    window.paint_quad(outline(at, blue.opacity(0.7), BorderStyle::Solid));
                }
            }
        }
        let Some((page, was, now)) = self.dragged().filter(|_| self.typing.is_none()) else {
            return;
        };
        let at = self.boxed(page, now);
        if was != now {
            // The same part of the page's picture, where it will be.
            let leaf = &self.paper.leaves()[page];
            let best = self.shots.all.iter().filter(|k| k.shot.rev == leaf.rev);
            if let Some(best) = best.max_by_key(|k| k.bytes()) {
                let s = f64::from(best.shot.scale) / 1000.;
                let (x, y, w, h) = best.shot.area;
                let (w, h) = (f64::from(w) / s, f64::from(h) / s);
                let (kx, ky) = (now.width() / was.width(), now.height() / was.height());
                let x0 = now.x0 - (was.x0 - f64::from(x) / s) * kx;
                let y0 = now.y0 - (was.y0 - f64::from(y) / s) * ky;
                let all = self.boxed(page, Rect::new(x0, y0, x0 + w * kx, y0 + h * ky));
                let image = best.image.clone();
                let mask = ContentMask { bounds: at };
                window.with_content_mask(Some(mask), |window| {
                    let _ = window.paint_image(all, all, Default::default(), image, 0, false);
                });
            }
        }
        window.paint_quad(outline(at, blue, BorderStyle::Solid));
        let nth = self.chosen.map(|c| c.1);
        let notes = self.notes(page);
        let Some(note) = notes.iter().find(|n| Some(n.nth) == nth) else {
            return;
        };
        let mut note = note.clone();
        note.rect = now;
        for corner in Self::corners(&note) {
            let c = self
                .boxed(page, Rect::from_origin_size(corner, (0., 0.)))
                .origin;
            let dot = Bounds::new(c - point(px(4.5), px(4.5)), size(px(9.), px(9.)));
            window.paint_quad(fill(dot, rgb(0xffffff)).corner_radii(px(2.)));
            window.paint_quad(outline(dot, blue, BorderStyle::Solid).corner_radii(px(2.)));
        }
    }

    /// The picture that is about to be put down, under the mouse.
    fn paint_held(&mut self, window: &mut Window) {
        let (Some(held), Some(mouse)) = (&self.held, self.mouse) else {
            return;
        };
        if !self.bounds.contains(&mouse) {
            return;
        }
        let image = held.image.clone();
        if let Some((page, p)) = self.spot(mouse) {
            if let Some(area) = self.held_at(page, p) {
                let at = self.boxed(page, area);
                let _ = window.paint_image(at, at, Default::default(), image, 0, false);
                window.paint_quad(outline(at, theme::button(), BorderStyle::Dashed));
            }
        }
    }

    // ---- the pages beside ----

    /// How high the small pages are at most, which is less when all of them are wide.
    pub(super) fn thumb_most(&self) -> f32 {
        let high = |l: &Leaf| (THUMB.0 * (l.size.1 / l.size.0) as f32).min(THUMB.1);
        self.paper.leaves().iter().map(high).fold(24., f32::max)
    }

    /// How far it is from one small page to the next.
    fn cell(&self) -> f32 {
        self.thumb_high + FOOT
    }

    /// Where a small page is in the window.
    fn thumb(&self, page: usize) -> Bounds<Pixels> {
        let (w, h) = self.paper.leaves()[page].size;
        let s = (THUMB.0 / w as f32).min(THUMB.1 / h as f32);
        let (w, h) = (w as f32 * s, h as f32 * s);
        let x = f32::from(self.panel_bounds.left()) + (PANEL - w) / 2.;
        let y = f32::from(self.panel_bounds.top()) + page as f32 * self.cell() - self.panel_scroll;
        let y = y + 10. + (self.thumb_high - h) / 2.;
        Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
    }

    pub(super) fn thumb_at(&self, p: gpui::Point<Pixels>) -> Option<usize> {
        let y = f32::from(p.y - self.panel_bounds.top()) + self.panel_scroll;
        let page = (y / self.cell()) as usize;
        (y >= 0. && page < self.paper.leaves().len()).then_some(page)
    }

    /// Before which page something is that is held here.
    pub(super) fn thumb_gap(&self, p: gpui::Point<Pixels>) -> usize {
        let y = f32::from(p.y - self.panel_bounds.top()) + self.panel_scroll;
        ((y / self.cell() + 0.5).max(0.) as usize).min(self.paper.leaves().len())
    }

    fn panel_clamp(&mut self) {
        let all = self.paper.leaves().len() as f32 * self.cell() + 8.;
        let most = (all - f32::from(self.panel_bounds.size.height)).max(0.);
        self.panel_scroll = self.panel_scroll.clamp(0., most);
    }

    fn thumbs(&self) -> std::ops::Range<usize> {
        let from = (self.panel_scroll / self.cell()) as usize;
        let more = (f32::from(self.panel_bounds.size.height) / self.cell()) as usize + 2;
        from..(from + more).min(self.paper.leaves().len())
    }

    fn thumb_shot(&self, page: usize, window: &Window) -> Shot {
        let leaf = &self.paper.leaves()[page];
        let at = self.thumb(page);
        let scale = f32::from(at.size.width) / leaf.size.0 as f32;
        self.shot(leaf, scale, (0., 0.), window)
    }

    fn want_thumbs(&self, jobs: &mut Vec<Job>, window: &Window) {
        if !self.panel || self.panel_bounds.size.height == px(0.) {
            return;
        }
        for page in self.thumbs() {
            let shot = self.thumb_shot(page, window);
            if !self.shots.has(&shot) {
                jobs.push(Job::Draw(shot, self.paper.leaves()[page].source()));
            }
        }
    }

    fn paint_panel(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.panel_bounds = bounds;
        // The page that is looked at comes along.
        let here = self.here;
        if self.strip_here != here {
            self.strip_here = here;
            let (top, high) = (here as f32 * self.cell(), f32::from(bounds.size.height));
            if top < self.panel_scroll {
                self.panel_scroll = top;
            } else if top + self.cell() > self.panel_scroll + high {
                self.panel_scroll = top + self.cell() - high;
            }
        }
        self.panel_clamp();
        for page in self.thumbs() {
            let at = self.thumb(page);
            window.paint_quad(fill(at, rgb(0xffffff)));
            let shot = self.thumb_shot(page, window);
            let id = self.paper.leaves()[page].id;
            window.with_content_mask(Some(ContentMask { bounds: at }), |window| {
                self.paint_page(id, shot, at, window);
            });
            let own = page == here;
            let (color, wide) = if own {
                (theme::button(), 2.)
            } else {
                (theme::line(), 1.)
            };
            let around = if own { at.dilate(px(2.)) } else { at };
            let frame = outline(around, color, BorderStyle::Solid).border_widths(px(wide));
            window.paint_quad(frame);
            let words = format!("{}", page + 1);
            let run = TextRun {
                len: words.len(),
                font: window.text_style().font(),
                color: if own { theme::accent() } else { theme::faint() },
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let line = window
                .text_system()
                .shape_line(words.into(), px(12.), &[run], None);
            let y = f32::from(bounds.top()) + page as f32 * self.cell() - self.panel_scroll
                + self.thumb_high
                + 14.;
            let x = f32::from(bounds.left()) + (PANEL - f32::from(line.width)) / 2.;
            let _ = line.paint(
                point(px(x), px(y)),
                px(18.),
                TextAlign::Left,
                None,
                window,
                cx,
            );
        }
        if let Drag::Page(from, Some(to)) = self.drag {
            let y = f32::from(bounds.top()) + to as f32 * self.cell() - self.panel_scroll + 1.;
            let at = point(bounds.left() + px(18.), px(y));
            let line = Bounds::new(at, size(px(PANEL - 36.), px(3.)));
            window.paint_quad(fill(line, theme::button()).corner_radii(px(1.5)));
            let at = self.thumb(from);
            window.paint_quad(fill(at, theme::canvas().opacity(0.6)));
        }
    }

    pub(super) fn panel_box(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let me = cx.entity();
        let list = canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                window.with_content_mask(Some(ContentMask { bounds }), |window| {
                    me.update(cx, |v, cx| v.paint_panel(bounds, window, cx));
                });
            },
        );
        type Act = fn(&mut PdfView, &mut Context<PdfView>);
        let all: [(&'static str, &'static str, Act); 4] = [
            (
                icons::TURN_LEFT,
                tr!("这一页向左转", "Rotate Page Left"),
                |v, cx| v.turn(-1, cx),
            ),
            (
                icons::TURN_RIGHT,
                tr!("这一页向右转", "Rotate Page Right"),
                |v, cx| v.turn(1, cx),
            ),
            (
                icons::PLUS,
                tr!(
                    "在这一页后面插入另一个 PDF",
                    "Insert Another PDF After This Page"
                ),
                |_, cx| cx.emit(Insert),
            ),
            (
                icons::DELETE,
                tr!("删除这一页", "Delete Page"),
                |v, cx| v.remove_page(cx),
            ),
        ];
        let free = !self.locked();
        let buttons = all.into_iter().filter(|_| free).map(|(data, words, act)| {
            div()
                .id(words)
                .size(px(28.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(5.))
                .cursor_pointer()
                .hover(|d| d.bg(theme::hover()))
                .tooltip(tip(words))
                .on_click(cx.listener(move |v, _, _, cx| {
                    act(v, cx);
                    cx.notify();
                }))
                .when(data == icons::DELETE, |d| d.ml(px(8.)))
                .child(icon(data).when(data == icons::DELETE, |i| i.text_color(theme::danger())))
        });
        let head = div()
            .h(px(HEAD))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(6.))
            .children(buttons);
        let list = div()
            .id("small pages")
            .flex_1()
            .min_h_0()
            .on_mouse_down(MouseButton::Left, cx.listener(Self::panel_down))
            .on_mouse_move(cx.listener(Self::panel_move))
            .on_mouse_up(MouseButton::Left, cx.listener(|v, _, _, cx| v.panel_up(cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|v, _, _, cx| v.panel_up(cx)))
            .on_scroll(cx.listener(|v, e: &ScrollEvent, _, cx| {
                v.panel_scroll -= match e.delta {
                    ScrollDelta::Pixels(p) => f32::from(p.y),
                    ScrollDelta::Lines(l) => l.y * 60.,
                };
                v.panel_clamp();
                cx.notify();
            }))
            .child(list.size_full());
        div()
            .w(px(PANEL))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .bg(theme::bar())
            .border_r_1()
            .border_color(theme::line())
            .when(free, |d| d.child(head))
            .child(list)
            .into_any_element()
    }
}

/// The person wants to put another file's pages in.
pub struct Insert;

impl gpui::EventEmitter<Insert> for PdfView {}
