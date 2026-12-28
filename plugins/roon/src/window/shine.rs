//! What the person pays for, under YouTube's name, comes with some show each time the panel opens: gold dust flies there from
//! their picture and two lights go around the cover, all of it meets over the name, bursts, and becomes the letters. After that
//! it rests. A light goes over the letters now and then, and under the pointer they burst and come together again.
//!
//! All of it hangs only on how long ago it began, so that nothing is kept from one frame to the next.

use std::f32::consts::{FRAC_PI_2, PI, TAU};
use std::time::Instant;

use gpui::{
    fill, point, App, BoxShadow, Canvas, FontWeight, HighlightStyle, Hsla, PathBuilder, Rgba,
    StyledText,
};

use super::icons::icon;
use super::*;
use crate::tube::Plan;

/// In milliseconds since it began: when all of it meets, when the dust becomes letters, and when it is over.
const MEETS: f32 = 1050.;
const LETTERS: f32 = 2050.;
const OPENS: f32 = 2700.;
/// The same for the light over the letters, and for the letters that burst.
const GLINTS: f32 = 1100.;
const BURSTS: f32 = 1000.;
/// How long it takes the cover's edge to shine under the pointer, or not to any more.
const NEARS: f32 = 220.;
/// A light goes over the letters when it did not for so long.
pub(super) const RESTS: Duration = Duration::from_secs(30);
const DUST: usize = 190;
const SPARKS: usize = 80;
/// So far from the cover's edge the lights go around it. A film is a window of its own, which is over all that is on the cover.
const OUT: f32 = 1.5;

/// The letters as dots, two for a pixel, in the order of [`word`].
const WORDS: &str = include_str!("plans.txt");

type Place = Rc<Cell<Option<Bounds<Pixels>>>>;

/// Where the things are that it goes between. None for what is not there now.
#[derive(Clone, Default)]
pub(super) struct Places {
    pub cover: Place,
    pub face: Place,
    pub plan: Place,
}

/// Hears where it is put.
pub(super) fn mark(place: &Place) -> Canvas<()> {
    let place = place.clone();
    canvas(move |bounds, _, _| place.set(Some(bounds)), |_, _, _, _| ())
        .absolute()
        .top_0()
        .left_0()
        .size_full()
}

#[derive(Default)]
pub(super) struct Shine {
    /// It came, for this source and since the panel opened.
    came: bool,
    opens: Option<Instant>,
    glints: Option<Instant>,
    bursts: Option<Instant>,
    /// Whether the pointer is on the names, and since when.
    near: Option<(bool, Instant)>,
    /// The song that is heard, and when a light last went over the letters.
    song: Option<u64>,
    last: Option<Instant>,
    /// Asks again whether none did for long.
    pub waits: Option<Task<()>>,
    pub places: Places,
}

fn since(begun: Option<Instant>, now: Instant) -> Option<f32> {
    begun.map(|b| now.saturating_duration_since(b).as_secs_f32() * 1000.)
}

impl Shine {
    /// Another frame begins. The places are put anew in every one, those that are there.
    pub fn frame(&mut self) {
        // Names that are not there any more do not say that the pointer left them.
        if self.places.plan.take().is_none() {
            self.near = None;
        }
        self.places.cover.set(None);
        self.places.face.set(None);
    }

    /// It is to come anew.
    pub fn again(&mut self) {
        (self.came, self.opens, self.near) = (false, None, None);
        (self.glints, self.bursts, self.waits) = (None, None, None);
    }

    /// The names are under the cover, where it is to be seen. Whether it begins to come now.
    pub fn stands(&mut self, plan: bool, ready: bool, cx: &App) -> bool {
        if !plan {
            self.again();
        } else if !self.came && ready {
            let now = cx.background_executor().now();
            (self.came, self.last) = (true, Some(now));
            self.opens = (!cx.reduce_motion()).then_some(now);
            return self.opens.is_some();
        }
        false
    }

