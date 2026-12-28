//! What is typed: what is known of a shot, in boxes beside the page, and notes in a picture, in a box on it.

mod theme {
    pub use crate::theme::{accent as blue, faint as ink3, selection, text as ink};
}
#[path = "../../../../shared/text_field.rs"]
mod field;

use gpui::{Entity, Focusable, Subscription};

use super::*;
use crate::board::{seconds, tenths, Note};
use crate::sheet::What;
pub(super) use field::{Field, Said};

/// How large the box of a note is.
pub(super) const NOTE: (f32, f32) = (260., 34.);

/// In the order they are gone through.
const ALL: [What; 3] = [What::Time, What::Act, What::Say];

pub(super) struct Fields {
    pub time: Entity<Field>,
    pub act: Entity<Field>,
    pub say: Entity<Field>,
}

impl Fields {
    pub fn new(window: &mut Window, cx: &mut Context<Desk>) -> Fields {
        let mut make = |what, hint, lines| {
            let field = cx.new(|cx| Field::new(hint, 13., lines, cx));
            cx.subscribe_in(&field, window, move |desk, _, said, window, cx| {
                desk.typed(what, said, window, cx);
            })
            .detach();
            let focus = field.focus_handle(cx);
            cx.on_focus_out(&focus, window, |desk, _, _, cx| {
                desk.end_typing(cx);
                // What was no time is gone.
                desk.refill(cx);
            })
            .detach();
            field
        };
        Fields {
            time: make(What::Time, "–", None),
            act: make(What::Act, "这一格里发生什么", Some(20.)),
            say: make(What::Say, "谁说了什么，有什么声音", Some(20.)),
        }
    }

    fn of(&self, what: What) -> &Entity<Field> {
        match what {
            What::Time => &self.time,
            What::Act => &self.act,
            What::Say => &self.say,
        }
    }
}

/// A note that is being written.
pub(super) struct Writing {
    slot: Slot,
    at: Dot,
    /// Which mark of the picture it is, if it is there already.
    pub old: Option<usize>,
    pub field: Entity<Field>,
    _told: [Subscription; 2],
}

impl Writing {
    /// It is in place of this mark.
    pub fn hides(&self, slot: Slot, n: usize) -> bool {
        self.slot == slot && self.old == Some(n)
    }
}

impl Desk {
    // The shot.

    /// The boxes have what is known of the shot. Those that have it already are left alone, with their carets.
    pub(super) fn refill(&mut self, cx: &mut Context<Self>) {
        let shot = self.board.shot(self.slot.shot);
        let time = match shot.time {
            0 => String::new(),
            time => seconds(time),
        };
        let same = tenths(self.fields.time.read(cx).text()) == Some(shot.time);
        if !same {
            self.fields.time.update(cx, |f, cx| f.set(&time, cx));
        }
        for (field, text) in [(&self.fields.act, &shot.act), (&self.fields.say, &shot.say)] {
            if field.read(cx).text() != text {
                field.update(cx, |f, cx| f.set(text, cx));
            }
        }
    }

    fn typed(&mut self, what: What, said: &Said, window: &mut Window, cx: &mut Context<Self>) {
        match said {
            Said::Changed => {}
            Said::Enter => return self.next_field(false, window, cx),
            Said::Files(paths) => {
                if let Some(path) = paths.first() {
                    self.refer_to(path.clone(), self.slot, cx);
                }
                return;
            }
            Said::Full => return self.say("太长了，放不下", cx),
        }
        let n = self.slot.shot;
        let text = self.fields.of(what).read(cx).text().to_string();
        let mut shot = self.board.shot(n).clone();
        match what {
            // Half a number is not one yet.
            What::Time => match tenths(&text) {
                Some(time) => shot.time = time,
                None => return,
            },
            What::Act => shot.act = text,
            What::Say => shot.say = text,
        }
        if shot == *self.board.shot(n) {
            return;
        }
        // All that is typed in one go is one step.
        if self.typing != Some((n, what)) {
            self.keep(cx);
            self.typing = Some((n, what));
        }
        *self.board.shot_mut(n) = shot;
        self.changed(cx);
    }

    /// What was typed is a step, unless all is as it was before. The boxes forget it: from here on the board takes it back,
    /// and what is typed next may be of another shot.
    pub(super) fn end_typing(&mut self, cx: &mut Context<Self>) {
        if self.typing.take().is_some() {
            self.history.drop_empty(&self.board);
        }
        for what in ALL {
            self.fields.of(what).update(cx, |f, _| f.forget());
        }
    }

    /// Before a step.
    pub(super) fn keep(&mut self, cx: &mut Context<Self>) {
        self.end_typing(cx);
        self.history.keep(&self.board);
    }

