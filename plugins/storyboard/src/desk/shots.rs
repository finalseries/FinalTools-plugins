//! What is done with things that are there already: marks are picked, moved and taken away, and shots change their order.

use super::*;
use crate::board::Note;
use crate::film;
use crate::marks::Grip;

/// A mark that is held.
pub(super) struct Held {
    /// Where in the picture it was taken.
    from: Dot,
    /// The middle of the mark, before.
    middle: (f32, f32),
    pub by: (f32, f32),
    /// It has moved. A hand that only pressed is not quite still.
    pub goes: bool,
    /// Only one end of a light is held, and the other one stays.
    end: Option<Grip>,
}

impl Held {
    /// The mark as it is held.
    pub fn mark(&self, mark: &Mark) -> Mark {
        let (Mark::Light(light), Some(end)) = (mark, self.end) else {
            return marks::moved(mark, self.by);
        };
        let mut light = *light;
        let dot = match end {
            Grip::Tip => &mut light.to,
            _ => &mut light.sun,
        };
        (dot.x, dot.y) = (dot.x + self.by.0, dot.y + self.by.1);
        Mark::Light(light)
    }
}

/// A shot that is held.
pub(super) struct Carried {
    pub shot: usize,
    /// Which one it was before.
    pub was: usize,
    from: Point<Pixels>,
    pub at: Point<Pixels>,
    /// It has moved, and the others make room for it.
    pub goes: bool,
    /// In the row, and not on the wall.
    pub row: bool,
}

/// The seconds of the shot, which are dragged.
pub(super) struct Pull {
    from: Point<Pixels>,
    /// How long it was, in tenths of a second.
    was: u32,
    pub goes: bool,
}

/// How far, in the window, the hand goes before what it holds does.
const STILL: f32 = 5.;
const HEAVY: f32 = 8.;
/// So many pixels are one second.
const SECOND: f32 = 24.;
/// How long a shot is that is dragged, at least and at most, in tenths of a second.
pub(super) const PULLED: (u32, u32) = (5, 600);

/// How long it is when the hand has gone so many seconds from `was`: by half seconds.
pub(super) fn pulled(was: u32, by: f32) -> u32 {
    let halves = ((was as f32 / 10. + by) * 2.).round().max(0.) as u32;
    (halves * 5).clamp(PULLED.0, PULLED.1.max(was))
}

impl Desk {
    // The marks.

    /// How wide a note is.
    pub(super) fn wide(note: &Note, cx: &App) -> f32 {
        let letters = note.text.chars().map(|c| canvas::letter(c, cx));
        letters.sum::<f32>() * note.size
    }

    /// The mark that is meant by a press. The last one lies on top.
    pub(super) fn mark_at(&self, at: Dot, cx: &App) -> Option<usize> {
        if !self.show.marks {
            return None;
        }
        // Its own pen takes hold of nothing else, for a light may be anywhere.
        if self.tool == Tool::Light {
            return self.light_at(at).map(|l| l.0);
        }
        let off = (8. / self.view.k).clamp(4., 60.);
        let marks = &self.board.picture(self.slot).marks;
        marks
            .iter()
            .rposition(|m| marks::meant(m, at, off, |note| Self::wide(note, cx)))
    }

    /// Picks what is there, and holds it.
    pub(super) fn pick(&mut self, n: usize, at: Dot, cx: &mut Context<Self>) {
        self.picked = Some((self.slot, n));
        let mark = &self.board.picture(self.slot).marks[n];
        let a = marks::area(mark, |note| Self::wide(note, cx));
        let end = match &**mark {
            Mark::Light(light) => marks::grip(light, at, 1. / self.view.k),
            _ => None,
        };
        self.held = Some(Held {
            from: at,
            middle: match (&**mark, end) {
                (Mark::Light(light), Some(Grip::Sun)) => (light.sun.x, light.sun.y),
                (Mark::Light(light), Some(Grip::Tip)) => (light.to.x, light.to.y),
                _ => (a.x + a.w / 2., a.y + a.h / 2.),
            },
            by: (0., 0.),
            goes: false,
            end: end.filter(|end| *end != Grip::Shaft),
        });
        cx.notify();
    }

    /// It is moved with the hand, but not so far that its middle is out of the picture.
    pub(super) fn move_held(&mut self, at: Point<Pixels>) {
        let dot = self.dot(at, 0.);
        let near = STILL / self.view.k;
        let half = self.sheet().h / 2.;
        if let Some(held) = &mut self.held {
            held.goes |= dot.far(held.from) > near;
            if held.goes {
                let (x, y) = held.middle;
                held.by = (
                    (x + dot.x - held.from.x).clamp(0., WIDE) - x,
                    (y + dot.y - held.from.y).clamp(-half, half) - y,
                );
            }
        }
    }

