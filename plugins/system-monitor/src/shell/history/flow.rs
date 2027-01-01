//! What the person does to the history: how long it is, what is deleted of it, and a locked one that is begun anew. Each goes
//! step by step, and nothing is deleted that was not listed in the question that was answered (SM-REQ-1029 to 1035, 1040).

use gpui::{Context, SharedString, Window};

use super::super::saying::Saying;
use super::super::{Question, Shell};
use crate::history::said::{self, hours, size};
use crate::history::shelf::{Aside, Original};
use crate::history::talk::{Ask, Done, Fault, Held, Place, What};
use crate::originals::{Failure, KEPT};
use crate::settings::{ITEMS, KEEP, MINUTES};
use crate::words;

/// Why it is asked which would go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// The person has chosen this smaller range.
    Narrower(usize),
    /// They want to see what is too much for the range that counts.
    Over,
    All,
}

/// What the person is asked.
#[derive(Clone, Debug, PartialEq)]
pub enum Asked {
    Delete {
        number: u64,
        why: Why,
        held: Held,
        /// It is kept first, by its place among the ranges.
        sets: Option<usize>,
        /// Another one was listed before.
        is_again: bool,
        /// So many originals stay, whatever goes.
        originals: usize,
    },
    /// The oldest originals go, which is one but when some could not go before.
    Restart {
        oldest: Vec<Original>,
        count: usize,
        bytes: u64,
    },
    Originals(Vec<Original>),
}

/// What it is waited for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Doing {
    Holds {
        number: u64,
        why: Why,
        is_again: bool,
    },
    /// The range is kept, and then what is held goes, if there is any.
    Keeps {
        choice: usize,
        then: Option<(u64, Why)>,
    },
    Deletes(u64, Why),
    Restarts(u64),
    Clears(u64),
}

#[derive(Default)]
pub struct Flow {
    count: u64,
    doing: Option<Doing>,
}

impl Flow {
    fn next(&mut self) -> u64 {
        self.count += 1;
        self.count
    }
}

impl Asked {
    /// The title, what it is about, and what the button says that does it.
    pub fn words(&self) -> [SharedString; 3] {
        match self {
            Asked::Delete {
                why: Why::All,
                held,
                is_again,
                originals,
                ..
            } => {
                let [from, to, long, large] = said::stretch(&held.stretch);
                let mut what = vec![words::HISTORY_CLEAR_WHAT.with(&[&from, &to, &long, &large])];
                if *is_again {
                    what.insert(0, words::HISTORY_CHANGED_AGAIN.text());
                }
                if *originals > 0 {
                    let count = originals.to_string();
                    what.push(words::HISTORY_CLEAR_NOT_ORIGINALS.with(&[&count]));
                }
                [
                    words::HISTORY_CLEAR_ASK.text(),
                    said::join(&what, words::NEXT),
                    words::HISTORY_CLEAR_CONFIRM.with(&[&long]),
                ]
            }
            Asked::Delete {
                why,
                held,
                sets,
                is_again,
                ..
            } => {
                let [from, to, long, large] = said::stretch(&held.stretch);
                let stays = hours(held.stays);
                let what = [&from, &to, &long, &large, &stays].map(SharedString::as_str);
                let mut what = vec![words::HISTORY_DELETE_WHAT.with(&what)];
                if *is_again {
                    what.insert(0, words::HISTORY_CHANGED_AGAIN.text());
                }
                if let Some(choice) = sets {
                    let word = match why {
                        Why::Narrower(_) => words::HISTORY_DELETE_NARROWS,
                        _ => words::HISTORY_DELETE_SETS,
                    };
                    what.push(word.with(&[&ITEMS[KEEP].choices[*choice].name.text()]));
                }
                [
                    words::HISTORY_DELETE_ASK.text(),
                    said::join(&what, words::NEXT),
                    words::HISTORY_DELETE_CONFIRM.with(&[&long]),
                ]
            }
            Asked::Restart {
                oldest,
                count,
                bytes,
            } => {
                let names: Vec<_> = oldest.iter().map(|o| o.name.clone().into()).collect();
                let names = said::join(&names, words::AND);
                let large = size(oldest.iter().map(|o| o.bytes).sum());
                let (count, all) = (count.to_string(), size(*bytes));
                let many = oldest.len().to_string();
                let (what, confirm) = match oldest.len() {
                    1 => (
                        words::HISTORY_RESTART_WHAT.with(&[&names, &large, &count, &all]),
                        words::HISTORY_RESTART_CONFIRM.text(),
                    ),
                    _ => (
                        words::HISTORY_RESTART_WHAT_SOME
                            .with(&[&many, &names, &large, &count, &all]),
                        words::HISTORY_RESTART_CONFIRM_SOME.with(&[&many]),
                    ),
                };
                [words::HISTORY_RESTART_ASK.text(), what, confirm]
            }
            Asked::Originals(all) => {
                let bytes = all.iter().map(|o| o.bytes).sum();
                let parts = [all.len().to_string(), size(bytes).to_string()];
                [
                    words::HISTORY_ORIGINALS_ASK.text(),
                    words::HISTORY_ORIGINALS_CLEAR_WHAT.with(&[&parts[0], &parts[1]]),
                    words::HISTORY_ORIGINALS_CLEAR.text(),
                ]
            }
        }
    }
}

