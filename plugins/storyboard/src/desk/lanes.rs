//! The sounds in the row: their waves under the shots, and the blocks that are put where they belong.

use gpui::{
    canvas, fill, AnyElement, BoxShadow, CursorStyle, FontWeight, Hsla, MouseButton,
    MouseDownEvent, ScrollEvent,
};

use super::bars::icon;
use super::frame::ROW;
use super::row::{place, told, Seg};
use super::sounds::For;
use super::*;
use crate::board::{seconds, Place};
use crate::cues::{self, Span};
use crate::film;
use crate::mix;
use crate::noise;
use crate::sound::{Till, Wave, BARS};
use crate::theme;

/// Where they begin, below the names of the shots.
const TOP: f32 = 104.;
/// How high the wave of what is said is, and those of the noises and of the music.
const WAVES: (f32, f32) = (22., 16.);
/// How high a row of blocks is, and when there are many.
const HIGH: (f32, f32) = (28., 24.);
/// The pads below them.
const PADS: f32 = 52.;
/// From one bar of a wave to the next.
const BAR: f32 = 3.;
/// No block is narrower.
const LEAST: f32 = 14.;
/// How far a block goes before it is dragged, and how near it is pulled to the end of a shot, in pixels.
const HEAVY: f32 = 6.;
const NEAR: f32 = 8.;
/// How long a pad shows that it was pressed.
pub(super) const HIT: Duration = Duration::from_millis(160);

const NOISE: u32 = 0x2f9e7a;
const MUSIC: u32 = 0x7b8fd6;

/// What of a block is held.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    All,
    /// Its end.
    End,
    /// Where the music comes in.
    Start,
}

/// A block that is held.
pub(super) struct Grab {
    pub place: Place,
    part: Part,
    /// As it was, and where it was in the row.
    was: Span,
    ends: (f32, f32),
    from: Point<Pixels>,
    scroll: f32,
    /// It has moved.
    goes: bool,
    /// Where the film was, and how many rows there were.
    second: f32,
    rows: usize,
    says: String,
}

/// The volume of a sound, which is dragged.
pub(super) struct Louder {
    pub place: Place,
    pub at: Bounds<Pixels>,
}

fn color(place: Place) -> Hsla {
    match place {
        Place::Line(_) => theme::text(),
        Place::Noise(..) => gpui::rgb(NOISE).into(),
        Place::Music => gpui::rgb(MUSIC).into(),
    }
}

/// A sound as it is the first time, and when it begins again.
type Waves = (Arc<Wave>, Arc<Wave>);

fn waves(span: &Span) -> Waves {
    let sound = &span.cue.sound;
    let ring = span.rings.then(|| sound.ring());
    (sound.wave(), ring.unwrap_or_default())
}

/// How loud a sound is between two seconds of the film, from 0 to 1.
fn loud(span: &Span, (wave, ring): &Waves, from: f32, to: f32) -> f32 {
    let (bars, again) = (wave.bars(), ring.bars());
    if bars.is_empty() || span.rings && again.is_empty() {
        return 0.;
    }
    let first = (span.within(from).max(0.) * BARS) as usize;
    let last = (span.within(to).max(0.) * BARS) as usize;
    let one = |n: usize| match span.rings {
        true if n >= again.len() => again[n % again.len()],
        _ => bars.get(n).copied().unwrap_or(0.),
    };
    (first..=last).map(one).fold(0., f32::max)
}

/// Where the end of something is: at the end of a shot it is there, and not where the next one begins.
fn end_place(segs: &[Seg], second: f32) -> f32 {
    let tenth = second * 10.;
    let is = |s: &&Seg| s.long > 0 && tenth <= (s.from + s.long) as f32 + 0.01;
    match segs.iter().find(is) {
        Some(seg) => seg.x + seg.w * ((tenth - seg.from as f32) / seg.long as f32).clamp(0., 1.),
        None => place(segs, second),
    }
}

/// 「1 分 20 秒」
pub(super) fn minutes(long: f32) -> String {
    if long < 60. {
        trf!("{} 秒", "{} sec", seconds((long * 10.).round() as u32))
    } else {
        let whole = long.round() as u32;
        trf!("{} 分 {} 秒", "{} min {} sec", whole / 60, whole % 60)
    }
}

/// A piece of the window that is filled, from the corner of the lanes.
type Piece = (f32, f32, f32, f32, Hsla);

