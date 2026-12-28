//! What is done with things that are there already: marks are picked, moved and taken away, and shots change their order.

use super::*;
use crate::board::Note;
use crate::sheet::Rule;

/// A mark that is held.
pub(super) struct Held {
    area: Area,
    /// Where in the picture it was taken.
    from: Dot,
    /// The middle of the mark, before.
    middle: (f32, f32),
    pub by: (f32, f32),
    /// It has moved. A hand that only pressed is not quite still.
    goes: bool,
    /// It was picked before the press.
    again: bool,
}

/// A shot that is held.
pub(super) struct Carried {
    pub shot: usize,
    from: Point<Pixels>,
    pub at: Point<Pixels>,
    /// Before which shot of the page it goes, once it has moved.
    pub to: Option<(usize, Rule)>,
}

/// How far, in the window, the hand goes before what it holds does.
const STILL: f32 = 5.;

impl Desk {
    // The marks.

    /// How wide a note is.
    pub(super) fn wide(note: &Note, cx: &App) -> f32 {
        let letters = note.text.chars().map(|c| canvas::letter(c, cx));
        letters.sum::<f32>() * note.size
    }

    /// The mark that is meant by a press. The last one lies on top.
    pub(super) fn mark_at(&self, slot: Slot, area: Area, at: Dot, cx: &App) -> Option<usize> {
        if !self.shows().marks {
            return None;
        }
        let off = (8. / self.view.k * WIDE / area.w).clamp(4., 60.);
        let marks = &self.board.picture(slot).marks;
        marks
            .iter()
            .rposition(|m| marks::meant(m, at, off, |note| Self::wide(note, cx)))
    }

    /// Picks what is there, and holds it.
    pub(super) fn pick(&mut self, slot: Slot, area: Area, at: Dot, cx: &mut Context<Self>) {
        let found = self.mark_at(slot, area, at, cx).map(|n| (slot, n));
        let again = found.is_some() && found == self.picked;
        self.picked = found;
        self.held = found.map(|(_, n)| {
            let mark = &self.board.picture(slot).marks[n];
            let a = marks::area(mark, |note| Self::wide(note, cx));
            Held {
                area,
                from: at,
                middle: (a.x + a.w / 2., a.y + a.h / 2.),
                by: (0., 0.),
                goes: false,
                again,
            }
        });
        cx.notify();
    }