    /// It is let go. True when there was one.
    pub(super) fn drop_held(&mut self, cx: &mut Context<Self>) -> bool {
        let (Some(held), Some((slot, n))) = (self.held.take(), self.picked) else {
            return false;
        };
        let Some(mark) = self.board.picture(slot).marks.get(n).cloned() else {
            return false;
        };
        if held.goes {
            self.keep(cx);
            let mark = match held.mark(&mark) {
                Mark::Light(light) => Mark::Light(marks::aimed(light, self.sheet().h)),
                mark => mark,
            };
            self.board.picture_mut(slot).marks[n] = Arc::new(mark);
            self.changed(cx);
        }
        true
    }

    /// Shows or hides one of the kinds of things in a picture.
    pub(super) fn show_part(&mut self, which: fn(&mut Show) -> &mut bool, on: bool) {
        *which(&mut self.show) = on;
        // What is not seen is not picked.
        self.picked = self.picked.filter(|_| self.show.marks);
    }

    pub(super) fn remove_picked(&mut self, cx: &mut Context<Self>) {
        self.settle(cx);
        self.card = None;
        let Some((slot, n)) = self.picked.take() else {
            return;
        };
        if n < self.board.picture(slot).marks.len() {
            self.keep(cx);
            let light = matches!(*self.board.picture(slot).marks[n], Mark::Light(_));
            let others = light && self.lights_others(slot);
            self.board.picture_mut(slot).marks.remove(n);
            self.changed(cx);
            if others {
                self.say(tr!("后面跟着它的格也没有这个光了，按 Ctrl+Z 拿回来", "Later shots that used this light have lost it, too. Press Ctrl+Z to bring it back."), cx);
            }
        }
    }

    // The shots.

    pub(super) fn carry(&mut self, shot: usize, at: Point<Pixels>, row: bool) {
        self.carried = Some(Carried {
            shot,
            was: shot,
            from: at,
            at,
            goes: false,
            row,
        });
    }

    /// The others make room for it where it is held.
    pub(super) fn move_carried(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(carried) = &mut self.carried else {
            return;
        };
        carried.at = at;
        let (shot, row, first) = (carried.shot, carried.row, !carried.goes);
        if first {
            let off = at - carried.from;
            // One that is empty stays: it is only the place for the next.
            let there = shot < self.board.used();
            if f32::from(off.x).hypot(f32::from(off.y)) <= HEAVY || !there {
                return;
            }
            carried.goes = true;
            self.pause(cx);
            // Before it moves: where it goes may be the number of the one that was worked on.
            self.see_as(shot, cx);
            self.keep(cx);
        }
        let to = if row {
            self.lands_in_row(shot, at)
        } else {
            self.nearest_on_wall(at)
        };
        if let Some(to) = to.filter(|to| *to != shot && *to < self.board.used()) {
            let to = self.board.carry(shot, to + usize::from(to > shot));
            if let Some(carried) = &mut self.carried {
                carried.shot = to;
            }
            self.rematch();
        }
        self.see_as(self.carried.as_ref().map_or(shot, |c| c.shot), cx);
    }

    /// This one is worked on from now on, wherever it is.
    fn see_as(&mut self, shot: usize, cx: &mut Context<Self>) {
        if self.slot.shot != shot {
            if self.wall {
                self.shift_view(shot);
            }
            self.work_on(Slot { shot, last: false }, cx);
            self.film_to(shot, cx);
        }
    }

    pub(super) fn drop_carried(&mut self, cx: &mut Context<Self>) {
        let Some(carried) = self.carried.take() else {
            return;
        };
        cx.notify();
        if carried.goes {
            // Two that are alike have changed places, or it is where it was.
            self.history.drop_empty(&self.board);
            self.picked = None;
            self.changed(cx);
        } else if carried.row {
            self.tap_in_row(carried.shot, cx);
        }
    }

    pub(super) fn begin_pull(&mut self, at: Point<Pixels>) {
        self.pull = Some(Pull {
            from: at,
            was: film::long(self.board.shot(self.slot.shot)),
            goes: false,
        });
    }

    /// Farther to the right it is longer.
    pub(super) fn move_pull(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(pull) = &mut self.pull else {
            return;
        };
        let x = f32::from(at.x - pull.from.x);
        let first = !pull.goes && x.abs() > STILL;
        pull.goes |= first;
        let (goes, was) = (pull.goes, pull.was);
        if first {
            self.keep(cx);
        }
        if goes {
            self.board.shot_mut(self.slot.shot).time = pulled(was, x / SECOND);
            self.refill(cx);
            cx.notify();
        }
    }

    /// True when it was only tapped, and not to close what was open.
    pub(super) fn drop_pull(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(pull) = self.pull.take() else {
            return false;
        };
        if pull.goes {
            self.history.drop_empty(&self.board);
            self.changed(cx);
        }
        !pull.goes && self.shut != Some(Card::Time)
    }

    /// What was dragged is as it was before.
    pub(super) fn undrag(&mut self, cx: &mut Context<Self>) {
        let carried = self.carried.take().filter(|c| c.goes);
        let pulled = self.pull.take().is_some_and(|p| p.goes);
        if carried.is_none() && !pulled {
            return;
        }
        self.history.drop_last(&mut self.board);
        self.rematch();
        if let Some(carried) = carried {
            self.see_as(carried.was, cx);
        }
        self.changed(cx);
    }