    pub(super) fn focus_field(&mut self, what: What, window: &mut Window, cx: &mut Context<Self>) {
        let focus = self.fields.of(what).focus_handle(cx);
        window.focus(&focus, cx);
    }

    /// Whether something that is typed goes into a box.
    pub(super) fn writes(&self, window: &Window, cx: &App) -> bool {
        let note = self.note.as_ref().map(|n| &n.field);
        let mut all = ALL.iter().map(|w| self.fields.of(*w)).chain(note);
        all.any(|f| f.focus_handle(cx).is_focused(window))
    }

    /// From one box to the next, and from the last one to the next shot.
    pub(super) fn next_field(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let focused = |w: &What| self.fields.of(*w).focus_handle(cx).is_focused(window);
        let Some(n) = ALL.iter().position(focused) else {
            self.settle(cx);
            return window.focus(&self.focus, cx);
        };
        let what = match n.checked_add_signed(if back { -1 } else { 1 }) {
            Some(n) if n < ALL.len() => ALL[n],
            next => {
                let forward = next.is_some();
                let shot = self.slot.shot;
                let slot = Slot {
                    shot: if forward {
                        shot + 1
                    } else {
                        shot.saturating_sub(1)
                    },
                    last: false,
                };
                if slot.shot == shot || self.board.layout.cell(slot) >= self.count() {
                    return;
                }
                self.go(slot, cx);
                if forward {
                    ALL[0]
                } else {
                    ALL[ALL.len() - 1]
                }
            }
        };
        self.focus_field(what, window, cx);
    }

    // The notes.

    /// Opens a box for a note, or for one that is there.
    pub(super) fn write_note(
        &mut self,
        slot: Slot,
        at: Dot,
        old: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settle(cx);
        let field = cx.new(|cx| Field::new("写在画面上", 15., None, cx));
        let mark = old.and_then(|n| self.board.picture(slot).marks.get(n));
        let at = match mark.map(|m| &**m) {
            Some(Mark::Words(note)) => {
                field.update(cx, |f, cx| f.set(&note.text, cx));
                note.at
            }
            _ => at,
        };
        let focus = field.focus_handle(cx);
        let told = cx.subscribe_in(&field, window, |desk, _, said, window, cx| {
            if *said == Said::Enter {
                desk.settle(cx);
                window.focus(&desk.focus, cx);
            }
        });
        let me = field.entity_id();
        let left = cx.on_focus_out(&focus, window, move |desk, _, _, cx| {
            if desk
                .note
                .as_ref()
                .is_some_and(|n| n.field.entity_id() == me)
            {
                desk.end_note(cx);
            }
        });
        window.focus(&focus, cx);
        self.note = Some(Writing {
            slot,
            at,
            old,
            field,
            _told: [told, left],
        });
        self.picked = None;
        cx.notify();
    }

    /// What was written is in the picture from now on. One without any text is no note.
    pub(super) fn end_note(&mut self, cx: &mut Context<Self>) {
        let Some(note) = self.note.take() else {
            return;
        };
        cx.notify();
        let text = note.field.read(cx).text().trim().to_string();
        let marks = &self.board.picture(note.slot).marks;
        let old = note.old.filter(|n| *n < marks.len());
        let mark = match old.map(|n| &*marks[n]) {
            Some(Mark::Words(old)) if old.text == text => return,
            Some(Mark::Words(old)) => Note {
                text,
                ..old.clone()
            },
            _ if text.is_empty() => return,
            _ => Note {
                at: note.at,
                text,
                size: LETTERS[self.widths[2]],
                color: INKS[self.colors[1]],
            },
        };
        self.keep(cx);
        let marks = &mut self.board.picture_mut(note.slot).marks;
        match old {
            Some(n) if mark.text.is_empty() => {
                marks.remove(n);
            }
            Some(n) => marks[n] = Arc::new(Mark::Words(mark)),
            None => marks.push(Arc::new(Mark::Words(mark))),
        }
        self.changed(cx);
    }

    /// Where the box is in the window.
    pub(super) fn note_place(&self) -> Option<Bounds<Pixels>> {
        let note = self.note.as_ref()?;
        let area = self.area(note.slot)?;
        let k = area.w / WIDE;
        let (x, y) = (area.x + note.at.x * k, area.y + area.h / 2. + note.at.y * k);
        let (w, h) = NOTE;
        let v = self.view;
        let room = self.bounds.size;
        let within = |v: f32, room: Pixels, own: f32| v.min(f32::from(room) - own).max(0.);
        let left = within(v.x + x * v.k - 9., room.width, w);
        let top = within(v.y + y * v.k - h / 2., room.height, h);
        Some(Bounds {
            origin: self.bounds.origin + point(px(left), px(top)),
            size: gpui::size(px(w), px(h)),
        })
    }
}