    /// Whether anything of it still moves. What does not any more is put away.
    pub fn moves(&mut self, now: Instant) -> bool {
        let over = |begun: &mut Instant, long: f32| since(Some(*begun), now) >= Some(long);
        self.opens.take_if(|b| over(b, OPENS));
        self.glints.take_if(|b| over(b, GLINTS));
        self.bursts.take_if(|b| over(b, BURSTS));
        let nears = self
            .near
            .is_some_and(|n| since(Some(n.1), now) < Some(NEARS));
        self.near.take_if(|n| !n.0 && !nears);
        self.opens.is_some() || self.glints.is_some() || self.bursts.is_some() || nears
    }

    /// With another song a light goes over the letters, and when none did for long. Whether it does now.
    pub fn heard(&mut self, song: u64, plays: bool, cx: &App) -> bool {
        let now = cx.background_executor().now();
        let other = self.song.replace(song).is_some_and(|s| s != song);
        let long = self
            .last
            .is_some_and(|l| now.saturating_duration_since(l) >= RESTS);
        let rests = self.came && self.opens.is_none() && self.bursts.is_none();
        let goes = rests && plays && (other || long) && !cx.reduce_motion();
        if goes {
            (self.glints, self.last) = (Some(now), Some(now));
        }
        goes
    }

    /// The pointer comes to the names, or leaves them.
    pub fn pointed(&mut self, on: bool, cx: &App) {
        let now = cx.background_executor().now();
        if cx.reduce_motion() {
            return;
        }
        if on || self.near.is_some() {
            self.near = Some((on, now));
        }
        // What is on its way is not cut short.
        if on && self.came && self.opens.is_none() && self.bursts.is_none() {
            (self.bursts, self.glints, self.last) = (Some(now), None, Some(now));
        }
    }

    /// How much of the cover's edge shines for the pointer.
    fn nearness(&self, now: Instant) -> f32 {
        let part = |begun| (since(Some(begun), now).unwrap_or(0.) / NEARS).min(1.);
        match self.near {
            Some((true, begun)) => part(begun),
            Some((false, begun)) => 1. - part(begun),
            None => 0.,
        }
    }

