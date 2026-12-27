//! The settings: which there are, what they are now, and what is told while they cannot be read or kept (02).
//!
//! [`file`] is their form on the disk, [`store`] does what is done to the files, and [`keeper`] does it on a thread of its
//! own. [`Settings`] is the side of the window: a change counts at once, and is kept as soon as the disk has it.

pub mod file;
pub mod keeper;
pub mod store;

use std::collections::BTreeMap;

use crate::words::{self, Word};
use keeper::{Answer, Ask};
use store::{Failure, NotCleared, State};

/// One setting. All are chosen from a list; each other module adds its own here.
#[derive(Debug)]
pub struct Item {
    pub key: &'static str,
    pub name: Word,
    pub what: Word,
    pub choices: &'static [Choice],
    pub default: usize,
}

#[derive(Debug)]
pub struct Choice {
    /// As it is in the file: JSON.
    pub raw: &'static str,
    pub name: Word,
}

/// The place of each setting in [`ITEMS`].
pub const APPEARANCE: usize = 0;
pub const INTERVAL: usize = 1;

pub static ITEMS: [Item; 2] = [
    Item {
        key: "appearance",
        name: words::APPEARANCE,
        what: words::APPEARANCE_WHAT,
        choices: &[
            Choice {
                raw: "\"system\"",
                name: words::APPEARANCE_SYSTEM,
            },
            Choice {
                raw: "\"light\"",
                name: words::APPEARANCE_LIGHT,
            },
            Choice {
                raw: "\"dark\"",
                name: words::APPEARANCE_DARK,
            },
        ],
        default: 0,
    },
    Item {
        key: "interval",
        name: words::INTERVAL,
        what: words::INTERVAL_WHAT,
        choices: &[
            Choice {
                raw: "1",
                name: words::INTERVAL_1,
            },
            Choice {
                raw: "2",
                name: words::INTERVAL_2,
            },
            Choice {
                raw: "5",
                name: words::INTERVAL_5,
            },
        ],
        default: 0,
    },
];

/// The seconds of each choice of [`INTERVAL`].
pub const SECONDS: [u64; 3] = [1, 2, 5];

/// Which choice each setting has, by its place in the items.
pub type Values = Vec<usize>;
pub type Changes = BTreeMap<usize, usize>;

pub fn defaults(items: &[Item]) -> Values {
    items.iter().map(|i| i.default).collect()
}

/// The settings as the window has them.
pub struct Settings {
    items: &'static [Item],
    /// What the store said last.
    pub state: State,
    /// Not in the file yet, and in force nevertheless.
    changes: Changes,
    /// Why the changes could not be kept, until they are.
    pub failure: Option<Failure>,
    /// The number of the last request to save, by which an older answer is known.
    serial: u64,
}

/// What the window has to tell about an answer.
#[derive(Debug, PartialEq, Eq)]
pub enum Tell {
    Nothing,
    /// Kept again, after it could not be.
    Saved,
    NotSaved,
    /// Read at last.
    Back,
    Chosen(Result<Option<String>, store::ChoiceFailure>),
    Reset(Result<(), Failure>),
    KeptCleared(Result<(), NotCleared>),
}

impl Settings {
    pub fn new(items: &'static [Item], state: State) -> Settings {
        Settings {
            items,
            state,
            changes: Changes::new(),
            failure: None,
            serial: 0,
        }
    }

    pub fn is_locked(&self) -> bool {
        !matches!(self.state, State::Ready(_))
    }

    /// What is kept of settings that could not be read.
    pub fn kept(&self) -> Option<&[String]> {
        match &self.state {
            State::Ready(ready) => ready.kept.as_deref(),
            State::Broken(broken) => broken.kept.as_deref(),
            State::Busy => None,
        }
    }

    /// The choice in force.
    pub fn value(&self, item: usize) -> usize {
        self.changes
            .get(&item)
            .copied()
            .unwrap_or_else(|| match &self.state {
                State::Ready(ready) => ready.values[item],
                _ => self.items[item].default,
            })
    }

    pub fn is_unsaved(&self, item: usize) -> bool {
        self.failure.is_some() && self.changes.contains_key(&item)
    }

    pub fn unsaved(&self) -> Vec<Word> {
        self.changes.keys().map(|i| self.items[*i].name).collect()
    }

    pub fn has_changes(&self) -> bool {
        !self.changes.is_empty()
    }

    fn next(&mut self) -> u64 {
        self.serial += 1;
        self.serial
    }

    /// Changes a setting, which counts from now on. What to ask of the keeper, unless they are locked.
    pub fn change(&mut self, item: usize, choice: usize) -> Option<Ask> {
        if self.is_locked() || choice >= self.items[item].choices.len() {
            return None;
        }
        self.changes.insert(item, choice);
        self.save()
    }

    /// To keep, once more, what is not kept.
    pub fn save(&mut self) -> Option<Ask> {
        if self.changes.is_empty() {
            return None;
        }
        Some(Ask::Save(self.next(), self.changes.clone(), self.heard()))
    }

    /// Back to what is kept (SM-REQ-210).
    pub fn drop_changes(&mut self) -> Ask {
        self.changes.clear();
        self.failure = None;
        // What is still answered is of what was dropped.
        self.next();
        Ask::Forget(self.heard())
    }

    /// How often the settings were written, as far as is known here.
    fn heard(&self) -> u64 {
        match &self.state {
            State::Ready(ready) => ready.writes,
            _ => 0,
        }
    }