fn paint(pieces: Vec<Piece>) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |at, (), window, _| {
            for (x, y, w, h, color) in pieces {
                let at = Bounds {
                    origin: at.origin + point(px(x), px(y)),
                    size: gpui::size(px(w), px(h)),
                };
                window.paint_quad(fill(at, color));
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// Keep whole shots so the bars still start at the same point in each shot.
fn wave_segs(segs: &[Seg], scroll: f32, room: f32) -> &[Seg] {
    let first = segs.partition_point(|s| s.x + s.w - scroll < -BAR);
    let rest = &segs[first..];
    &rest[..rest.partition_point(|s| s.x - scroll <= room)]
}

/// How high the lanes are: what is said, the noises and the music.
struct Lanes([f32; 3]);

impl Lanes {
    fn waves(board: &Board) -> Self {
        // Even a muted cue makes its shot nonblank. Music alone needs a film to play over.
        let lines = board.shots.iter().any(|s| s.line.is_some());
        let noises = board.shots.iter().any(|s| !s.noises.is_empty());
        let music = board.music.is_some() && board.used() > 0;
        Self([
            if lines { WAVES.0 } else { 0. },
            if noises { WAVES.1 } else { 0. },
            if music { WAVES.1 } else { 0. },
        ])
    }

    fn sum(&self) -> f32 {
        self.0.iter().sum()
    }

    fn top(&self, n: usize) -> f32 {
        TOP + self.0[..n].iter().sum::<f32>()
    }
}

impl Desk {
    fn lanes(&self, spans: &[Span]) -> Lanes {
        if !self.sounds.mixes {
            return Lanes::waves(&self.board);
        }
        let lines = spans.iter().any(|s| matches!(s.place, Place::Line(_)));
        let rows = cues::rows(spans);
        let rows = self.sounds.grab.as_ref().map_or(rows, |g| g.rows).max(1);
        let high = self.block_high(rows);
        Lanes([if lines { high } else { 0. }, high * rows as f32, high])
    }

    fn block_high(&self, rows: usize) -> f32 {
        let low = f32::from(self.bounds.size.height) < 700.;
        if rows > 2 || rows > 1 && low {
            HIGH.1
        } else {
            HIGH.0
        }
    }

    pub(super) fn row_high(&self) -> f32 {
        if self.sounds.mixes {
            ROW + self.lanes(&self.spans()).sum() + PADS
        } else {
            ROW + Lanes::waves(&self.board).sum()
        }
    }

    /// Where the blocks end, in the row.
    pub(super) fn lanes_end(&self) -> f32 {
        TOP + self.lanes(&self.spans()).sum()
    }

    /// What is in the row below the shots.
    pub(super) fn sound_lanes(&mut self, segs: &[Seg], cx: &mut Context<Self>) -> Vec<AnyElement> {
        if self.sounds.mixes {
            return self.blocks(segs, cx);
        }
        let spans = self.spans();
        if spans.is_empty() {
            return Vec::new();
        }
        let lanes = self.lanes(&spans);
        let room = self.frame().row().w;
        let scroll = self.player.scroll;
        let visible = wave_segs(segs, scroll, room);
        let said = mix::said(&spans);
        let mut pieces = Vec::new();
        let mut signs = Vec::new();
        for span in &spans {
            let waves = waves(span);
            let lane = match span.place {
                Place::Line(_) => 0,
                Place::Noise(..) => 1,
                Place::Music => 2,
            };
            let color = color(span.place).opacity(if span.cue.off { 0.35 } else { 1. });
            let (top, high) = (lanes.top(lane) - TOP + 1., lanes.0[lane] - 2.);
            for seg in visible.iter().filter(|s| s.long > 0) {
                // What is said longer than its shot is not seen under the next one, but the shot says so.
                if matches!(span.place, Place::Line(shot) if shot != seg.shot) {
                    continue;
                }
                let second = |x: f32| (seg.from as f32 + x / seg.w * seg.long as f32) / 10.;
                let mut x = 0.;
                while x < seg.w - 1. {
                    let (from, to) = (second(x), second(x + BAR));
                    let at = seg.x + x - scroll;
                    x += BAR;
                    if to <= span.from || from >= span.to || at < -BAR || at > room {
                        continue;
                    }
                    let mut part = loud(span, &waves, from, to);
                    if span.cue.ducks {
                        part *= mix::ducked(&said, from);
                    }
                    let tall = (part * high).max(1.5);
                    pieces.push((at, top + (high - tall) / 2., 2., tall, color));
                }
            }
            if let Place::Line(shot) = span.place {
                // The full row has one segment per shot, including blanks.
                let seg = segs.get(shot);
                if let (Some(over), Some(seg)) = (cues::over(&self.board, shot), seg) {
                    let badge = badge(over).absolute().top(px(TOP + 2.));
                    let left = seg.x + seg.w - scroll - 38.;
                    signs.push(badge.left(px(left)).into_any_element());
                }
            }
        }
        let waves = div()
            .id("waves")
            .absolute()
            .left_0()
            .top(px(TOP))
            .w_full()
            .h(px(lanes.sum()))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|desk, _, window, cx| {
                    window.focus(&desk.focus, cx);
                    desk.begin_mix(cx);
                }),
            )
            .child(paint(pieces));
        let mut all = vec![waves.into_any_element()];
        all.extend(signs);
        all
    }

    /// The name of a sound, as it is written on its block.
    pub(super) fn called(&self, place: Place) -> String {
        match place {
            Place::Line(shot) => trf!(
                "第 {} 格的对白",
                "Dialogue for Shot {}",
                self.board.number(shot)
            ),
            _ => {
                let cue = self.board.cue(place);
                cue.map(|c| c.sound.called().to_string())
                    .unwrap_or_default()
            }
        }
    }

    /// Where a block is, from the corner of the row.
    fn block_place(&self, span: &Span, segs: &[Seg], lanes: &Lanes) -> Bounds<Pixels> {
        let high = lanes.0[2];
        let rows = (lanes.0[1] / high).round().max(1.) as usize;
        let top = match span.place {
            Place::Line(_) => lanes.top(0),
            Place::Noise(..) => lanes.top(1) + span.row.min(rows - 1) as f32 * high,
            Place::Music => lanes.top(2),
        };
        let (from, to) = (place(segs, span.from), end_place(segs, span.to));
        Bounds {
            origin: point(px(from - self.player.scroll), px(top + 2.)),
            size: gpui::size(px((to - from).max(LEAST)), px(high - 4.)),
        }
    }

    fn blocks(&mut self, segs: &[Seg], cx: &mut Context<Self>) -> Vec<AnyElement> {
        let spans = self.spans();
        let lanes = self.lanes(&spans);
        let room = self.frame().row().w;
        let said = mix::said(&spans);
        let ground = div()
            .id("lanes")
            .absolute()
            .left_0()
            .top(px(TOP))
            .w_full()
            .h(px(lanes.sum()))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|desk, event: &MouseDownEvent, window, cx| {
                    window.focus(&desk.focus, cx);
                    desk.take_place(event.position, cx);
                }),
            );
        let mut all = vec![ground.into_any_element()];
        let mut says = None;
        // Over all others, for they may be in the same place.
        let mut top_most = None;
        for span in &spans {
            let at = self.block_place(span, segs, &lanes);
            let (left, top) = (f32::from(at.origin.x), f32::from(at.origin.y) - 2.);
            let wide = f32::from(at.size.width);
            let held = self.sounds.grab.as_ref();
            let held = held.filter(|g| g.goes && g.place == span.place);
            if let Some(held) = held {
                says = Some((held.says.clone(), held.part, left, left + wide, top));
            }
            if left + wide > 0. && left < room {
                let chosen = held.is_some() || self.card == Some(Card::Sound(span.place));
                let block = self.block(span, segs, at, chosen, &said, cx);
                match chosen {
                    true => top_most = Some(block),
                    false => all.push(block),
                }
            }
        }
        all.extend(top_most);
        if cues::rows(&spans) == 0 {
            let hint = div()
                .absolute()
                .left(px(12.))
                .top(px(lanes.top(1)))
                .h(px(lanes.0[2]))
                .flex()
                .items_center()
                .text_size(px(12.))
                .text_color(theme::pale())
                .whitespace_nowrap()
                .child(tr!(
                    "播到该响的那一刻，按一下下面的声音",
                    "Play to the moment it should sound, then press a sound below"
                ));
            all.push(hint.into_any_element());
        }
        if self.board.music.is_none() {
            let add = self
                .button("music", cx, |desk, _, _, cx| desk.ask_sound(For::Music, cx))
                .absolute()
                .left(px(12.))
                .top(px(lanes.top(2) + 2.))
                .h(px(lanes.0[2] - 4.))
                .px(px(10.))
                .rounded(px(7.))
                .border_1()
                .border_color(theme::line())
                .text_size(px(12.))
                .text_color(theme::faint())
                .hover(|d| d.bg(theme::hover()))
                .child(tr!("＋ 配乐", "+ Music"));
            all.push(add.into_any_element());
        }
        if let Some((says, part, left, right, top)) = says {
            // Beside what is held, and never out of sight.
            let at = match part {
                Part::End => right - 90.,
                _ => left,
            };
            let tip = div()
                .absolute()
                .left(px(at.clamp(4., (room - 180.).max(4.))))
                .top(px(top - 24.))
                .h(px(22.))
                .px(px(8.))
                .rounded(px(7.))
                .bg(theme::text())
                .text_color(theme::bar())
                .text_size(px(12.))
                .line_height(px(22.))
                .whitespace_nowrap()
                .child(says);
            all.push(tip.into_any_element());
        }
        all
    }

    fn block(
        &self,
        span: &Span,
        segs: &[Seg],
        at: Bounds<Pixels>,
        chosen: bool,
        said: &[(f32, f32)],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mine = span.place;
        let color = color(mine);
        let (left, wide) = (f32::from(at.origin.x), f32::from(at.size.width));
        let high = f32::from(at.size.height);
        let (scroll, room) = (self.player.scroll, f32::from(self.bounds.size.width));
        let waves = waves(span);
        let mut pieces = Vec::new();
        let mut x = 4.;
        while x < wide - 4. {
            let in_row = left + x + scroll;
            if left + x > -BAR && left + x < room {
                let (from, to) = (
                    super::row::second(segs, in_row),
                    super::row::second(segs, in_row + BAR),
                );
                let mut part = loud(span, &waves, from, to);
                if span.cue.ducks {
                    part *= mix::ducked(said, from);
                }
                let tall = (part * (high - 5.)).max(1.5);
                pieces.push((x, (high - tall) / 2., 2., tall, color.opacity(0.75)));
            }
            x += BAR;
        }
        let tiny = wide < 44.;
        let mut name = self.called(mine);
        if span.rings {
            name = format!("↻ {name}");
        }
        if span.more > 0 {
            // They lie over each other, and each tap takes the next one.
            name = format!("+{} {name}", span.more);
        }
        if mine == Place::Music && span.cue.skip > 0.05 {
            name = trf!(
                "{name}　从 {} 放起",
                "{name}, from {}",
                minutes(span.cue.skip)
            );
        }
        let back = theme::bar().blend(color.opacity(0.15));
        let dark = theme::bar().blend(color.opacity(0.24));
        // Its name stays in sight while its beginning is not.
        let inset = (-left).clamp(0., (wide - 60.).max(0.));
        let before = if mine == Place::Music { 12. } else { 8. };
        let name = div()
            .absolute()
            .left(px(inset))
            .top_0()
            .max_w(px((wide - inset - 8.).max(12.)))
            .pl(px(before))
            .pr(px(4.))
            .rounded(px(7.))
            .overflow_hidden()
            .whitespace_nowrap()
            .text_size(px(11.))
            .line_height(px(high))
            .text_color(theme::text().blend(color.opacity(0.6)))
            .when(!tiny, |d| d.bg(back))
            .when(!tiny, |d| d.group_hover("block", move |d| d.bg(dark)))
            .child(name);
        let grip = |part: Part, cx: &mut Context<Self>| {
            let bar = div().absolute().top(px(5.)).bottom(px(5.)).w(px(3.));
            let bar = bar.rounded(px(2.)).bg(color);
            let id = if part == Part::End { "till" } else { "from" };
            let grip = div()
                .id(id)
                .absolute()
                .top(px(-2.))
                .bottom(px(-2.))
                .w(px(18.))
                .cursor(CursorStyle::ResizeLeftRight)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |desk, event: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        window.focus(&desk.focus, cx);
                        desk.grab_sound(mine, part, event.position, cx);
                    }),
                );
            // A narrow one has it beside itself, so that there is something left to hold.
            match part {
                Part::End if tiny => grip.right(px(-16.)).child(bar.left(px(13.) - px(12.))),
                Part::End => grip.right(px(-7.)).child(bar.right(px(10.))),
                _ => grip.left(px(-7.)).child(bar.left(px(10.))),
            }
        };
        let block = div()
            .id(gpui::ElementId::Name(format!("{mine:?}").into()))
            .group("block")
            .absolute()
            .left(at.origin.x)
            .top(at.origin.y)
            .w(at.size.width)
            .h(at.size.height)
            .rounded(px(7.))
            .bg(back)
            .hover(move |d| d.bg(dark))
            .cursor(CursorStyle::OpenHand)
            .when(chosen, |d| {
                let ring = BoxShadow::new(px(0.), px(0.), color);
                d.shadow(vec![ring.spread_radius(px(2.))])
            })
            .when(span.cue.off, |d| d.opacity(0.4))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |desk, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    window.focus(&desk.focus, cx);
                    desk.grab_sound(mine, Part::All, event.position, cx);
                }),
            )
            .child(paint(pieces))
            .child(name);
        let block = match mine {
            Place::Line(shot) => block.children(cues::over(&self.board, shot).map(|over| {
                badge(over)
                    .id("over")
                    .absolute()
                    .right(px(3.))
                    .top(px((high - 16.) / 2.))
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |desk, _, _, cx| {
                            cx.stop_propagation();
                            desk.card = None;
                            desk.fit_line(shot, cx);
                        }),
                    )
            })),
            Place::Noise(..) => block.child(grip(Part::End, cx)),
            Place::Music => block
                .child(grip(Part::Start, cx))
                .child(grip(Part::End, cx)),
        };
        block.into_any_element()
    }

    // A block is moved.

    fn grab_sound(&mut self, mine: Place, part: Part, at: Point<Pixels>, cx: &mut Context<Self>) {
        self.settle(cx);
        self.unskim(cx);
        // What was only tried is over.
        if self.hears_part() {
            self.pause(cx);
        }
        let spans = self.spans();
        let rows = cues::rows(&spans);
        let Some(was) = spans.into_iter().find(|s| s.place == mine) else {
            return;
        };
        let segs = self.segs();
        self.sounds.grab = Some(Grab {
            place: mine,
            part,
            ends: (place(&segs, was.from), end_place(&segs, was.to)),
            was,
            from: at,
            scroll: self.player.scroll,
            goes: false,
            second: self.clock().0,
            rows,
            says: String::new(),
        });
        cx.notify();
    }

    /// The end of a shot or the red line, if one is near to that second. Says the end of which shot it is.
    fn pulls(&self, segs: &[Seg], second: f32, red: Option<f32>) -> Option<(f32, Option<usize>)> {
        let wide = self.second_wide();
        let shots = segs.iter().filter(|s| s.long > 0);
        let cuts = shots.flat_map(|s| {
            let ends = (s.from as f32 / 10., (s.from + s.long) as f32 / 10.);
            [(ends.0, None), (ends.1, Some(s.shot))]
        });
        // The end of one is the start of the next, and to end with a shot says more.
        let red = red.filter(|_| !self.player.runs()).map(|red| (red, None));
        let near = |c: &(f32, Option<usize>)| (c.0 - second).abs() * wide;
        let all = cuts.chain(red).filter(|c| near(c) < NEAR);
        all.min_by(|a, b| {
            let far = near(a).total_cmp(&near(b));
            far.then(b.1.is_some().cmp(&a.1.is_some()))
        })
    }

    pub(super) fn move_sound(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        self.move_volume(at, cx);
        self.move_loudness(at, cx);
        let Some(grab) = &mut self.sounds.grab else {
            return;
        };
        if !grab.goes {
            if f32::from(at.x - grab.from.x).abs() < HEAVY {
                return;
            }
            grab.goes = true;
            self.card = None;
            self.keep(cx);
        }
        // At the edge there is more of the row.
        let row = self.frame().row();
        let x = f32::from(at.x) - row.x;
        let more = match x {
            x if x > row.w - 60. => 10.,
            x if x < 20. => -10.,
            _ => 0.,
        };
        if more != 0. {
            self.scroll_row(self.player.scroll + more);
        }
        let Some(grab) = &self.sounds.grab else {
            return;
        };
        let far = f32::from(at.x - grab.from.x) + self.player.scroll - grab.scroll;
        let (segs, takes) = (self.segs(), self.takes());
        let whole = film::whole(&takes);
        let (mut was, red, mine) = (grab.was.clone(), Some(grab.second), grab.place);
        if let Till::Shot(id) = was.cue.till {
            // Without its shot it is as long as it says, and stays so where that shot would end it again.
            if cues::shot_ends(&self.board, &takes, id, was.from).is_none() {
                was.cue.till = Till::Long;
            }
        }
        let second = |x: f32| super::row::second(&segs, x);
        // Which shot it is in, and how far.
        let where_ = |at: f32| cues::shot_at(&takes, at).unwrap_or_default();
        let first = self.board.number(0);
        let shot_says = |at: f32| {
            let (shot, into) = where_(at);
            trf!(
                "第 {} 格 {into:.1} 秒",
                "{into:.1} sec into Shot {}",
                first + shot
            )
        };
        let least = cues::LEAST;
        let (cue, place_, says, sees) = match (grab.part, mine) {
            (Part::End, _) => {
                let mut to =
                    second(grab.ends.1 + far).clamp(was.from + 0.2, whole.max(was.from + 0.2));
                let mut shot = None;
                if let Some((near, of)) = self.pulls(&segs, to, red) {
                    if near > was.from + 0.2 {
                        (to, shot) = (near, of);
                    }
                }
                let mut cue = was.cue.clone();
                cue.long = to - was.from;
                let says;
                if to > whole - 0.01 {
                    cue.till = Till::End;
                    says = tr!("响到片尾", "Plays to the end of the film").to_string();
                } else if let Some(shot) = shot {
                    cue.till = Till::Shot(self.board.id(shot));
                    says = trf!(
                        "响到第 {} 格结束",
                        "Plays to the end of Shot {}",
                        self.board.number(shot)
                    );
                } else {
                    cue.till = Till::Long;
                    says = trf!("{:.1} 秒", "{:.1} sec", cue.long);
                }
                (cue, mine, says, (to - 0.02).max(was.from))
            }
            (Part::Start, _) => {
                let first = (was.from - was.cue.skip).max(0.);
                // As short as its end can make it, or as it is already.
                let last = (was.to - 0.2).max(was.from);
                let mut from = second((grab.ends.0 + far).max(0.)).clamp(first, last);
                if let Some((near, _)) = self.pulls(&segs, from, red) {
                    if (first..=last).contains(&near) {
                        from = near;
                    }
                }
                let mut cue = was.cue.clone();
                cue.at = from;
                cue.skip = was.cue.skip + from - was.from;
                cue.long = match cue.till {
                    // The end of the film may hide some of it.
                    Till::Long => was.cue.long + was.from - from,
                    _ => was.to - from,
                };
                let says = match from < 0.01 {
                    true => tr!("从头开始", "Starts at the beginning").to_string(),
                    false => trf!("{}进来", "Starts {}", shot_says(from)),
                };
                (cue, mine, says, from)
            }
            (Part::All, Place::Music) => {
                // Farther to the left than the film begins, some of its own beginning is left out.
                let by = far / self.second_wide();
                let mut from = if was.from > 0. {
                    was.from + by
                } else {
                    by - was.cue.skip
                };
                match self.pulls(&segs, from, red).filter(|_| from > 0.) {
                    Some((near, _)) => from = near,
                    None if from.abs() * self.second_wide() < NEAR => from = 0.,
                    None => {}
                }
                // As much as is left out already may stay so.
                let most = (was.cue.sound.seconds() - 2.).max(was.cue.skip);
                let from = from.clamp(-most, whole - 1.0f32.min(whole / 2.));
                let mut cue = was.cue.clone();
                cue.at = from.max(0.);
                cue.skip = (-from).max(0.) + if was.from > 0. { was.cue.skip } else { 0. };
                cue.skip = cue.skip.min(most);
                if cue.till != Till::Long {
                    // Behind its shot it is as long as it was.
                    cue.long = was.to - was.from;
                }
                let says = match (cue.at > 0., cue.skip > 0.05) {
                    (true, _) => trf!("{}进来", "Starts {}", shot_says(cue.at)),
                    (_, true) => trf!("跳过前面 {}", "Skips the first {}", minutes(cue.skip)),
                    _ => tr!("从头开始", "Starts at the beginning").to_string(),
                };
                let at = cue.at;
                (cue, mine, says, at)
            }
            (Part::All, Place::Line(shot)) => {
                let take = takes.iter().find(|t| t.shot == shot);
                let (first, long) =
                    take.map_or((0., 1.), |t| (t.from as f32 / 10., t.long as f32 / 10.));
                let mut from = second((grab.ends.0 + far).max(0.));
                if let Some((near, _)) = self.pulls(&segs, from, red) {
                    from = near;
                }
                let from = from.clamp(first, first + long - least);
                let mut cue = was.cue.clone();
                cue.at = from - first;
                (cue, mine, shot_says(from), from)
            }
            (Part::All, Place::Noise(..)) => {
                let mut from = second((grab.ends.0 + far).max(0.));
                if let Some((near, _)) = self.pulls(&segs, from, red) {
                    from = near;
                }
                let from = from.clamp(0., whole - least);
                let (shot, into) = where_(from);
                let mut cue = was.cue.clone();
                cue.at = into;
                // One that ends with a shot does so with the one where it ends now.
                let long = was.to - was.from;
                let to = from + long;
                let ends = self
                    .pulls(&segs, to, None)
                    .and_then(|(near, of)| of.map(|of| (near, of)));
                if was.cue.till != Till::Long {
                    // The end of the film may hide some of one that is as long as it says.
                    cue.long = long;
                }
                cue.till = match was.cue.till {
                    Till::Long => Till::Long,
                    Till::End if (to - whole).abs() < 0.03 => Till::End,
                    _ => match ends {
                        Some((near, of)) if (near - to).abs() < 0.03 => {
                            Till::Shot(self.board.id(of))
                        }
                        _ => Till::Long,
                    },
                };
                (cue, Place::Noise(shot, usize::MAX), shot_says(from), from)
            }
        };
        // Into another shot, or where it was.
        let now = match (mine, place_) {
            (Place::Noise(old, _), Place::Noise(new, _)) if old != new => {
                if self.board.shot(new).noises.len() >= file::NOISES {
                    return;
                }
                self.board.remove_cue(mine);
                let noises = &mut self.board.shot_mut(new).noises;
                noises.push(cue);
                Place::Noise(new, noises.len() - 1)
            }
            _ => {
                if let Some(there) = self.board.cue_mut(mine) {
                    *there = cue;
                }
                mine
            }
        };
        if let Some(grab) = &mut self.sounds.grab {
            (grab.place, grab.says) = (now, says);
        }
        if self.player.runs() {
            self.remix();
        } else {
            self.seek(sees.clamp(0., whole), cx);
        }
        cx.notify();
    }

    /// The block is let go: it is heard there. One that was only tapped says what can be done with it.
    pub(super) fn drop_sound(&mut self, cx: &mut Context<Self>) {
        self.drop_volume(cx);
        self.drop_loudness(cx);
        let Some(grab) = self.sounds.grab.take() else {
            return;
        };
        cx.notify();
        if !grab.goes {
            let next = match self.shut == Some(Card::Sound(grab.place)) {
                true => self.under(grab.place, grab.from),
                false => Some(grab.place),
            };
            if let Some(place) = next {
                self.open_sound(place, grab.from.x, cx);
            }
            return;
        }
        self.history.drop_empty(&self.board);
        self.changed(cx);
        if self.player.runs() {
            return;
        }
        let span = self.spans().into_iter().find(|s| s.place == grab.place);
        match span {
            Some(span) if grab.part == Part::End => {
                self.hear((span.to - 1.).max(span.from), span.to + 0.5, cx);
            }
            Some(_) => self.hear_cue(grab.place, cx),
            None => {}
        }
    }

    /// The next one of the blocks that lie over each other there. None if there is only this one.
    fn under(&self, mine: Place, at: Point<Pixels>) -> Option<Place> {
        let spans = self.spans();
        let (segs, lanes) = (self.segs(), self.lanes(&spans));
        let row = self.frame().row();
        let at = at - point(px(row.x), px(row.y));
        let there = |s: &&Span| self.block_place(s, &segs, &lanes).contains(&at);
        let all: Vec<_> = spans.iter().filter(there).map(|s| s.place).collect();
        let n = all.iter().position(|p| *p == mine)?;
        Some(all[(n + 1) % all.len()]).filter(|next| *next != mine)
    }

    pub(super) fn undo_sound(&mut self, cx: &mut Context<Self>) {
        if self.undo_loudness() {
            return;
        }
        if self.sounds.louder.take().is_some() {
            self.history.drop_last(&mut self.board);
            return self.changed(cx);
        }
        let Some(grab) = self.sounds.grab.take().filter(|g| g.goes) else {
            return;
        };
        self.history.drop_last(&mut self.board);
        self.changed(cx);
        if !self.player.runs() {
            self.seek(grab.second, cx);
        }
    }

    /// The card of a sound, over the shots.
    pub(super) fn open_sound(&mut self, place: Place, at: Pixels, cx: &mut Context<Self>) {
        let span = self.spans().into_iter().find(|s| s.place == place);
        let Some(span) = span else {
            return;
        };
        self.card = Some(Card::Sound(place));
        self.sounds.tapped = at;
        if !self.player.runs() {
            self.seek(span.from, cx);
        }
        cx.notify();
    }

    // How loud it is.

    fn move_volume(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(Louder { place, at: track }) = &self.sounds.louder else {
            return;
        };
        let (place, wide) = (*place, f32::from(track.size.width).max(1.));
        let loud = (f32::from(at.x - track.origin.x) / wide).clamp(0., 1.);
        if let Some(cue) = self.board.cue_mut(place) {
            (cue.loud, cue.off) = ((loud * 50.).round() / 50., false);
        }
        self.remix();
        cx.notify();
    }

    pub(super) fn take_volume(
        &mut self,
        louder: Louder,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.keep(cx);
        self.sounds.louder = Some(louder);
        self.move_volume(at, cx);
    }

    fn drop_volume(&mut self, cx: &mut Context<Self>) {
        if let Some(louder) = self.sounds.louder.take() {
            self.history.drop_empty(&self.board);
            self.changed(cx);
            if !self.player.runs() {
                self.hear_cue(louder.place, cx);
            }
        }
    }

    // What is dropped on the window.

    pub(super) fn drop_file(&mut self, path: &Path, at: Point<Pixels>, cx: &mut Context<Self>) {
        let row = self.frame().row();
        let (x, y) = (f32::from(at.x) - row.x, f32::from(at.y) - row.y);
        let lanes = self.lanes(&self.spans());
        let within = y >= TOP && y < TOP + lanes.sum() && x >= 0.;
        let what = if self.sounds.mixes && within {
            // On the lane it is clear what it is.
            let second = self.second_at(at.x);
            let said = cues::shot_at(&self.takes(), second).filter(|_| y < lanes.top(1));
            match said {
                Some((shot, _)) => For::Line(shot),
                None if y >= lanes.top(2) => For::Music,
                None => For::Noise(Some(second)),
            }
        } else {
            let used = self.board.used();
            let there = if y >= 0. && x >= 0. && self.skin() != Skin::List {
                let x = x + self.player.scroll;
                let segs = self.segs();
                segs.iter()
                    .find(|s| x >= s.x && x < s.x + s.w)
                    .map(|s| s.shot)
            } else {
                self.shot_at(at)
            };
            For::Ask(at, there.filter(|n| *n < used).unwrap_or(self.slot.shot))
        };
        self.load_sound(path, what, cx);
    }

    // The pads and the keys.

    /// The noises to be pressed, or the one that is written down.
    pub(super) fn pads_bar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let bar = div()
            .absolute()
            .left(px(12.))
            .right(px(14.))
            .bottom(px(8.))
            .h(px(40.))
            .flex()
            .items_center()
            .gap(px(10.));
        if matches!(
            self.sounds.take.as_ref().map(|t| t.of),
            Some(Taken::Noise(_))
        ) {
            return bar
                .child(self.level(None))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(13.))
                        .text_color(theme::faint())
                        .child(tr!(
                            "看着画面做声音，录到的会落在那一刻",
                            "Make the sound while you watch. It’s placed at that moment."
                        )),
                )
                .child(self.pad(tr!("取消", "Cancel"), cx, |desk, cx| {
                    desk.end_take(false, cx);
                }))
                .child(self.pad(tr!("录好了", "Done"), cx, |desk, cx| {
                    if let Some(place) = desk.end_take(true, cx) {
                        desk.hear_cue(place, cx);
                    }
                }))
                .into_any_element();
        }
        let hit = self.sounds.hit.map(|h| h.0);
        let pads = self.pads().into_iter().enumerate().map(|(n, name)| {
            let on = hit == Some(n);
            self.button(("pad", n), cx, move |desk, _, _, cx| desk.press_pad(n, cx))
                .h(px(40.))
                .max_w(px(170.))
                .px(px(13.))
                .gap(px(7.))
                .rounded(px(12.))
                .text_size(px(13.))
                .bg(theme::well())
                .hover(|d| d.bg(theme::line()))
                .when(on, |d| d.bg(gpui::rgb(NOISE)).text_color(gpui::white()))
                .when(n < 9, |d| {
                    let key = div().text_size(px(11.));
                    let key = key.when(!on, |d| d.text_color(theme::faint()));
                    d.child(key.child(format!("{}", n + 1)))
                })
                .child(div().min_w_0().truncate().child(name))
        });
        let pads: Vec<_> = pads.collect();
        let all = div()
            .id("pads")
            .flex_1()
            .min_w_0()
            .flex()
            .gap(px(6.))
            .overflow_x_scroll()
            .children(pads);
        // The wheel is for them here, and not for the row.
        let all = div()
            .flex_1()
            .min_w_0()
            .flex()
            .on_scroll(|_: &ScrollEvent, _, cx| cx.stop_propagation())
            .child(all);
        let line = |d: gpui::Stateful<gpui::Div>| {
            let d = d.bg(gpui::transparent_black()).border_1();
            d.border_color(theme::line())
        };
        let file = self.pad(tr!("选文件…", "Choose File…"), cx, |desk, cx| {
            desk.ask_sound(For::Noise(None), cx)
        });
        let record = self
            .pad(tr!("录一个", "Record"), cx, |desk, cx| {
                desk.record_noise(cx)
            })
            .gap(px(6.))
            .child(icon(icons::MIC, theme::text()).size(px(17.)));
        let done = self.pad(tr!("完成", "Done"), cx, |desk, cx| desk.mix_or_not(cx));
        bar.child(all)
            .child(line(file))
            .child(line(record))
            .child(done.font_weight(FontWeight::SEMIBOLD))
            .into_any_element()
    }

    /// A button in the bar of the pads. What is written down ends only as it says.
    fn pad(
        &self,
        says: &'static str,
        cx: &mut Context<Self>,
        act: impl Fn(&mut Desk, &mut Context<Desk>) + 'static,
    ) -> gpui::Stateful<gpui::Div> {
        self.button(says, cx, move |desk, _, _, cx| act(desk, cx))
            .h(px(40.))
            .px(px(16.))
            .rounded(px(12.))
            .bg(theme::well())
            .hover(|d| d.bg(theme::line()))
            .child(says)
    }

    /// How long somebody has been speaking, and how loud. `most` is how long the shot is.
    pub(super) fn level(&self, most: Option<f32>) -> gpui::Div {
        let taken = self.taken();
        let (at, loud) = taken.unwrap_or_default();
        let says = match (taken, most) {
            (None, _) => tr!("正在打开麦克风…", "Turning on the microphone…").to_string(),
            (_, Some(most)) => trf!("{at:.1} / {most:.1} 秒", "{at:.1} / {most:.1} sec"),
            (_, None) => trf!("{at:.1} 秒", "{at:.1} sec"),
        };
        let over = most.is_some_and(|most| at > most);
        let red = gpui::rgb(0xd9372c);
        div()
            .flex_1()
            .min_w(px(150.))
            .flex()
            .items_center()
            .gap(px(10.))
            .child(div().size(px(12.)).flex_none().rounded_full().bg(red))
            .child(
                div()
                    .flex_none()
                    .font_weight(FontWeight::SEMIBOLD)
                    .when(over, |d| d.text_color(theme::accent()))
                    .child(says),
            )
            .child(
                div()
                    .flex_1()
                    .max_w(px(220.))
                    .h(px(8.))
                    .rounded_full()
                    .bg(theme::well())
                    .child(
                        div()
                            .h_full()
                            .w(gpui::relative((loud.sqrt() * 1.15).min(1.)))
                            .rounded_full()
                            .bg(red),
                    ),
            )
    }

    /// The keys mean something else while the sounds are seen. False when this one is the same as always.
    pub(super) fn mix_key(&mut self, key: &str, held: bool, cx: &mut Context<Self>) -> bool {
        match key {
            "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" => {
                let n = key.parse::<usize>().unwrap_or(1) - 1;
                if !held && self.sounds.take.is_none() && n < self.pads().len() {
                    self.press_pad(n, cx);
                }
            }
            "delete" | "backspace" => {
                if let Some(Card::Sound(place)) = self.card {
                    self.remove_cue(place, cx);
                }
            }
            // No pen is in the hand.
            "v" | "t" | "b" | "e" | "a" | "s" | "r" | "g" | "l" | "[" | "]" => {}
            _ => return false,
        }
        true
    }

    /// Tells where something is, by this name.
    pub(super) fn tell(&self, spot: &'static str) -> impl IntoElement {
        let spots = self.spots.clone();
        told(move |at| {
            spots.borrow_mut().insert(spot, at);
        })
    }
}