    /// The shot goes before another one, by its number now.
    fn put_before(&mut self, shot: usize, before: usize, cx: &mut Context<Self>) {
        let used = self.board.used();
        if before == shot || before == shot + 1 || shot >= used && before >= used {
            return;
        }
        self.settle(cx);
        self.keep(cx);
        let to = self.board.carry(shot, before);
        // Two that are alike have changed places.
        self.history.drop_empty(&self.board);
        self.reordered(to, cx);
        let (was, is) = (self.board.number(shot), self.board.number(to));
        self.say(
            trf!("镜头 {was} 现在是镜头 {is}", "Shot {was} is now Shot {is}"),
            cx,
        );
    }

    /// The shots have another order, and this one is worked on.
    fn reordered(&mut self, shot: usize, cx: &mut Context<Self>) {
        self.picked = None;
        self.rematch();
        self.changed(cx);
        self.go(Slot { shot, last: false }, cx);
    }

    /// One place on, or back.
    pub(super) fn shift_shot(&mut self, back: bool, cx: &mut Context<Self>) {
        let shot = self.slot.shot;
        if shot >= self.board.used() {
            self.say(tr!("这一格还空着", "This shot is still empty"), cx);
        } else if back && shot == 0 {
            self.say(tr!("已经是第一格了", "This is already the first shot"), cx);
        } else if !back && shot + 1 >= self.board.used() {
            self.say(tr!("已经是最后一格了", "This is already the last shot"), cx);
        } else {
            self.put_before(shot, if back { shot - 1 } else { shot + 2 }, cx);
        }
    }

    fn full(&mut self, cx: &mut Context<Self>) -> bool {
        let full = self.board.used() >= SHOTS;
        if full {
            self.say(
                trf!(
                    zh: ("最多 {SHOTS} 格"),
                    en: ("The limit is {}", lang::count(SHOTS, "shot", "shots"))
                ),
                cx,
            );
        }
        full
    }

    /// An empty shot after this one.
    pub(super) fn insert_shot(&mut self, cx: &mut Context<Self>) {
        self.settle(cx);
        let next = self.slot.shot + 1;
        if next >= self.board.used() {
            // There is an empty one.
            return self.go_new(cx);
        }
        if !self.full(cx) {
            self.keep(cx);
            self.board.insert(next, Arc::default());
            self.reordered(next, cx);
        }
    }

    /// The shot once more, after itself.
    pub(super) fn double_shot(&mut self, cx: &mut Context<Self>) {
        self.settle(cx);
        let shot = self.slot.shot;
        if self.board.shot(shot).blank() {
            return self.say(tr!("这一格还空着", "This shot is still empty"), cx);
        }
        if !self.full(cx) {
            self.keep(cx);
            self.board.double(shot);
            self.reordered(shot + 1, cx);
        }
    }

    /// The last picture of the shot begins as its first one, to be drawn on. Arrows and frames say how it gets there, so they
    /// stay where they are.
    pub(super) fn last_from_first(&mut self, cx: &mut Context<Self>) {
        self.settle(cx);
        let shot = self.slot.shot;
        let (first, last) = (self.board.shot(shot).first.bare(), true);
        if first.blank() {
            return self.say(
                tr!(
                    "首帧还空着，先画首帧",
                    "The first frame is still empty. Draw it first."
                ),
                cx,
            );
        }
        let slot = Slot { shot, last };
        let new = self.board.picture(slot).blank();
        self.edit(slot, cx, |picture| *picture = first);
        self.go(slot, cx);
        self.say(
            if new {
                tr!("首帧已经复制到尾帧，在上面改就行", "The first frame was copied to the last frame. Change it there.")
            } else {
                tr!("尾帧换成了首帧的画，按 Ctrl+Z 拿回原来的", "The last frame now has the drawing of the first. Press Ctrl+Z to bring the old one back.")
            },
            cx,
        );
    }

    /// The shot has only one picture.
    pub(super) fn no_last(&mut self, cx: &mut Context<Self>) {
        let shot = self.slot.shot;
        if !self.board.shot(shot).last.blank() {
            self.edit_shot(cx, |shot| shot.last = Arc::default());
            self.say(
                tr!(
                    "尾帧拿掉了，按 Ctrl+Z 拿回来",
                    "The last frame was removed. Press Ctrl+Z to bring it back."
                ),
                cx,
            );
        }
        self.go(Slot { shot, last: false }, cx);
    }

    pub(super) fn remove_shot(&mut self, cx: &mut Context<Self>) {
        self.settle(cx);
        let shot = self.slot.shot;
        if shot >= self.board.used() {
            return self.say(tr!("这一格还空着", "This shot is still empty"), cx);
        }
        self.keep(cx);
        self.board.remove(shot);
        // After the last one is gone the one before is there, and not an empty one.
        let next = shot.min(self.board.used().saturating_sub(1));
        self.reordered(next, cx);
        let said = trf!(
            "删掉了镜头 {}，按 Ctrl+Z 拿回来",
            "Shot {} was deleted. Press Ctrl+Z to bring it back.",
            self.board.number(shot)
        );
        self.say(said, cx);
    }
}