impl Shell {
    pub(in super::super) fn history_is_busy(&self) -> bool {
        self.history.flow.doing.is_some() || self.closing
    }

    fn word_of_history(&mut self, word: impl Into<Saying>, cx: &mut Context<Self>) {
        let word = word.into();
        self.read_news(&word.text());
        self.history.word = word;
        cx.notify();
    }

    pub(in super::super) fn switch_history(&mut self, choice: usize) {
        // As long as that is not known there may be one.
        let now = self.history.now.as_ref();
        let has_none = now.is_some_and(|n| n.place == Place::Ready && n.all.is_none());
        let ask = self.settings.switch_history(choice == 1, !has_none);
        self.keep(ask);
        self.tells_plan();
    }

    /// Another range. What is asked first, if anything, is what of the history would go (SM-REQ-1029).
    pub(in super::super) fn choose_range(&mut self, choice: usize, cx: &mut Context<Self>) {
        if self.history_is_busy() || self.settings.is_locked() {
            return;
        }
        self.history.word = Saying::default();
        let now = self.settings.plan().keep;
        let can_ask = self.may_read_history()
            && self
                .history
                .now
                .as_ref()
                .is_none_or(|n| matches!(n.place, Place::Ready | Place::Unread));
        // As long as nobody has chosen one, it is the one that is shown as chosen.
        let used = now.unwrap_or(MINUTES[self.settings.value(KEEP)]);
        let is_less = MINUTES[choice] < used;
        if now == Some(MINUTES[choice]) {
            return;
        }
        if is_less && can_ask {
            return self.hold_history(Why::Narrower(choice), false);
        }
        self.keep_range(choice, None, cx);
    }

    fn keep_range(&mut self, choice: usize, then: Option<(u64, Why)>, cx: &mut Context<Self>) {
        let ask = self.settings.change_firmly(KEEP, choice);
        if ask.is_none() {
            // It was locked meanwhile.
            if then.is_some() {
                self.asks_history(Ask::Release);
            }
            return self.word_of_history(words::LOCKED, cx);
        }
        self.history.flow.doing = Some(Doing::Keeps { choice, then });
        self.keep(ask);
    }

    /// The range is kept, or it cannot be, and then nothing goes and it stays what it was.
    pub(in super::super) fn range_kept(
        &mut self,
        result: Result<(), Failure>,
        cx: &mut Context<Self>,
    ) {
        let Some(Doing::Keeps { choice, then }) = self.history.flow.doing.take() else {
            return;
        };
        match (result, then) {
            (Ok(()), Some((number, why))) => {
                // The other process has to go by it before.
                self.tells_plan();
                self.history.flow.doing = Some(Doing::Deletes(number, why));
                self.asks_history(Ask::Delete(number, Some(MINUTES[choice])));
            }
            (Ok(()), None) => {
                let name = ITEMS[KEEP].choices[choice].name;
                let word = move || words::KEEP_SAVED.with(&[&name.text()]);
                self.word_of_history(Saying::of(word), cx);
            }
            (Err(why), then) => {
                if then.is_some() {
                    self.asks_history(Ask::Release);
                }
                let word = move || words::KEEP_NOT_SAVED.with(&[&why.why()]);
                self.word_of_history(Saying::of(word), cx);
            }
        }
    }

