//! Where the light comes from: one arrow in a picture, away from the sun at its tail. The shots after it may have the same.

use gpui::{canvas as painted, fill, img, outline, size, AnyElement, BorderStyle, RenderImage};

use super::bars::tip;
use super::canvas::{letter, paint_piece, write, write_in};
use super::cards::well;
use super::*;
use crate::board::{Depth, Light};
use crate::marks::{aimed, gap, read, side, sign, whence, Grip};
use crate::{ink, theme};

/// How large the ball is that shows how the light falls.
const BALL: f32 = 26.;

impl Desk {
    pub(super) fn picked_light(&self) -> Option<Light> {
        let (slot, n) = self.picked?;
        match self.board.picture(slot).marks.get(n).map(|m| &**m) {
            Some(Mark::Light(light)) => Some(*light),
            _ => None,
        }
    }

    /// The part of the light that is meant by a press there.
    pub(super) fn light_at(&self, at: Dot) -> Option<(usize, Grip)> {
        let (n, light) = self.board.picture(self.slot).light()?;
        let seen = self.show.marks && !self.on_wall();
        let grip = marks::grip(light, at, 1. / self.view.k).filter(|_| seen)?;
        Some((n, grip))
    }

    /// Whether the small sign of the light of an earlier shot is there.
    pub(super) fn on_sign(&self, at: Dot) -> bool {
        self.sign_now().is_some_and(|(light, z)| {
            gap(at, light.sun, light.to) < (30. * z).max(18. / self.view.k)
        })
    }

    fn sign_now(&self) -> Option<(Light, f32)> {
        let seen = self.show.marks && !self.on_wall();
        let (_, light) = self.board.lent(self.slot).filter(|_| seen)?;
        Some(sign(light, self.view.k, self.sheet().h))
    }

    /// A light was drawn. `was` says that another was picked, and that a small one is only the end of that.
    pub(super) fn drop_light(
        &mut self,
        slot: Slot,
        light: Light,
        was: bool,
        cx: &mut Context<Self>,
    ) -> Did {
        let far = light.to.far(light.sun);
        if was && far < 80. {
            return Did::Nothing;
        }
        if far < 45. && self.on_sign(light.sun) {
            return Did::Lent;
        }
        self.keep(cx);
        let high = self.sheet().h;
        // Where the light of an earlier shot is, or one that goes on, another at the end goes on in its place.
        let goes = |l: (Slot, &Light)| slot.last && l.1.on;
        let was = self.board.picture(slot).light().map(|l| l.1.on);
        let on = was.unwrap_or_else(|| self.board.lit(slot.shot).is_some_and(goes));
        let picture = self.board.picture_mut(slot);
        let light = aimed(Light { on, ..light }, high);
        picture.marks.push(Arc::new(Mark::Light(light)));
        picture.one_light();
        let n = picture.marks.len() - 1;
        self.changed(cx);
        self.picked = Some((slot, n));
        Did::Mark
    }