    pub fn answer(&mut self, answer: Answer) -> Tell {
        let was_busy = matches!(self.state, State::Busy);
        match answer {
            Answer::State(state) => {
                self.state = state;
                if was_busy && !self.is_locked() {
                    return Tell::Back;
                }
                Tell::Nothing
            }
            Answer::Saved(serial, state, result) => {
                self.state = state;
                // A later change is on its way: that answer counts.
                if serial != self.serial {
                    return Tell::Nothing;
                }
                match result {
                    Ok(()) => {
                        self.changes.clear();
                        match self.failure.take() {
                            Some(_) => Tell::Saved,
                            None => Tell::Nothing,
                        }
                    }
                    Err(failure) => {
                        self.failure = Some(failure);
                        Tell::NotSaved
                    }
                }
            }
            Answer::Chosen(state, result) => {
                self.state = state;
                Tell::Chosen(result)
            }
            Answer::Reset(state, result) => {
                self.state = state;
                if result.is_ok() {
                    self.changes.clear();
                    self.failure = None;
                }
                Tell::Reset(result)
            }
            Answer::KeptCleared(state, result) => {
                self.state = state;
                Tell::KeptCleared(result)
            }
        }
    }

    /// Whether what stands here is what the person chose. While it is not, nothing may be removed because of it, such as
    /// history that is older than the default says (SM-REQ-218).
    pub fn are_the_persons(&self) -> bool {
        match &self.state {
            State::Ready(ready) => ready.invalid.is_empty() && !ready.lost,
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::store::{Ready, State};
    use super::*;

    fn ready() -> State {
        State::Ready(Ready {
            values: defaults(&ITEMS),
            ..Ready::default()
        })
    }

    fn with(item: usize, choice: usize) -> State {
        let mut values = defaults(&ITEMS);
        values[item] = choice;
        State::Ready(Ready {
            values,
            ..Ready::default()
        })
    }

    #[test]
    fn a_change_counts_at_once_and_stays_when_it_cannot_be_kept() {
        let mut settings = Settings::new(&ITEMS, ready());
        let Some(Ask::Save(serial, changes, _)) = settings.change(APPEARANCE, 2) else {
            panic!()
        };
        assert_eq!(changes, Changes::from([(APPEARANCE, 2)]));
        assert_eq!(settings.value(APPEARANCE), 2);
        assert!(!settings.is_unsaved(APPEARANCE));
        let answer = Answer::Saved(serial, ready(), Err(Failure::Full));
        assert_eq!(settings.answer(answer), Tell::NotSaved);
        assert_eq!(settings.value(APPEARANCE), 2);
        assert!(settings.is_unsaved(APPEARANCE) && !settings.is_unsaved(INTERVAL));
        // Again, with both.
        let Some(Ask::Save(serial, changes, _)) = settings.change(INTERVAL, 1) else {
            panic!()
        };
        assert_eq!(changes.len(), 2);
        let answer = Answer::Saved(serial, with(APPEARANCE, 2), Ok(()));
        assert_eq!(settings.answer(answer), Tell::Saved);
        assert!(!settings.has_changes() && settings.failure.is_none());
    }

    #[test]
    fn an_answer_to_an_older_request_does_not_take_a_later_change_back() {
        let mut settings = Settings::new(&ITEMS, ready());
        settings.change(APPEARANCE, 1);
        settings.change(APPEARANCE, 2);
        let older = Answer::Saved(1, with(APPEARANCE, 1), Ok(()));
        assert_eq!(settings.answer(older), Tell::Nothing);
        assert_eq!(settings.value(APPEARANCE), 2);
        assert!(settings.has_changes());
    }

    #[test]
    fn dropped_changes_leave_what_is_kept() {
        let mut settings = Settings::new(&ITEMS, with(APPEARANCE, 1));
        let Some(Ask::Save(serial, ..)) = settings.change(APPEARANCE, 2) else {
            panic!()
        };
        settings.answer(Answer::Saved(
            serial,
            with(APPEARANCE, 1),
            Err(Failure::Full),
        ));
        assert_eq!(settings.unsaved(), [words::APPEARANCE]);
        settings.drop_changes();
        assert_eq!(settings.value(APPEARANCE), 1);
        assert!(settings.save().is_none());
        let late = Answer::Saved(serial, with(APPEARANCE, 1), Err(Failure::Late));
        assert_eq!(settings.answer(late), Tell::Nothing);
        assert!(settings.failure.is_none());
    }

    #[test]
    fn locked_settings_do_not_change() {
        let mut settings = Settings::new(&ITEMS, State::Busy);
        assert!(settings.change(APPEARANCE, 1).is_none());
        assert_eq!(settings.value(APPEARANCE), 0);
        assert_eq!(
            settings.answer(Answer::State(with(APPEARANCE, 2))),
            Tell::Back
        );
        assert_eq!(settings.value(APPEARANCE), 2);
    }

    #[test]
    fn a_reset_that_fails_changes_nothing() {
        let mut settings = Settings::new(&ITEMS, with(APPEARANCE, 2));
        let told = settings.answer(Answer::Reset(with(APPEARANCE, 2), Err(Failure::Full)));
        assert_eq!(told, Tell::Reset(Err(Failure::Full)));
        assert_eq!(settings.value(APPEARANCE), 2);
        assert!(
            settings.failure.is_none(),
            "none of it counts for the time being"
        );
    }

    #[test]
    fn defaults_in_the_place_of_what_was_chosen_are_not_the_persons() {
        assert!(Settings::new(&ITEMS, ready()).are_the_persons());
        assert!(!Settings::new(&ITEMS, State::Busy).are_the_persons());
        let ready = |invalid, lost| {
            State::Ready(Ready {
                values: defaults(&ITEMS),
                invalid,
                lost,
                ..Ready::default()
            })
        };
        assert!(!Settings::new(&ITEMS, ready(vec![1], false)).are_the_persons());
        assert!(!Settings::new(&ITEMS, ready(vec![], true)).are_the_persons());
    }
}