const _: () = assert!(
    noise::ALL.len() < 9,
    "one key is left for a sound of one's own"
);

#[cfg(test)]
impl Desk {
    /// Where the block of a sound is in the window.
    pub(super) fn block_of(&self, place: Place) -> Bounds<Pixels> {
        let spans = self.spans();
        let span = spans.iter().find(|s| s.place == place).expect("a sound");
        let at = self.block_place(span, &self.segs(), &self.lanes(&spans));
        let row = self.frame().row();
        at + point(px(row.x), px(row.y))
    }
}

/// By how much what is said is longer than its shot.
fn badge(over: f32) -> gpui::Div {
    div()
        .px(px(4.))
        .rounded(px(5.))
        .bg(theme::accent())
        .text_color(gpui::white())
        .text_size(px(11.))
        .line_height(px(16.))
        .font_weight(FontWeight::SEMIBOLD)
        .whitespace_nowrap()
        .child(format!("+{over:.1}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sound::{Cue, Sound, Source};

    #[test]
    fn waves_keep_whole_shots_at_both_edges() {
        let segs = row::segs(5, &[], Ok(40.));
        let scroll = segs[1].x + 36. + BAR;
        let room = segs[3].x - scroll;
        assert_eq!(wave_segs(&segs, scroll, room), &segs[1..=3]);
        assert_eq!(wave_segs(&segs, scroll, room - 0.1), &segs[1..=2]);
        assert!(wave_segs(&segs, 500., room).is_empty());
        assert!(wave_segs(&[], scroll, room).is_empty());
    }

    #[test]
    fn muted_sounds_have_lanes_but_music_needs_a_shot() {
        let sound = Arc::new(Sound::new(
            "quiet".into(),
            Source::Made,
            Wave::new(1, vec![0; 100]),
        ));
        let mut music = Cue::music(sound.clone());
        music.off = true;
        let mut board = Board {
            music: Some(music),
            ..Board::default()
        };
        assert_eq!(Lanes::waves(&board).0, [0.; 3]);

        let mut line = Cue::line(sound.clone());
        line.off = true;
        board.shot_mut(2).line = Some(line);
        assert_eq!(Lanes::waves(&board).0, [WAVES.0, 0., WAVES.1]);
        board.shot_mut(2).line = None;
        let mut noise = Cue::noise(sound, 0.);
        noise.off = true;
        board.shot_mut(1).noises.push(noise);
        assert_eq!(Lanes::waves(&board).0, [0., WAVES.1, WAVES.1]);
    }
}