    /// The two lines. Until all of it met there is one, as for those who pay for nothing.
    pub fn names(
        &self,
        of: (&'static str, &'static str),
        plan: Plan,
        color: Hsla,
        cx: &App,
    ) -> gpui::Div {
        let now = cx.background_executor().now();
        let opens = since(self.opens, now);
        let glints = since(self.glints, now);
        let burst = since(self.bursts, now).map_or(0., spread);
        let t = opens.unwrap_or(if self.came { OPENS } else { 0. });
        let met = t - MEETS;
        let hot = |t: f32, from: f32, long: f32| match met < 0. || opens.is_none() {
            true => 0.,
            false => 1. - ((t - from) / long).clamp(0., 1.),
        };
        let gold = theme::glint();
        // From where they met to both sides.
        let name = letters(of.1, |place| {
            let far = (place - 0.3).abs() * 160.;
            lit(color, gold, hot(met, far + 280., 620.).max(burst))
        });
        let light = letters(plan.name(), |place| {
            let goes = glints.map_or(0., |g| glow(place, g / GLINTS));
            lit(
                color,
                gold,
                hot(t, LETTERS + 150. + place * 260., 380.).max(goes),
            )
        });
        let comes = back(met / 430.);
        let shows = ((t - LETTERS) / 380.).clamp(0., 1.) * (1. - (burst * 1.6).min(1.));
        let pulse = lit(color, gold, hot(met, 250., 600.));
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(icon(of.0, 18., pulse))
            .child(
                // A little higher than the row: there is room over and under it, and nothing else moves.
                div()
                    .flex()
                    .flex_col()
                    .text_color(color)
                    .child(
                        div()
                            .relative()
                            .top(px(between(6.5, 0., comes)))
                            .text_size(px(between(17., 16., comes.min(1.))))
                            .line_height(px(18.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(name),
                    )
                    .child(
                        div()
                            .flex()
                            .text_size(px(11.))
                            .line_height(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(
                                div()
                                    .debug_selector(|| "plan".into())
                                    .relative()
                                    .child(mark(&self.places.plan))
                                    .child(div().opacity(0.8 * shows).child(light)),
                            ),
                    ),
            )
    }

    /// All that flies and shines, over the whole panel. Nothing of it is there while it rests.
    pub fn over(&self, plan: Plan, cx: &App) -> Option<Canvas<()>> {
        let now = cx.background_executor().now();
        let (opens, glints) = (since(self.opens, now), since(self.glints, now));
        let (bursts, near) = (since(self.bursts, now), self.nearness(now));
        if opens.is_none() && glints.is_none() && bursts.is_none() && near <= 0. {
            return None;
        }
        let places = self.places.clone();
        let paint = move |_, (), window: &mut Window, _: &mut App| {
            let (Some(cover), Some(name)) = (places.cover.get(), places.plan.get()) else {
                return;
            };
            let scene = Scene::new(cover, name, places.face.get(), plan);
            if let Some(t) = opens {
                scene.opens(t, window);
            }
            if let Some(t) = glints {
                scene.star(t / GLINTS, window);
            }
            if let Some(t) = bursts {
                scene.bursts(spread(t), window);
            }
            if near > 0. {
                scene.edge(window.mouse_position(), near, window);
            }
        };
        let over = canvas(|_, _, _| (), paint);
        Some(over.absolute().top_0().left_0().size_full())
    }
}

/// How far apart the letters are, so long after they burst: at once, and slowly together again.
fn spread(t: f32) -> f32 {
    let u = (t / BURSTS).clamp(0., 1.);
    let q = u / 0.17;
    0.9 * q * (1. - q).exp() * (1. - u)
}

/// How bright it is at a place, from 0 on the left to 1, when so much of the light's way is gone.
fn glow(place: f32, gone: f32) -> f32 {
    let middle = between(-0.25, 1.3, gone.clamp(0., 1.));
    1. - ((place - middle).abs() / 0.24).min(1.)
}

/// To its place, a little beyond it, and back.
fn back(t: f32) -> f32 {
    let t = t.clamp(0., 1.) - 1.;
    1. + 2.9 * t.powi(3) + 1.9 * t.powi(2)
}

/// Slow at both ends.
fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    match t < 0.5 {
        true => 4. * t.powi(3),
        false => 1. - (2. - 2. * t).powi(3) / 2.,
    }
}

/// Any number from 0 to 1, and always the same for this one.
fn chance(n: usize) -> f32 {
    let wild = (n as f32 * 127.1 + 11.7).sin() * 43_758.547;
    wild - wild.floor()
}

/// The colour with so much of the light on it.
fn lit(color: Hsla, light: Hsla, part: f32) -> Hsla {
    if part <= 0. {
        return color;
    }
    let (from, to) = (Rgba::from(color), Rgba::from(light));
    let mix = |from, to| between(from, to, part.min(1.));
    let (r, g) = (mix(from.r, to.r), mix(from.g, to.g));
    let (b, a) = (mix(from.b, to.b), from.a);
    Rgba { r, g, b, a }.into()
}

/// Every letter in the colour of its place, from 0 on the left to 1.
fn letters(words: &'static str, color: impl Fn(f32) -> Hsla) -> StyledText {
    let count = words.len() as f32;
    let letters = words.char_indices().map(|(n, letter)| {
        let style = HighlightStyle {
            color: Some(color((n as f32 + 0.5) / count)),
            ..HighlightStyle::default()
        };
        (n..n + letter.len_utf8(), style)
    });
    StyledText::new(words).with_highlights(letters)
}

/// The dots that the plan's name is made of, from 0 to 1 across and in pixels from the top.
fn word(plan: Plan) -> Vec<(f32, f32)> {
    let nth = match plan {
        Plan::Premium => 0,
        Plan::Lite => 1,
        Plan::Music => 2,
    };
    let rows = WORDS.split("\n\n").nth(nth).unwrap_or_default().lines();
    let dots = rows.enumerate().flat_map(|(y, row)| {
        let wide = row.len() as f32;
        let dots = row.bytes().enumerate().filter(|d| d.1 == b'#');
        dots.map(move |(x, _)| ((x as f32 + 0.5) / wide, y as f32 / 2.))
    });
    dots.collect()
}

type At = (f32, f32);

fn mixed(from: At, to: At, t: f32) -> At {
    (between(from.0, to.0, t), between(from.1, to.1, t))
}

/// On the way from one place to another, bent to a third.
fn bent(from: At, by: At, to: At, t: f32) -> At {
    mixed(mixed(from, by, t), mixed(by, to, t), t)
}

fn at((x, y): At) -> Point<Pixels> {
    point(px(x), px(y))
}

fn dot((x, y): At, radius: f32, color: Hsla, window: &mut Window) {
    if color.a > 0.01 && radius > 0. {
        let whole = Bounds::new(
            at((x - radius, y - radius)),
            size(px(radius * 2.), px(radius * 2.)),
        );
        window.paint_quad(fill(whole, color).corner_radii(px(radius)));
    }
}

fn halo((x, y): At, radius: f32, color: Hsla, window: &mut Window) {
    if color.a > 0.01 {
        let core = radius * 0.3;
        let whole = Bounds::new(at((x - core, y - core)), size(px(core * 2.), px(core * 2.)));
        let soft = BoxShadow {
            color,
            offset: point(px(0.), px(0.)),
            blur_radius: px(radius * 0.3),
            spread_radius: px(0.),
            inset: false,
        };
        window.paint_drop_shadows(whole, px(core).into(), &[soft]);
    }
}

/// Lines of one colour, all at once.
fn lines(of: impl Iterator<Item = Vec<At>>, wide: f32, color: Hsla, window: &mut Window) {
    let mut path = PathBuilder::stroke(px(wide));
    let mut any = false;
    for line in of.filter(|l| l.len() > 1) {
        path.move_to(at(line[0]));
        line[1..].iter().for_each(|p| path.line_to(at(*p)));
        any = true;
    }
    if let Some(path) = path.build().ok().filter(|_| any && color.a > 0.01) {
        window.paint_path(path, color);
    }
}

/// Where all of it is, and in which colours.
struct Scene {
    /// Left, top, width and height of the way around the cover, and how round its corners are.
    around: (At, At, f32),
    /// Where all of it meets: on the cover's edge, over the name.
    meets: At,
    face: Option<At>,
    /// Left, top and width of the plan's name.
    name: (At, f32),
    dots: Vec<(f32, f32)>,
    gold: Hsla,
    hot: Hsla,
}

impl Scene {
    fn new(
        cover: Bounds<Pixels>,
        name: Bounds<Pixels>,
        face: Option<Bounds<Pixels>>,
        plan: Plan,
    ) -> Scene {
        let of = |p: Point<Pixels>| (f32::from(p.x), f32::from(p.y));
        let (left, top) = of(cover.origin);
        let (wide, high) = (f32::from(cover.size.width), f32::from(cover.size.height));
        let (origin, across) = (of(name.origin), f32::from(name.size.width));
        Scene {
            around: (
                (left - OUT, top - OUT),
                (wide + 2. * OUT, high + 2. * OUT),
                12. + OUT,
            ),
            meets: (origin.0 + 22., top + high + OUT),
            face: face.map(|f| of(f.center())),
            name: (origin, across),
            dots: word(plan),
            gold: theme::glint(),
            hot: theme::spark(),
        }
    }

    /// All the way around, in pixels.
    fn length(&self) -> f32 {
        let (_, (wide, high), round) = self.around;
        2. * (wide + high) - 8. * round + TAU * round
    }

    /// The place on the cover's edge so many pixels from the middle of its top, to the right.
    fn rim(&self, along: f32) -> At {
        let ((left, top), (wide, high), round) = self.around;
        let (flat, tall, turn) = (wide - 2. * round, high - 2. * round, FRAC_PI_2 * round);
        let mut left_over = (along + flat / 2.).rem_euclid(self.length());
        let (right, below) = (left + wide, top + high);
        let corners = [
            (
                (left + round, top),
                (1., 0.),
                flat,
                (right - round, top + round),
            ),
            (
                (right, top + round),
                (0., 1.),
                tall,
                (right - round, below - round),
            ),
            (
                (right - round, below),
                (-1., 0.),
                flat,
                (left + round, below - round),
            ),
            (
                (left, below - round),
                (0., -1.),
                tall,
                (left + round, top + round),
            ),
        ];
        for (n, (from, (x, y), long, middle)) in corners.into_iter().enumerate() {
            if left_over <= long {
                return (from.0 + x * left_over, from.1 + y * left_over);
            }
            left_over -= long;
            if left_over <= turn {
                let angle = (n as f32 - 1.) * FRAC_PI_2 + left_over / round;
                return (
                    middle.0 + angle.cos() * round,
                    middle.1 + angle.sin() * round,
                );
            }
            left_over -= turn;
        }
        (left + wide / 2., top)
    }

    /// The place of a dot of the plan's name.
    fn letter(&self, n: usize) -> (At, f32) {
        let few = self.dots.len().max(1);
        let nth = ((n as f32 + chance(n)) / DUST as f32 * few as f32) as usize;
        let (x, y) = self.dots.get(nth.min(few - 1)).copied().unwrap_or_default();
        let ((left, top), wide) = self.name;
        ((left + x * wide, top + 2.5 + y), x)
    }

    fn opens(&self, t: f32, window: &mut Window) {
        let met = t - MEETS;
        if let Some(face) = self.face {
            let part = (t / 200.).min(1.) * (1. - ((t - 520.) / 500.).clamp(0., 1.));
            halo(face, 50., self.gold.opacity(0.9 * part), window);
            let ring = 15. + 5. * eased(t / 420.);
            let ring = (0..=48).map(|n| {
                let angle = n as f32 / 48. * TAU;
                (face.0 + angle.cos() * ring, face.1 + angle.sin() * ring)
            });
            lines(
                [ring.collect()].into_iter(),
                1.6,
                self.gold.opacity(part),
                window,
            );
        }
        self.lights(t, window);
        if met > 0. {
            self.hit(met, window);
        }
        if t < LETTERS + 400. {
            self.dust(t, window);
        }
        let soft = ((t - 1950.) / 750.).clamp(0., 1.);
        let ((left, top), wide) = self.name;
        let middle = (left + wide / 2., top + 4.);
        halo(
            middle,
            60.,
            self.gold.opacity(0.4 * (PI * soft).sin()),
            window,
        );
    }

    /// Two of them go around the cover, one to each side, and meet.
    fn lights(&self, t: f32, window: &mut Window) {
        const PARTS: usize = 14;
        let fades = 1. - ((t - MEETS) / 260.).clamp(0., 1.);
        if fades <= 0. {
            return;
        }
        let ((left, _), (wide, high), _) = self.around;
        let right = wide / 2. + high + (left + wide - self.meets.0) - 4. * self.around.2
            + PI * self.around.2;
        let (gone, tail) = (
            smooth(t / MEETS),
            60. + 420. * (PI * (t / MEETS).min(1.)).sin(),
        );
        for (way, whole) in [(1., right), (-1., self.length() - right)] {
            let head = gone * whole;
            for n in 0..PARTS {
                let part = |n: usize| head - tail * (1. - n as f32 / PARTS as f32);
                let (from, to) = (part(n).max(0.), part(n + 1).max(0.));
                if to - from < 0.5 {
                    continue;
                }
                let steps = ((to - from) / 5.).ceil() as usize;
                let place = |s: usize| self.rim(way * between(from, to, s as f32 / steps as f32));
                let near = (n as f32 + 1.) / PARTS as f32;
                let color = lit(self.gold, self.hot, near.powi(3));
                let line = (0..=steps).map(place).collect();
                let color = color.opacity(near * near * fades);
                lines([line].into_iter(), 0.8 + 1.7 * near, color, window);
            }
            if t < MEETS {
                let head = self.rim(way * head);
                halo(head, 30., self.gold.opacity(0.95), window);
                halo(head, 10., self.hot, window);
                dot(head, 1.8, gpui::white(), window);
            }
        }
    }

    /// They met: a flash, a ring and sparks.
    fn hit(&self, met: f32, window: &mut Window) {
        let (x, y) = self.meets;
        let fades = |long: f32| 1. - (met / long).min(1.);
        let wide = between(24., 120., eased(met / 500.));
        halo(
            (x, y + 10.),
            wide,
            self.gold.opacity(0.8 * fades(650.)),
            window,
        );
        halo((x, y), 34., self.hot.opacity(fades(240.)), window);
        let ring = eased(met / 520.);
        let (across, down) = (between(6., 96., ring), between(3., 34., ring));
        let ring = (0..=64).map(|n| {
            let angle = n as f32 / 64. * TAU;
            (x + angle.cos() * across, y + 14. + angle.sin() * down)
        });
        let color = self.gold.opacity(0.75 * fades(520.).powi(2));
        lines(
            [ring.collect()].into_iter(),
            0.3 + 1.5 * fades(520.),
            color,
            window,
        );
        for n in 0..SPARKS {
            let part = met / (600. + 700. * chance(n + 99));
            if part >= 1. {
                continue;
            }
            let (angle, seconds) = (PI * (1.02 + 0.96 * chance(n)), met / 1000.);
            let fast = 70. + 260. * chance(n + 50).powf(1.5);
            let x = x + angle.cos() * fast * seconds * 1.25 * (1. - 0.3 * part);
            let y = y + angle.sin() * fast * seconds * 0.62 + 165. * seconds * seconds;
            let twinkles = 0.6 + 0.4 * (met / 38. + n as f32 * 2.).sin();
            let color = lit(self.hot, self.gold, part).opacity((1. - part) * twinkles);
            let round = (0.7 + 1.1 * chance(n + 7)) * (1. - 0.6 * part);
            dot((x, y), round, color, window);
        }
    }

    /// From the person's picture to where all of it meets, apart, and to the letters.
    fn dust(&self, t: f32, window: &mut Window) {
        let met = t - MEETS;
        let fades = 1. - ((t - LETTERS) / 380.).clamp(0., 1.);
        let mut tails = Vec::new();
        for n in 0..DUST {
            let angle = chance(n + 300) * TAU;
            let color = lit(self.hot, self.gold, 0.35 + 0.65 * chance(n + 3));
            if met < 0. {
                let part = (t - 50. - 250. * chance(n)) / 750.;
                let Some(face) = self.face.filter(|_| (0. ..1.).contains(&part)) else {
                    continue;
                };
                let from = (face.0 + angle.cos() * 14., face.1 + angle.sin() * 14.);
                let high = if n % 3 == 0 { 0.1 } else { 0.95 };
                let by = mixed(face, self.meets, 0.45);
                let by = (
                    by.0 + (chance(n + 9) - 0.5) * 240.,
                    between(face.1, self.meets.1, high) + (chance(n + 77) - 0.5) * 150.,
                );
                let place = |part: f32| bent(from, by, self.meets, part.max(0.).powf(1.5));
                tails.push(vec![place(part - 0.05), place(part)]);
                dot(place(part), 1.2, color.opacity(0.4 + 0.6 * part), window);
            } else {
                let (letter, across) = self.letter(n);
                let far = (26. + 100. * chance(n + 5).powf(1.3)) * eased(met / 330.);
                let (x, y) = self.meets;
                let apart = (
                    x + angle.cos() * far * 1.25,
                    y + 18. + angle.sin() * far * 0.42,
                );
                let part = |late: f32| smooth((met - 250. - late - across * 170.) / 560.);
                let (now, before) = (part(0.), part(40.));
                if (0.03..0.97).contains(&now) {
                    tails.push(vec![
                        mixed(apart, letter, before),
                        mixed(apart, letter, now),
                    ]);
                }
                let round = between(1.3, 0.62, now);
                dot(
                    mixed(apart, letter, now),
                    round,
                    color.opacity(fades),
                    window,
                );
            }
        }
        lines(tails.into_iter(), 1.1, self.gold.opacity(0.5), window);
    }

    /// The letters are so far apart.
    fn bursts(&self, apart: f32, window: &mut Window) {
        let seen = (apart * 3.).min(1.);
        for n in 0..DUST {
            let ((x, y), _) = self.letter(n);
            let angle = chance(n + 300) * TAU;
            let x = x + angle.cos() * apart * (16. + 52. * chance(n + 5));
            let y = y + angle.sin() * apart * (8. + 20. * chance(n + 6)) - apart * 4.;
            let color = lit(self.hot, self.gold, 0.35 + 0.65 * chance(n + 3));
            dot((x, y), 0.85, color.opacity(seen), window);
        }
    }

    /// After the last letter, where the light over them ends.
    fn star(&self, gone: f32, window: &mut Window) {
        let part = (PI * ((gone - 0.45) / 0.55).clamp(0., 1.)).sin();
        let ((left, top), wide) = self.name;
        let (x, y) = (left + wide + 4., top + 3.);
        halo((x, y), 12., self.gold.opacity(0.6 * part), window);
        let mut star = PathBuilder::fill();
        for n in 0..8 {
            let far = 4.8 * part * if n % 2 == 0 { 1. } else { 0.2 };
            let angle = n as f32 * PI / 4. - FRAC_PI_2;
            let place = at((x + angle.cos() * far, y + angle.sin() * far));
            match n {
                0 => star.move_to(place),
                _ => star.line_to(place),
            }
        }
        star.close();
        if let Some(star) = star.build().ok().filter(|_| part > 0.05) {
            window.paint_path(star, self.gold);
        }
    }

    /// The cover's edge shines where it is near the pointer.
    fn edge(&self, pointer: Point<Pixels>, much: f32, window: &mut Window) {
        const STEP: f32 = 12.;
        let (x, y) = (f32::from(pointer.x), f32::from(pointer.y));
        for n in 0..(self.length() / STEP) as usize {
            let along = n as f32 * STEP;
            let (from, to) = (self.rim(along), self.rim(along + STEP / 2.));
            let far = (to.0 - x).hypot(to.1 - y) / 125.;
            let bright = much * (-far * far).exp();
            if bright > 0.02 {
                let color = lit(self.gold, self.hot, bright * 0.4).opacity(bright);
                let line = vec![from, to, self.rim(along + STEP)];
                lines([line].into_iter(), 0.6 + 1.6 * bright, color, window);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene(plan: Plan) -> Scene {
        let of = |x, y, w, h| Bounds::new(at((x, y)), size(px(w), px(h)));
        let (cover, name) = (of(28., 20., 560., 315.), of(104., 363., 70., 13.));
        Scene::new(cover, name, Some(of(894., 14., 26., 26.)), plan)
    }

    #[test]
    fn the_way_around_the_cover_is_whole() {
        let scene = scene(Plan::Lite);
        let all = scene.length();
        for n in 0..=all as usize {
            let (one, next) = (scene.rim(n as f32), scene.rim(n as f32 + 1.));
            let far = (one.0 - next.0).hypot(one.1 - next.1);
            assert!((0.9..1.01).contains(&far), "{n}: {one:?} {next:?}");
        }
        let (top, again) = (scene.rim(0.), scene.rim(all));
        assert!((top.0 - 308.).abs() < 0.1 && (top.1 - 18.5).abs() < 0.1);
        assert!((top.0 - again.0).abs() < 0.1);
    }

    #[test]
    fn the_dust_becomes_the_letters_of_every_plan() {
        for plan in [Plan::Premium, Plan::Lite, Plan::Music] {
            let scene = scene(plan);
            assert!(scene.dots.len() > DUST, "{plan:?}");
            let xs: Vec<f32> = (0..DUST).map(|n| scene.letter(n).0 .0).collect();
            assert!(xs.iter().all(|x| (104. ..=174.).contains(x)));
            assert!(xs.iter().any(|x| *x < 110.) && xs.iter().any(|x| *x > 168.));
        }
    }

    #[test]
    fn letters_that_burst_are_whole_again() {
        assert_eq!((spread(0.), spread(BURSTS)), (0., 0.));
        assert!(spread(BURSTS * 0.17) > 0.7);
        assert_eq!((glow(0.5, 0.), glow(0.5, 1.)), (0., 0.));
        assert!((back(1.) - 1.).abs() < 0.001 && back(0.).abs() < 0.001);
    }

    #[gpui::test]
    fn it_comes_once_and_then_a_light_goes_now_and_then(cx: &mut gpui::TestAppContext) {
        let mut shine = Shine::default();
        let now = |shine: &mut Shine, cx: &mut gpui::TestAppContext, after: Duration| {
            cx.executor().advance_clock(after);
            let now = cx.executor().now();
            shine.moves(now)
        };
        cx.update(|cx| shine.stands(true, false, cx));
        assert!(!shine.came, "the cover is on its way");
        cx.update(|cx| shine.stands(true, true, cx));
        assert!(shine.opens.is_some());
        cx.update(|cx| shine.pointed(true, cx));
        assert!(shine.bursts.is_none(), "it is not cut short");
        assert!(!cx.update(|cx| shine.heard(1, true, cx)));
        assert!(!now(&mut shine, cx, Duration::from_secs(3)));
        cx.update(|cx| shine.stands(true, true, cx));
        assert!(shine.opens.is_none(), "it came already");
        assert!(!cx.update(|cx| shine.heard(1, true, cx)));
        assert!(cx.update(|cx| shine.heard(2, true, cx)), "another song");
        now(&mut shine, cx, RESTS);
        assert!(!cx.update(|cx| shine.heard(2, false, cx)), "nothing plays");
        assert!(cx.update(|cx| shine.heard(2, true, cx)));
        assert!(!now(&mut shine, cx, Duration::from_secs(2)));
        cx.update(|cx| shine.pointed(true, cx));
        assert!(shine.bursts.is_some());
        let far = |shine: &Shine, cx: &mut gpui::TestAppContext| {
            cx.executor().advance_clock(Duration::from_secs(1));
            shine.nearness(cx.executor().now())
        };
        assert_eq!(far(&shine, cx), 1.);
        shine.again();
        assert_eq!(far(&shine, cx), 0., "it is not known to be there any more");
        cx.update(|cx| shine.pointed(false, cx));
        assert_eq!(shine.nearness(cx.executor().now()), 0., "nothing goes out");
        cx.update(|cx| shine.pointed(true, cx));
        shine.places.plan.set(Some(Bounds::default()));
        shine.frame();
        assert_eq!(far(&shine, cx), 1.);
        shine.frame();
        assert_eq!(far(&shine, cx), 0., "the names were not there");
        cx.update(|cx| {
            cx.set_reduce_motion(true);
            shine.stands(true, true, cx);
            shine.pointed(true, cx);
        });
        assert!(shine.came && shine.opens.is_none() && shine.bursts.is_none());
        assert!(!cx.update(|cx| shine.heard(3, true, cx)));
    }
}