    /// It is moved with the hand, but not so far that its middle is out of the picture.
    pub(super) fn move_held(&mut self, at: Point<Pixels>) {
        let Some(area) = self.held.as_ref().map(|h| h.area) else {
            return;
        };
        let dot = self.dot(at, area, 0.);
        let near = STILL / self.view.k * WIDE / area.w;
        let half = WIDE / self.board.ratio() / 2.;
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

    /// It is let go. Gives a note that was only pressed once more, for that is to be written in.
    pub(super) fn drop_held(&mut self, cx: &mut Context<Self>) -> Option<(Slot, usize)> {
        let (held, (slot, n)) = (self.held.take()?, self.picked?);
        let mark = self.board.picture(slot).marks.get(n)?.clone();
        if !held.goes {
            let note = matches!(*mark, Mark::Words(_));
            return (held.again && note).then_some((slot, n));
        }
        self.keep(cx);
        self.board.picture_mut(slot).marks[n] = Arc::new(marks::moved(&mark, held.by));
        self.changed(cx);
        None
    }

    /// Shows or hides one of the kinds of things in a picture.
    pub(super) fn show_part(&mut self, which: fn(&mut Show) -> &mut bool, on: bool) {
        *which(&mut self.show) = on;
        // What is not seen is not picked.
        self.picked = self.picked.filter(|_| self.show.marks);
    }

    pub(super) fn remove_picked(&mut self, cx: &mut Context<Self>) {
        self.settle(cx);
        let Some((slot, n)) = self.picked.take() else {
            return;
        };
        if n < self.board.picture(slot).marks.len() {
            self.keep(cx);
            self.board.picture_mut(slot).marks.remove(n);
            self.changed(cx);
        }
    }

    // The shots.

    /// The shot or the text at a place beside the pictures. False when there is none.
    pub(super) fn press_beside(
        &mut self,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let sheet = self.sheet();
        let (x, y) = self.on_page(at);
        let first = self.page * sheet.shots.len();
        let slot = |n| Slot {
            shot: first + n,
            last: false,
        };
        if let Some(n) = sheet.grips.iter().position(|g| g.has(x, y)) {
            self.go(slot(n), cx);
            self.carried = Some(Carried {
                shot: first + n,
                from: at,
                at,
                to: None,
            });
            return true;
        }
        let Some((_, n, what)) = sheet.fields.iter().find(|f| f.0.has(x, y)) else {
            return false;
        };
        if self.slot.shot != first + n {
            self.go(slot(*n), cx);
        }
        self.focus_field(*what, window, cx);
        true
    }

    pub(super) fn move_carried(&mut self, at: Point<Pixels>) {
        if self.carried.is_none() {
            return;
        }
        let (x, y) = self.on_page(at);
        let to = self.sheet().between(x, y);
        if let Some(carried) = &mut self.carried {
            carried.at = at;
            let off = at - carried.from;
            let far = f32::from(off.x).hypot(f32::from(off.y)) > STILL;
            if far || carried.to.is_some() {
                carried.to = Some(to);
            }
        }
    }

    pub(super) fn drop_carried(&mut self, cx: &mut Context<Self>) {
        let Some(carried) = self.carried.take() else {
            return;
        };
        cx.notify();
        if let Some((n, _)) = carried.to {
            let first = self.page * self.sheet().shots.len();
            self.put_before(carried.shot, first + n, cx);
        }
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
        self.say(format!("镜头 {} 现在是镜头 {}", shot + 1, to + 1), cx);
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
            self.say("这个镜头还空着", cx);
        } else if back && shot == 0 {
            self.say("已经是第一个镜头了", cx);
        } else if !back && shot + 1 >= self.board.used() {
            self.say("已经是最后一个镜头了", cx);
        } else {
            self.put_before(shot, if back { shot - 1 } else { shot + 2 }, cx);
        }
    }

    fn full(&mut self, cx: &mut Context<Self>) -> bool {
        let full = self.board.used() >= SHOTS;
        if full {
            self.say(format!("最多 {SHOTS} 个镜头"), cx);
        }
        full
    }

    /// An empty shot after this one.
    pub(super) fn insert_shot(&mut self, cx: &mut Context<Self>) {
        self.settle(cx);
        let next = self.slot.shot + 1;
        if next >= self.board.used() {
            // There is an empty one.
            let next = next.min(SHOTS - 1);
            return self.go(
                Slot {
                    shot: next,
                    last: false,
                },
                cx,
            );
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
            return self.say("这个镜头还空着", cx);
        }
        if !self.full(cx) {
            self.keep(cx);
            let copy = self.board.shots[shot].clone();
            self.board.insert(shot + 1, copy);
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
            return self.say("首帧还空着，先画首帧", cx);
        }
        let slot = Slot { shot, last };
        let new = self.board.picture(slot).blank();
        self.edit(slot, cx, |picture| *picture = first);
        self.go(slot, cx);
        self.say(
            if new {
                "首帧已经复制到尾帧，在上面改就行"
            } else {
                "尾帧换成了首帧的画，按 Ctrl+Z 拿回原来的"
            },
            cx,
        );
    }

    pub(super) fn remove_shot(&mut self, cx: &mut Context<Self>) {
        self.settle(cx);
        let shot = self.slot.shot;
        if shot >= self.board.used() {
            return self.say("这个镜头还空着", cx);
        }
        self.keep(cx);
        self.board.remove(shot);
        self.reordered(shot, cx);
        let said = format!("删掉了镜头 {}，按 Ctrl+Z 拿回来", shot + 1);
        self.say(said, cx);
    }
}