    /// The light that is picked is another one.
    fn edit_light(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Light)) {
        let (Some((slot, n)), Some(mut light)) = (self.picked, self.picked_light()) else {
            return;
        };
        let was = light;
        f(&mut light);
        if light == was {
            return;
        }
        self.keep(cx);
        self.board.picture_mut(slot).marks[n] = Arc::new(Mark::Light(light));
        if light.on && !was.on {
            // Also those that had none on purpose, up to the next that has its own.
            for shot in slot.shot + 1..self.board.shots.len() {
                if self.board.shot(shot).first.light().is_some() {
                    break;
                }
                if self.board.shot(shot).plain {
                    self.board.shot_mut(shot).plain = false;
                }
            }
        }
        self.changed(cx);
    }

    /// Whether shots after it have the light of this picture.
    pub(super) fn lights_others(&self, slot: Slot) -> bool {
        let after = slot.shot + 1..self.board.used();
        after
            .into_iter()
            .any(|n| self.board.lit(n).is_some_and(|l| l.0 == slot))
    }

    /// The camera is on the other side now: left and right are the other way around, and so are front and back.
    pub(super) fn light_from_behind(&mut self, cx: &mut Context<Self>) {
        let Some((_, light)) = self.board.lent(self.slot) else {
            return;
        };
        let over = |d: Dot| Dot { x: WIDE - d.x, ..d };
        let light = Light {
            sun: over(light.sun),
            to: over(light.to),
            depth: match light.depth {
                Depth::Front => Depth::Back,
                Depth::Side => Depth::Side,
                Depth::Back => Depth::Front,
            },
            on: false,
        };
        let (slot, high) = (self.slot, self.sheet().h);
        self.edit(slot, cx, |picture| {
            let light = Mark::Light(aimed(light, high));
            picture.marks.push(Arc::new(light));
        });
        self.picked = Some((slot, self.board.picture(slot).marks.len() - 1));
        self.card = Some(Card::Mark);
    }

    // What it looks like.

    pub(super) fn light_card(&self, light: Light, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let depths = [
            (
                Depth::Front,
                tr!("正面", "Front"),
                tr!(
                    "光在镜头这边，照亮正面",
                    "The light is on the camera’s side and falls on the front"
                ),
            ),
            (
                Depth::Side,
                tr!("侧面", "Side"),
                tr!(
                    "光在旁边，一半亮一半暗",
                    "The light is beside the subject: one half bright, the other dark"
                ),
            ),
            (
                Depth::Back,
                tr!("逆光", "Back"),
                tr!(
                    "光在后面，正面暗、边缘亮",
                    "The light is behind the subject: a dark front with bright edges"
                ),
            ),
        ];
        let depths = depths.map(|(depth, name, says)| {
            let on = light.depth == depth;
            self.choice(name, "depth", on, cx, move |desk, cx| {
                desk.edit_light(cx, |light| light.depth = depth);
            })
            .tooltip(tip(says))
        });
        let says = trf!("光从{}来", "Light from the {}", whence(&light));
        vec![
            self.told_light(&light, says),
            div()
                .mx(px(4.))
                .flex()
                .items_center()
                .child(well().children(depths))
                .into_any_element(),
            self.offer(
                tr!("后面的格也用", "Use in Later Shots"),
                light.on,
                cx,
                |desk, _, cx| {
                    desk.edit_light(cx, |light| light.on = !light.on);
                },
            )
            .into_any_element(),
            self.offer(tr!("删掉", "Delete"), false, cx, |desk, _, cx| {
                desk.remove_picked(cx)
            })
            .into_any_element(),
        ]
    }

    /// What can be done with the light of an earlier shot, and where its sign is.
    pub(super) fn lent_card(&self, cx: &mut Context<Self>) -> Option<(Vec<AnyElement>, Area)> {
        let (from, light) = self.board.lent(self.slot)?;
        let (small, z) = self.sign_now()?;
        let around = marks::area(&Mark::Light(small), |_| 0.);
        let around = Area {
            w: around.w.max(60. * z),
            h: around.h.max(60. * z),
            ..around
        };
        let mut all = vec![self.told_light(light, read(light))];
        if from.shot == self.slot.shot {
            let same = div()
                .px(px(12.))
                .flex()
                .items_center()
                .child(tr!("和首帧一样", "Same as the first frame"));
            all.push(same.text_color(theme::faint()).into_any_element());
            return Some((all, around));
        }
        let says = trf!(
            "第 {} 格的光 ›",
            "Light from Shot {} ›",
            self.board.number(from.shot)
        );
        all.push(
            self.offer(says, false, cx, move |desk, _, cx| desk.go(from, cx))
                .into_any_element(),
        );
        let turns = light.depth != Depth::Side || side(light).0 != 0;
        if turns {
            let turn = self.offer(
                tr!("切到对面拍", "Shoot from the Other Side"),
                false,
                cx,
                |desk, _, cx| {
                    desk.light_from_behind(cx);
                },
            );
            let says = tr!("镜头转到对面：左右和前后都反过来，只改这一格", "Turns the camera around: left and right, front and back are swapped. Only this shot changes.");
            all.push(turn.tooltip(tip(says)).into_any_element());
        }
        let ends = self.offer(
            tr!("从这一格起不用", "Stop from This Shot On"),
            false,
            cx,
            |desk, _, cx| {
                desk.card = None;
                desk.edit_shot(cx, |shot| shot.plain = true);
            },
        );
        all.push(ends.into_any_element());
        Some((all, around))
    }

    fn told_light(&self, light: &Light, says: String) -> AnyElement {
        div()
            .pl(px(9.))
            .pr(px(8.))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(9.))
            .text_size(px(13.))
            .text_color(theme::faint())
            .child(img(self.ball(light)).size(px(BALL)))
            .child(says)
            .into_any_element()
    }

    /// A small ball lit the same way: one sees at once which side is bright.
    fn ball(&self, light: &Light) -> Arc<RenderImage> {
        let (x, y) = (light.sun.x - light.to.x, light.sun.y - light.to.y);
        // By steps, so that there are never many of them.
        let angle = (y.atan2(x).to_degrees() / 5.).round() as i32;
        let toward = match light.depth {
            Depth::Front => 0.8,
            Depth::Side => 0.12,
            Depth::Back => -0.42_f32,
        };
        let mut balls = self.balls.borrow_mut();
        let ball = balls.entry((angle, light.depth as u8)).or_insert_with(|| {
            let flat = (1. - toward * toward).sqrt();
            let (y, x) = ((angle * 5) as f32).to_radians().sin_cos();
            let from = (x * flat, y * flat, toward);
            let wide = BALL as u32 * 2;
            let half = wide as f32 / 2.;
            let mut pixels = Vec::new();
            for n in 0..wide * wide {
                let u = ((n % wide) as f32 + 0.5 - half) / half;
                let v = ((n / wide) as f32 + 0.5 - half) / half;
                let far = u * u + v * v;
                if far > 1. {
                    pixels.extend([0; 4]);
                    continue;
                }
                let lit = u * from.0 + v * from.1 + (1. - far).sqrt() * from.2;
                let lit = lit.max(0.).powf(0.55);
                let mix = |dark: f32, bright: f32| (dark + (bright - dark) * lit) as u8;
                let edge = ((1. - far.sqrt()) * half + 0.2).min(1.);
                pixels.extend([mix(86., 110.), mix(72., 214.), mix(74., 255.)]);
                pixels.push((255. * edge) as u8);
            }
            ink::picture(wide, wide, pixels)
        });
        ball.clone()
    }

    /// The handles of a light that is picked, or, while it is drawn or turned, what the program will be told.
    pub(super) fn paint_light_help(
        &self,
        light: &Light,
        moves: bool,
        middle: Point<Pixels>,
        k: f32,
        window: &mut Window,
        cx: &mut App,
    ) {
        let at = |x: f32, y: f32| middle + point(px(x * k), px(y * k));
        if !moves {
            for dot in [light.sun, light.to] {
                let place = Bounds {
                    origin: at(dot.x, dot.y) - point(px(6.), px(6.)),
                    size: size(px(12.), px(12.)),
                };
                window.paint_quad(fill(place, gpui::white()).corner_radii(px(6.)));
                let mut edge = outline(place, theme::accent(), BorderStyle::Solid);
                edge.border_widths = px(1.5).into();
                window.paint_quad(edge.corner_radii(px(6.)));
            }
            return;
        }
        let says = read(light);
        let wide = says.chars().map(|c| letter(c, cx)).sum::<f32>() * 14. + 24.;
        let (w, h) = (wide / k, 30. / k);
        let sun = light.sun;
        let half = self.sheet().h / 2. - h / 2. - 6. / k;
        let off = if light.to.y < sun.y { 1. } else { -1. } * (28. + 26. / k);
        // On the other side when there is no room.
        let y = if (sun.y + off).abs() > half {
            sun.y - off
        } else {
            sun.y + off
        };
        let least = w / 2. + 8. / k;
        let x = sun.x.clamp(least, (WIDE - least).max(least));
        let y = y.clamp(-half.max(0.), half.max(0.));
        let place = Bounds {
            origin: at(x, y) - point(px(wide / 2.), px(15.)),
            size: size(px(wide), px(30.)),
        };
        window.paint_quad(fill(place, gpui::rgba(0x1c1c1ee8)).corner_radii(px(15.)));
        let from = place.origin + point(px(12.), px(20.));
        write_in(&says, 14., true, gpui::white(), from, window, cx);
    }

    /// The light that a picture has from an earlier one, as a small sign.
    pub(super) fn paint_sign(
        &self,
        slot: Slot,
        middle: Point<Pixels>,
        k: f32,
        alpha: f32,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some((_, light)) = self.board.lent(slot) else {
            return;
        };
        let high = self.sheet().h;
        let (small, z) = sign(light, k, high);
        for piece in marks::sun(&small, z) {
            paint_piece(piece, middle, k, alpha, window);
        }
        if let Some(note) = marks::label(&small, z, high).filter(|_| z < 1.2) {
            let words = export::words(&note);
            let from = middle + point(px(words.x * k), px(words.base * k));
            write(&words, from, k, window, cx);
        }
    }

    /// The same on a small picture of a shot.
    pub(super) fn small_sign(
        &self,
        shot: usize,
        wide: f32,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let slot = Slot { shot, last: false };
        let there = self.show.marks && shot < self.board.used();
        self.board.lent(slot).filter(|_| there)?;
        let me = cx.entity();
        let sign = painted(
            |_, _, _| (),
            move |at, (), window, cx| {
                let middle = at.origin + point(px(0.), at.size.height / 2.);
                let k = wide / WIDE;
                // It is drawn after the desk has said what is in it, so it is there.
                let mask = gpui::ContentMask { bounds: at };
                window.with_content_mask(Some(mask), |window| {
                    me.update(cx, |desk, cx| {
                        desk.paint_sign(slot, middle, k, 0.85, window, cx);
                    });
                });
            },
        );
        Some(
            sign.absolute()
                .top_0()
                .left_0()
                .size_full()
                .into_any_element(),
        )
    }
}

#[cfg(test)]
impl Desk {
    pub(super) fn light_goes_on(&mut self, cx: &mut Context<Self>) {
        self.edit_light(cx, |light| light.on = true);
    }

    /// Where the sign of the light of an earlier shot is in the window.
    pub(super) fn sign_spot(&self) -> Option<Point<Pixels>> {
        let (light, _) = self.sign_now()?;
        let (v, half) = (self.view, self.sheet().h / 2.);
        let (x, y) = (light.sun.x, light.sun.y + half);
        Some(point(px(v.x + x * v.k), px(v.y + y * v.k)))
    }
}
