//! What is typed: what is known of a shot, in boxes that open where it stands, and notes in a picture, in a box on it.

mod theme {
    pub use crate::theme::{accent as blue, faint as ink3, selection, text as ink};
}
#[path = "../../../../shared/text_field.rs"]
mod field;

use gpui::{Entity, Focusable, Subscription};
use lang::Text;

use super::*;
use crate::board::{seconds, tenths, Note};
pub(super) use field::{Field, Said};

/// How large the box of a note is.
const NOTE: (f32, f32) = (260., 34.);

/// What of a shot is typed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum What {
    Time,
    Act,
    Say,
}

/// What the empty boxes say.
const ACT: Text = Text::new("这一格里发生什么", "What happens in this shot");
const SAY: Text = Text::new("谁说了什么，有什么声音", "Who says what, and what is heard");

const NOTE_HINT: Text = Text::new("写在画面上", "Write on the picture");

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
            time: make(What::Time, "2", None),
            act: make(What::Act, ACT.s(), Some(20.)),
            say: make(What::Say, SAY.s(), Some(20.)),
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
    /// The language is another one now. What was written in a board stays as it is.
    pub fn spoken(&mut self, cx: &mut Context<Self>) {
        for (field, hint) in self.hints() {
            field.update(cx, |f, _| f.hint(hint.s()));
        }
        // What was said a while ago goes, but not why something does not work.
        if !self.grave {
            (self.said, self.hush) = (SharedString::default(), None);
        }
        // Some of what is in the list takes more room, or less.
        self.list.remeasure();
        cx.notify();
    }

    /// What each box says in which there is nothing, of those that are there.
    pub(super) fn hints(&self) -> Vec<(Entity<Field>, Text)> {
        let Fields { act, say, .. } = &self.fields;
        let mut all = vec![(act.clone(), ACT), (say.clone(), SAY)];
        all.extend(self.note.as_ref().map(|n| (n.field.clone(), NOTE_HINT)));
        all.extend(self.paper_hint());
        all
    }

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
            Said::Enter => {
                self.card = None;
                return window.focus(&self.focus, cx);
            }
            Said::Files(paths) => {
                if let Some(path) = paths.first() {
                    self.refer_to(path.clone(), self.slot, cx);
                }
                return;
            }
            Said::Full => return self.say(tr!("太长了，放不下", "This is too long to fit"), cx),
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

    /// Before a step. What is being recorded is one of its own, while the shots are still where they were.
    pub(super) fn keep(&mut self, cx: &mut Context<Self>) {
        self.end_take(true, cx);
        self.end_typing(cx);
        self.history.keep(&self.board);
    }

    /// Opens the box where something of the shot is typed.
    pub(super) fn focus_field(&mut self, what: What, window: &mut Window, cx: &mut Context<Self>) {
        self.card = match what {
            What::Time => Some(Card::Time),
            _ if self.skin() == Skin::List => None,
            _ => Some(Card::Words),
        };
        let field = self.fields.of(what).clone();
        if what == What::Time {
            field.update(cx, |f, cx| f.select_all(cx));
        }
        window.focus(&field.focus_handle(cx), cx);
        cx.notify();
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
        let what = match (ALL.into_iter().find(focused), back) {
            (None, _) => {
                self.settle(cx);
                return window.focus(&self.focus, cx);
            }
            (Some(What::Time), _) | (Some(What::Say), true) => What::Act,
            (Some(What::Act), false) => What::Say,
            (Some(what), _) => {
                let to = self.slot.shot.checked_add_signed(if back { -1 } else { 1 });
                let Some(shot) = to.filter(|n| *n < self.count()) else {
                    return;
                };
                self.go(Slot { shot, last: false }, cx);
                match what {
                    What::Act => What::Say,
                    _ => What::Act,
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
        let field = cx.new(|cx| Field::new(NOTE_HINT.s(), 15., None, cx));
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
        (self.picked, self.card) = (None, None);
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
                size: LETTERS[self.widths[3]],
                color: INKS[self.color],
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
        let (w, h) = NOTE;
        let at = self.place(Area {
            x: note.at.x,
            y: note.at.y + self.sheet().h / 2.,
            w: 0.,
            h: 0.,
        });
        let room = self.bounds.size;
        let within = |v: Pixels, room: Pixels, own: f32| v.min(room - px(own)).max(px(0.));
        let left = within(at.origin.x - px(9.), room.width, w);
        let top = within(at.origin.y - px(h / 2.), room.height, h);
        Some(Bounds {
            origin: point(left, top),
            size: gpui::size(px(w), px(h)),
        })
    }
}
