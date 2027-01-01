//! The cards about the line: the way to a server as a lit road, and its devices as bars.

use super::*;
use crate::line::{Body, Card, Look, Part, Pill, COLUMN};

/// The height of the way, and where the bars stand.
const ROAD: f32 = 168.0;
const STAND: f32 = 196.0;
/// The highest bar.
const TALL: f32 = 74.0;
/// How far from the middle of a place its line begins.
const GAP: f32 = 13.0;
/// How long the light takes along the way, in seconds, and how long it is.
const WHOLE: f32 = 1.6;
const LIGHT: f32 = 70.0;

impl Sheet<'_> {
    /// `time` is for the light that moves, in seconds.
    pub fn card(&self, card: &Card, time: f32) -> Result<()> {
        self.ground()?;
        let painter = self.painter;
        let title = if card.bad { (LOUD, 1.0) } else { (WHITE, 1.0) };
        let (title, pale) = (self.plain(title)?, self.plain((WHITE, 0.65))?);
        let (left, right) = (EDGE, WIDE - EDGE);
        let small = &painter.small;
        self.write(&card.title, &painter.head, Side::Left, (left, 38.0), &title);
        self.write(&card.text, small, Side::Left, (left, 67.0), &pale);
        self.write(&card.corner, small, Side::Right, (right, 38.0), &pale);
        self.write(
            &card.aside,
            &painter.number,
            Side::Right,
            (right, 67.0),
            &pale,
        );
        let foot = self.plain((WHITE, 0.5))?;
        self.write(&card.foot, &painter.tiny, Side::Left, (left, FOOT), &foot);
        for pill in &card.pills {
            self.pill(pill)?;
        }
        match &card.body {
            Body::Nothing => Ok(()),
            Body::Way { nodes, parts } => {
                let time = card.moves.then_some(time);
                self.way(nodes, parts, time)
            }
            Body::Bars {
                bars,
                spans,
                chosen,
            } => {
                for (n, bar) in bars.iter().enumerate() {
                    self.bar(n, bar, n == *chosen)?;
                }
                for (from, to, name, bad) in spans {
                    let (line, text) = if *bad {
                        ((RED, 1.0), (LOUD, 1.0))
                    } else {
                        ((WHITE, 0.25), (WHITE, 0.65))
                    };
                    let place = |x| Vector2 { x, y: 227.0 };
                    self.line(place(*from), place(*to), 1.5, &self.plain(line)?);
                    let middle = ((from + to) / 2.0, 240.0);
                    self.text(name, &painter.tiny, middle, &self.plain(text)?);
                }
                Ok(())
            }
        }
    }

    pub fn pill(&self, pill: &Pill) -> Result<()> {
        let [left, top, wide, high] = pill.place;
        let place = round_box(
            [left + 0.5, top + 0.5, wide - 1.0, high - 1.0],
            (high - 1.0) / 2.0,
        );
        let edge = self.plain((WHITE, if pill.strong { 1.0 } else { 0.3 }))?;
        // SAFETY: calls on live objects of this thread; the place lives through them.
        unsafe {
            if pill.strong {
                self.target.FillRoundedRectangle(&place, &edge);
            } else {
                self.target.DrawRoundedRectangle(&place, &edge, 1.0, None);
            }
        }
        let text = self.plain(if pill.strong {
            (GROUND, 1.0)
        } else {
            (WHITE, 0.9)
        })?;
        let middle = (left + wide / 2.0, top + high / 2.0);
        self.text(pill.label, &self.painter.tiny, middle, &text);
        Ok(())
    }

    fn way(&self, nodes: &[(f32, String)], parts: &[Part], time: Option<f32>) -> Result<()> {
        let painter = self.painter;
        let place = |x| Vector2 { x, y: ROAD };
        for (part, ends) in parts.iter().zip(nodes.windows(2)) {
            let (from, to) = (ends[0].0 + GAP, ends[1].0 - GAP);
            let (text, name) = match part.look {
                Look::Good => {
                    self.line(place(from), place(to), 9.0, &self.plain((HEAD, 0.10))?);
                    self.line(place(from), place(to), 2.5, &self.plain((HEAD, 1.0))?);
                    ((WHITE, 1.0), (WHITE, 0.55))
                }
                Look::Bad => {
                    self.line(place(from), place(to), 12.0, &self.plain((RED, 0.20))?);
                    self.dashes(from, to, 3.5, &self.plain((RED, 1.0))?);
                    ((LOUD, 1.0), (LOUD, 1.0))
                }
                Look::Faint => {
                    self.dashes(from, to, 2.0, &self.plain((WHITE, 0.45))?);
                    ((WHITE, 0.55), (WHITE, 0.55))
                }
                Look::Waits => {
                    self.line(place(from), place(to), 2.0, &self.plain((WHITE, 0.18))?);
                    ((WHITE, 0.55), (WHITE, 0.55))
                }
            };
            let x = (from + to) / 2.0;
            let under = (x, ROAD + 25.0);
            self.text(&part.text, &painter.small, under, &self.plain(text)?);
            let under = (x, ROAD + 43.0);
            self.text(part.name, &painter.tiny, under, &self.plain(name)?);
        }
        if let (Some(time), [(from, _), .., (to, _)]) = (time, nodes) {
            let head = from + (to - from + LIGHT) * (time / WHOLE).fract();
            let (tail, head) = ((head - LIGHT).max(*from), head.min(*to));
            let stops = [(0.0, (WHITE, 0.0)), (1.0, (WHITE, 1.0))];
            let brush = self.line_brush((place(tail), place(head)), &stops)?;
            self.line(place(tail), place(head), 5.0, &brush);
        }
        let (white, ground) = (self.plain((WHITE, 1.0))?, self.plain((GROUND, 1.0))?);
        for (x, name) in nodes {
            let ring = |far| D2D1_ELLIPSE {
                point: place(*x),
                radiusX: far,
                radiusY: far,
            };
            // SAFETY: calls on live objects of this thread; the places live through them.
            unsafe {
                self.target.FillEllipse(&ring(GAP - 2.0), &ground);
                self.target.DrawEllipse(&ring(7.5), &white, 2.0, None);
                self.target.FillEllipse(&ring(2.5), &white);
            }
            self.text(name, &painter.small, (*x, ROAD - 28.0), &white);
        }
        Ok(())
    }

    fn dashes(&self, from: f32, to: f32, wide: f32, brush: &ID2D1Brush) {
        const DASH: f32 = 15.0;
        const SPACE: f32 = 11.0;
        // They fill the way from one end to the other.
        let count = ((to - from + SPACE) / (DASH + SPACE)).round().max(1.0);
        let step = (to - from + SPACE) / count;
        for n in 0..count as usize {
            let from = from + step * n as f32;
            let place = |x| Vector2 { x, y: ROAD };
            self.line(place(from), place(from + step - SPACE), wide, brush);
        }
    }

    fn bar(&self, n: usize, bar: &crate::line::Bar, chosen: bool) -> Result<()> {
        let painter = self.painter;
        let fill = |place, far, brush: &ID2D1Brush| {
            let place = round_box(place, far);
            // SAFETY: a call on live objects of this thread; the place lives through it.
            unsafe { self.target.FillRoundedRectangle(&place, brush) };
        };
        let (top, high) = COLUMN;
        if chosen {
            let place = [bar.x - bar.wide / 2.0, top, bar.wide, high];
            fill(place, 8.0, &self.plain((WHITE, 0.11))?);
        }
        let (colour, text) = match bar.look {
            Look::Good | Look::Waits => ((HEAD, 1.0), (WHITE, 1.0)),
            Look::Bad => ((RED, 1.0), (LOUD, 1.0)),
            Look::Faint => ((WHITE, 0.45), (WHITE, 0.55)),
        };
        if let Some(part) = bar.high {
            let wide = (bar.wide * 0.4).min(10.0);
            let high = (TALL * part).max(4.0);
            let place = |more: f32| {
                let wide = wide + 2.0 * more;
                [
                    bar.x - wide / 2.0,
                    STAND - high - more,
                    wide,
                    high + 2.0 * more,
                ]
            };
            let far = wide.min(high) / 2.0;
            let halo = (colour.0, 0.12 * colour.1);
            fill(place(3.0), far + 3.0, &self.plain(halo)?);
            fill(place(0.0), far, &self.plain(colour)?);
            let over = (bar.x, STAND - high - 13.0);
            self.text(&bar.text, &painter.number, over, &self.plain(text)?);
        } else {
            let place = [bar.x - 2.5, STAND - 5.5, 5.0, 5.0];
            fill(place, 2.5, &self.plain((WHITE, 0.3))?);
        }
        let strength = if chosen { 1.0 } else { 0.5 };
        let number = self.plain((WHITE, strength))?;
        let under = (bar.x, 210.0);
        self.text(&format!("{}", n + 1), &painter.count, under, &number);
        Ok(())
    }
}