    fn hold_history(&mut self, why: Why, is_again: bool) {
        let number = self.history.flow.next();
        self.history.flow.doing = Some(Doing::Holds {
            number,
            why,
            is_again,
        });
        let what = match why {
            Why::Narrower(choice) => What::Over(MINUTES[choice]),
            Why::Over => What::Over(MINUTES[self.settings.value(KEEP)]),
            Why::All => What::All,
        };
        self.asks_history(Ask::Hold(number, what));
    }

    pub(super) fn look_at_what_is_over(&mut self) {
        if !self.history_is_busy() && !self.settings.is_locked() {
            self.history.word = Saying::default();
            self.hold_history(Why::Over, false);
        }
    }

    pub(super) fn clear_history(&mut self) {
        if !self.history_is_busy() {
            self.history.word = Saying::default();
            self.hold_history(Why::All, false);
        }
    }

    pub(super) fn history_held(
        &mut self,
        number: u64,
        held: Result<Option<Held>, Fault>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Doing::Holds {
            number: of,
            why,
            is_again,
        }) = self.history.flow.doing
        else {
            return;
        };
        if of != number {
            return;
        }
        self.history.flow.doing = None;
        match (held, why) {
            (Ok(Some(_)), _) if self.asking.is_some() || !self.shows_history() => {
                self.asks_history(Ask::Release);
            }
            (Ok(Some(held)), _) => {
                let sets = match why {
                    Why::Narrower(choice) => Some(choice),
                    Why::Over if self.settings.plan().keep.is_none() => {
                        Some(self.settings.value(KEEP))
                    }
                    _ => None,
                };
                let originals = self.history.now.as_ref().and_then(|n| n.originals.as_ref());
                let asked = Asked::Delete {
                    originals: originals.map_or(0, Vec::len),
                    number,
                    why,
                    held,
                    sets,
                    is_again,
                };
                self.ask(Question::History(asked), window, cx);
            }
            // There is none to ask about, or it cannot be told: those stay (SM-REQ-1029).
            (_, Why::Narrower(choice)) => self.keep_range(choice, None, cx),
            (Ok(None), Why::Over) => self.word_of_history(words::HISTORY_NOTHING_OVER, cx),
            (Ok(None), Why::All) => self.word_of_history(words::HISTORY_NOTHING, cx),
            (Err(fault), _) => self.word_of_history(Saying::of(move || fault_text(fault)), cx),
        }
    }

    /// The person agrees to what they were asked.
    pub(in super::super) fn history_confirmed(&mut self, asked: Asked, cx: &mut Context<Self>) {
        match asked {
            Asked::Delete {
                number,
                why,
                sets: Some(choice),
                ..
            } => self.keep_range(choice, Some((number, why)), cx),
            Asked::Delete { number, why, .. } => {
                let keep = match why {
                    Why::All => None,
                    _ => self.settings.plan().keep,
                };
                self.history.flow.doing = Some(Doing::Deletes(number, why));
                self.asks_history(Ask::Delete(number, keep));
            }
            Asked::Restart { oldest, .. } => {
                self.restart(oldest.into_iter().map(|o| o.name).collect());
            }
            Asked::Originals(_) => {
                let number = self.history.flow.next();
                self.history.flow.doing = Some(Doing::Clears(number));
                self.asks_history(Ask::ClearOriginals(number));
            }
        }
        cx.notify();
    }

    /// The question went without that.
    pub(in super::super) fn history_not_confirmed(&mut self, asked: &Asked) {
        if let Asked::Delete { .. } = asked {
            self.asks_history(Ask::Release);
        }
    }

    /// Nobody is asked about a history that is locked (SM-EDGE-1009).
    pub(super) fn history_was_locked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let asking = self.asking.as_ref().map(|a| &a.question);
        if let Some(Question::History(Asked::Delete { .. })) = asking {
            self.settle(window, cx);
            self.word_of_history(words::HISTORY_NOT_LOCKED, cx);
        }
    }

    pub(super) fn restart_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.history_is_busy() {
            return;
        }
        let originals = self.history.now.as_ref().and_then(|n| n.originals.as_ref());
        let originals = originals.map_or(&[][..], |all| all);
        match Aside::will_drop(originals) {
            [] => self.restart(Vec::new()),
            oldest => {
                let asked = Asked::Restart {
                    oldest: oldest.to_vec(),
                    count: originals.len(),
                    bytes: originals.iter().map(|o| o.bytes).sum(),
                };
                self.ask(Question::History(asked), window, cx);
            }
        }
    }

    fn restart(&mut self, agreed: Vec<String>) {
        let number = self.history.flow.next();
        self.history.flow.doing = Some(Doing::Restarts(number));
        self.asks_history(Ask::Restart(number, agreed));
    }

    pub(super) fn clear_history_originals(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let originals = self.history.now.as_ref().and_then(|n| n.originals.clone());
        let originals = originals.filter(|_| !self.history_is_busy());
        if let Some(all) = originals {
            self.ask(Question::History(Asked::Originals(all)), window, cx);
        }
    }

    pub(super) fn history_done(
        &mut self,
        number: u64,
        done: Result<Done, Fault>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let doing = self.history.flow.doing;
        let is_it = |of: &Doing| match *of {
            Doing::Deletes(of, _) | Doing::Restarts(of) | Doing::Clears(of) => of == number,
            Doing::Holds { .. } | Doing::Keeps { .. } => false,
        };
        let Some(doing) = doing.filter(is_it) else {
            return;
        };
        self.history.flow.doing = None;
        let word = match (done, doing) {
            // It is listed once more, as it is now.
            (Err(Fault::Changed), Doing::Deletes(_, why)) => {
                let again = match why {
                    Why::All => Why::All,
                    _ => Why::Over,
                };
                self.word_of_history(words::HISTORY_CHANGED, cx);
                return self.hold_history(again, true);
            }
            (Err(Fault::Changed), Doing::Restarts(_)) => {
                // There are other originals than before.
                self.asks_history(Ask::Look { again: true });
                words::HISTORY_CHANGED_ORIGINALS.into()
            }
            (Ok(Done::Deleted { .. }), Doing::Deletes(_, Why::All)) => {
                words::HISTORY_CLEARED.into()
            }
            (Ok(Done::Deleted { gone, stay }), _) => {
                Saying::of(move || words::HISTORY_DELETED.with(&[&hours(gone), &hours(stay)]))
            }
            (Ok(Done::Restarted(original, left)), _) => {
                let place = format!(r"{}\{KEPT}\{}", self.shown_as, original.name);
                Saying::of(move || {
                    let done = words::HISTORY_RESTARTED.with(&[&place, &size(original.bytes)]);
                    let left = left.map(|why| words::HISTORY_RESTARTED_LEFT.with(&[&why.why()]));
                    left.map_or(done.clone(), |left| said::join(&[done, left], words::NEXT))
                })
            }
            (Ok(Done::Cleared), _) => words::HISTORY_ORIGINALS_CLEARED.into(),
            (Err(fault), _) => Saying::of(move || fault_text(fault)),
        };
        let _ = window;
        self.word_of_history(word, cx);
    }
}

fn fault_text(of: Fault) -> SharedString {
    match of {
        Fault::Changed => words::HISTORY_CHANGED.text(),
        Fault::Locked => words::HISTORY_NOT_LOCKED.text(),
        Fault::Busy(why) => words::HISTORY_NOT_BUSY.with(&[&why.why()]),
        Fault::Left(left, why) => words::HISTORY_LEFT.with(&[&hours(left), &why.why()]),
        Fault::NotKept(why) => words::HISTORY_NOT_RESTARTED.with(&[&why.why()]),
        Fault::Originals((Some(left), why)) => {
            words::HISTORY_ORIGINALS_LEFT.with(&[&left.to_string(), &why.why()])
        }
        Fault::Originals((None, why)) => words::HISTORY_ORIGINALS_NOT.with(&[&why.why()]),
    }
}
