//! The settings: which there are, what they are now, and what is told while they cannot be read or kept (02).
//!
//! [`file`] is their form on the disk, [`store`] does what is done to the files, and [`keeper`] does it on a thread of its
//! own. [`Settings`] is the side of the window: a change counts at once, and is kept as soon as the disk has it.

pub mod file;
pub mod keeper;
pub mod store;

use std::collections::BTreeMap;

use crate::history::talk::Plan;
use crate::keys::CHOICES;
use crate::links::table as links;
use crate::processes::field::{Field, COLUMNS};
use crate::processes::table::{How, View};
use crate::services::table as services;
use crate::words::{self, Word};
use keeper::{Answer, Ask};
use store::{Failure, NotCleared, Ready, State};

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
pub const VIEW: usize = 2;
pub const SORT: usize = 3;
pub const ORDER: usize = 4;
/// How long the curves are, and whether there is one for each logical processor.
pub const RANGE: usize = 5;
pub const EACH: usize = 6;
/// By what the services and the connections are in order.
pub const SERVICES_SORT: usize = 7;
pub const SERVICES_ORDER: usize = 8;
pub const LINKS_SORT: usize = 9;
pub const LINKS_ORDER: usize = 10;
/// The combination of keys that brings the window up, or that there is none.
pub const SHORTCUT: usize = 11;
/// Whether what the computer does is written down (10), and how much of that stays.
pub const HISTORY: usize = 12;
pub const KEEP: usize = 13;
/// Whether the person was told about the service and asked for it. It is not among those that are shown.
pub const READER_ASKED: usize = 14;
const READER_ASKED_KEY: &str = "administrator_asked";
/// Whether the service is listened to, for what Windows tells an administrator only (C20).
pub const ADMINISTRATOR: usize = 15;
/// Of the columns that can be left out, which are all but the first of [`COLUMNS`]: one after the other.
pub const COLUMN: usize = 16;
/// How the keys of those begin.
const COLUMN_KEY: &str = "processes_show_";

pub static ITEMS: [Item; 38] = [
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
    Item {
        key: "processes_view",
        name: words::VIEW,
        what: words::VIEW_WHAT,
        choices: &[
            Choice {
                raw: "\"groups\"",
                name: words::VIEW_GROUPS,
            },
            Choice {
                raw: "\"list\"",
                name: words::VIEW_LIST,
            },
            Choice {
                raw: "\"tree\"",
                name: words::VIEW_TREE,
            },
        ],
        default: 0,
    },
    Item {
        key: "processes_sort",
        name: words::SORT,
        what: words::SORT_WHAT,
        choices: &[
            by("\"name\"", Field::Name),
            by("\"pid\"", Field::Pid),
            by("\"processor\"", Field::Processor),
            by("\"memory\"", Field::Private),
            by("\"moved\"", Field::Moved),
            by("\"network\"", Field::Traffic),
            by("\"cards\"", Field::Cards),
            by("\"video\"", Field::Video),
            by("\"engine\"", Field::Engine),
            by("\"card0\"", Field::OfCard(0)),
            by("\"card1\"", Field::OfCard(1)),
            by("\"card2\"", Field::OfCard(2)),
            by("\"card3\"", Field::OfCard(3)),
            by("\"shared\"", Field::Borrowed),
            by("\"title\"", Field::Title),
            by("\"path\"", Field::Path),
            by("\"account\"", Field::Account),
            by("\"parent\"", Field::Parent),
            by("\"created\"", Field::Created),
            by("\"threads\"", Field::Threads),
            by("\"description\"", Field::Description),
            by("\"company\"", Field::Company),
            by("\"integrity\"", Field::Integrity),
        ],
        default: 2,
    },
    Item {
        key: "processes_order",
        name: words::ORDER,
        what: words::ORDER_WHAT,
        choices: &ORDERS,
        default: 0,
    },
    Item {
        key: "performance_range",
        name: words::RANGE,
        what: words::RANGE_WHAT,
        choices: &[
            Choice {
                raw: "1",
                name: words::RANGE_1,
            },
            Choice {
                raw: "10",
                name: words::RANGE_10,
            },
        ],
        default: 0,
    },
    Item {
        key: "performance_processors",
        name: words::EACH,
        what: words::EACH_WHAT,
        choices: &[
            Choice {
                raw: "\"all\"",
                name: words::EACH_ALL,
            },
            Choice {
                raw: "\"each\"",
                name: words::EACH_ONE,
            },
        ],
        default: 0,
    },
    Item {
        key: "services_sort",
        name: words::SERVICES_SORT,
        what: words::SERVICES_SORT_WHAT,
        choices: &[
            Choice {
                raw: "\"display\"",
                name: services::Field::Display.name(),
            },
            Choice {
                raw: "\"name\"",
                name: services::Field::Name.name(),
            },
            Choice {
                raw: "\"state\"",
                name: services::Field::State.name(),
            },
            Choice {
                raw: "\"start\"",
                name: services::Field::Start.name(),
            },
            Choice {
                raw: "\"pid\"",
                name: services::Field::Pid.name(),
            },
            Choice {
                raw: "\"process\"",
                name: services::Field::Process.name(),
            },
        ],
        default: 0,
    },
    Item {
        key: "services_order",
        name: words::SERVICES_ORDER,
        what: words::ORDER_WHAT,
        choices: &ORDERS,
        default: 1,
    },
    Item {
        key: "links_sort",
        name: words::LINKS_SORT,
        what: words::LINKS_SORT_WHAT,
        choices: &[
            Choice {
                raw: "\"process\"",
                name: links::Field::Process.name(),
            },
            Choice {
                raw: "\"pid\"",
                name: links::Field::Pid.name(),
            },
            Choice {
                raw: "\"protocol\"",
                name: links::Field::Protocol.name(),
            },
            Choice {
                raw: "\"local\"",
                name: links::Field::Local.name(),
            },
            Choice {
                raw: "\"remote\"",
                name: links::Field::Remote.name(),
            },
            Choice {
                raw: "\"state\"",
                name: links::Field::State.name(),
            },
            Choice {
                raw: "\"received\"",
                name: links::Field::Received.name(),
            },
            Choice {
                raw: "\"sent\"",
                name: links::Field::Sent.name(),
            },
            Choice {
                raw: "\"speed\"",
                name: links::Field::Speed.name(),
            },
        ],
        default: links::ORDERS.len() - 1,
    },
    Item {
        key: "links_order",
        name: words::LINKS_ORDER,
        what: words::ORDER_WHAT,
        choices: &ORDERS,
        default: 0,
    },
    Item {
        key: "shortcut",
        name: words::SHORTCUT,
        what: words::SHORTCUT_WHAT,
        choices: &CHOICES,
        default: 0,
    },
    Item {
        key: "history",
        name: words::HISTORY,
        what: words::HISTORY_WHAT,
        choices: &[
            Choice {
                raw: "false",
                name: words::HISTORY_OFF,
            },
            Choice {
                raw: "true",
                name: words::HISTORY_ON,
            },
        ],
        default: 0,
    },
    Item {
        key: "history_hours",
        name: words::KEEP,
        what: words::KEEP_WHAT,
        choices: &[
            Choice {
                raw: "168",
                name: words::KEEP_7,
            },
            Choice {
                raw: "720",
                name: words::KEEP_30,
            },
            Choice {
                raw: "2160",
                name: words::KEEP_90,
            },
        ],
        default: 1,
    },
    Item {
        key: READER_ASKED_KEY,
        name: words::READER_ASKED,
        what: words::READER_ASKED,
        choices: &[
            Choice {
                raw: "false",
                name: words::READER_ASKED_NOT,
            },
            Choice {
                raw: "true",
                name: words::READER_ASKED_YES,
            },
        ],
        default: 0,
    },
    Item {
        key: "administrator",
        name: words::READER,
        what: words::READER_WHAT,
        choices: &[
            Choice {
                raw: "true",
                name: words::READER_ON,
            },
            Choice {
                raw: "false",
                name: words::READER_OFF,
            },
        ],
        default: 0,
    },
    column("processes_show_pid", Field::Pid, true),
    column("processes_show_processor", Field::Processor, true),
    column("processes_show_memory", Field::Private, true),
    column("processes_show_moved", Field::Moved, true),
    column("processes_show_network", Field::Traffic, true),
    column("processes_show_cards", Field::Cards, true),
    column("processes_show_video", Field::Video, true),
    column("processes_show_engine", Field::Engine, false),
    column("processes_show_card0", Field::OfCard(0), false),
    column("processes_show_card1", Field::OfCard(1), false),
    column("processes_show_card2", Field::OfCard(2), false),
    column("processes_show_card3", Field::OfCard(3), false),
    column("processes_show_shared", Field::Borrowed, false),
    column("processes_show_title", Field::Title, false),
    column("processes_show_path", Field::Path, false),
    column("processes_show_account", Field::Account, false),
    column("processes_show_parent", Field::Parent, false),
    column("processes_show_created", Field::Created, false),
    column("processes_show_threads", Field::Threads, false),
    column("processes_show_description", Field::Description, false),
    column("processes_show_company", Field::Company, false),
    column("processes_show_integrity", Field::Integrity, false),
];

/// In which direction a list is: the first is that the largest comes first.
const ORDERS: [Choice; 2] = [
    Choice {
        raw: "\"falling\"",
        name: words::FALLING,
    },
    Choice {
        raw: "\"rising\"",
        name: words::RISING,
    },
];

const fn by(raw: &'static str, field: Field) -> Choice {
    Choice {
        raw,
        name: field.name(),
    }
}

const fn column(key: &'static str, field: Field, is_shown: bool) -> Item {
    Item {
        key,
        name: field.name(),
        what: words::COLUMN_WHAT,
        choices: &[
            Choice {
                raw: "true",
                name: words::COLUMN_SHOWN,
            },
            Choice {
                raw: "false",
                name: words::COLUMN_HIDDEN,
            },
        ],
        default: if is_shown { 0 } else { 1 },
    }
}

/// The seconds of each choice of [`INTERVAL`].
pub const SECONDS: [u64; 3] = [1, 2, 5];

/// The minutes of each choice of [`KEEP`].
pub const MINUTES: [u32; 3] = [168 * 60, 720 * 60, 2160 * 60];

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
    /// Chosen while they cannot be changed. In force until they can be, and never kept.
    passing: Changes,
    /// Why the changes could not be kept, until they are.
    pub failure: Option<Failure>,
    /// The number of the last request to save, by which an older answer is known.
    serial: u64,
    /// How often something was to count only once it is kept.
    firm: u64,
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
    /// What was to count only once it is kept.
    Firm(Result<(), Failure>),
}

/// What the settings say of the history, whoever has read them.
pub fn plan(state: &State) -> Plan {
    let State::Ready(ready) = state else {
        return Plan::default();
    };
    let is_said = |item| !ready.invalid.contains(&item);
    let is_theirs = is_said(KEEP) && !ready.absent.contains(&KEEP) && !ready.lost;
    Plan {
        on: is_said(HISTORY).then_some(ready.values[HISTORY] == 1),
        keep: is_theirs.then(|| MINUTES[ready.values[KEEP]]),
    }
}

impl Settings {
    pub fn new(items: &'static [Item], state: State) -> Settings {
        Settings {
            items,
            state,
            changes: Changes::new(),
            passing: Changes::new(),
            failure: None,
            serial: 0,
            firm: 0,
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
            .or_else(|| self.passing.get(&item))
            .copied()
            .unwrap_or_else(|| match &self.state {
                State::Ready(ready) => ready.values[item],
                _ => self.items[item].default,
            })
    }

    /// The choice as it is kept, whatever was changed since. None if that cannot be read.
    pub fn on_disk(&self, item: usize) -> Option<usize> {
        match &self.state {
            State::Ready(ready) => Some(ready.values[item]),
            _ => None,
        }
    }

    pub fn is_unsaved(&self, item: usize) -> bool {
        self.failure.is_some() && self.changes.contains_key(&item)
    }

    pub fn unsaved(&self) -> Vec<Word> {
        self.names(self.changes.keys())
    }

    /// What people are told of these. All the columns are one thing there.
    pub fn names<'a>(&self, items: impl Iterator<Item = &'a usize>) -> Vec<Word> {
        let name = |i: &usize| match self.items[*i].key.starts_with(COLUMN_KEY) {
            true => words::COLUMNS,
            false => self.items[*i].name,
        };
        let mut names: Vec<Word> = items.map(name).collect();
        names.dedup();
        names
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

    /// Changes one that only counts once it is kept. No other waits for it, and nothing is left of it when it cannot be kept.
    pub fn change_firmly(&mut self, item: usize, choice: usize) -> Option<Ask> {
        if self.is_locked() || choice >= self.items[item].choices.len() {
            return None;
        }
        self.firm += 1;
        Some(Ask::Firm(self.firm, Changes::from([(item, choice)])))
    }

    /// Switches the history on or off. With it goes how much of it stays, so that it can be told later whether that is
    /// missing; but not where there is one already that nobody knows the range of (SM-REQ-1028).
    pub fn switch_history(&mut self, on: bool, has_one: bool) -> Option<Ask> {
        let is_absent = |r: &Ready| r.absent.contains(&KEEP) && !r.lost;
        let is_new = matches!(&self.state, State::Ready(ready) if is_absent(ready));
        if on && is_new && !has_one && !self.is_locked() {
            self.changes.insert(KEEP, self.items[KEEP].default);
        }
        self.change(HISTORY, usize::from(on))
    }

    /// What there is to do for the history, with what counts already although it is not kept.
    pub fn plan(&self) -> Plan {
        let plan = plan(&self.state);
        let changed = self.changes.get(&HISTORY).filter(|_| !self.is_locked());
        Plan {
            on: changed.map(|c| *c == 1).or(plan.on),
            ..plan
        }
    }

    /// The same for what a page is shown by. That can be changed even while the settings are locked, and then it is only
    /// for the time being.
    pub fn show_by(&mut self, item: usize, choice: usize) -> Option<Ask> {
        if self.is_locked() && choice < self.items[item].choices.len() {
            self.passing.insert(item, choice);
        }
        self.change(item, choice)
    }

    /// How the processes are listed.
    pub fn how(&self) -> How {
        How {
            view: [View::Groups, View::List, View::Tree][self.value(VIEW)],
            sort: COLUMNS[self.value(SORT)],
            falling: self.value(ORDER) == 0,
        }
    }

    /// What is shown of each, in order.
    pub fn columns(&self) -> Vec<Field> {
        let is_shown = |n: &usize| n.checked_sub(1).is_none_or(|n| self.value(COLUMN + n) == 0);
        let all = 0..COLUMNS.len();
        all.filter(is_shown).map(|n| COLUMNS[n]).collect()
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
        let tell = self.take(answer);
        if !self.is_locked() {
            self.passing.clear();
        }
        tell
    }

    fn take(&mut self, answer: Answer) -> Tell {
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
            Answer::Firm(number, state, result) => {
                self.state = state;
                match number == self.firm {
                    true => Tell::Firm(result),
                    false => Tell::Nothing,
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
    fn a_page_can_be_shown_otherwise_while_they_are_locked_and_nothing_of_it_is_kept() {
        let mut settings = Settings::new(&ITEMS, State::Busy);
        assert!(settings.show_by(VIEW, 2).is_none());
        assert!(settings.show_by(COLUMN + 17, 0).is_none());
        assert_eq!(settings.how().view, View::Tree);
        assert!(settings.columns().contains(&Field::Created) && !settings.has_changes());
        settings.answer(Answer::State(with(SORT, 0)));
        assert_eq!(settings.how().view, View::Groups);
        assert_eq!(settings.how().sort, Field::Name);
        assert!(settings.show_by(VIEW, 1).is_some());
        assert_eq!(settings.how().view, View::List);
    }

    #[test]
    fn the_history_goes_by_what_the_person_chose_and_nothing_goes_by_a_default() {
        let says = |state: &State| {
            let plan = plan(state);
            (plan.on, plan.keep)
        };
        assert_eq!(says(&State::Busy), (None, None));
        assert_eq!(says(&with(KEEP, 2)), (Some(false), Some(2160 * 60)));
        let ready = |invalid: &[usize], absent: &[usize], lost| {
            State::Ready(Ready {
                values: defaults(&ITEMS),
                invalid: invalid.into(),
                absent: absent.into(),
                lost,
                ..Ready::default()
            })
        };
        assert_eq!(says(&ready(&[HISTORY], &[], false)), (None, Some(720 * 60)));
        for none in [
            ready(&[KEEP], &[], false),
            ready(&[], &[KEEP], false),
            ready(&[], &[], true),
        ] {
            assert_eq!(says(&none), (Some(false), None));
        }
        // It is on at once, and its range only when that is kept.
        let mut settings = Settings::new(&ITEMS, ready(&[], &[HISTORY, KEEP], false));
        let Some(Ask::Save(_, changes, _)) = settings.switch_history(true, false) else {
            panic!()
        };
        assert_eq!(changes, Changes::from([(HISTORY, 1), (KEEP, 1)]));
        let plan = settings.plan();
        assert_eq!((plan.on, plan.keep), (Some(true), None));
        // With one that is there already the range is not made up.
        for (state, has_one) in [
            (ready(&[], &[KEEP], false), true),
            (ready(&[], &[KEEP], true), false),
        ] {
            let mut settings = Settings::new(&ITEMS, state);
            let Some(Ask::Save(_, changes, _)) = settings.switch_history(true, has_one) else {
                panic!()
            };
            assert_eq!(changes, Changes::from([(HISTORY, 1)]));
        }
    }

    #[test]
    fn a_range_that_cannot_be_kept_leaves_nothing_behind() {
        let mut settings = Settings::new(&ITEMS, with(KEEP, 2));
        let Some(Ask::Firm(number, changes)) = settings.change_firmly(KEEP, 1) else {
            panic!()
        };
        assert_eq!(changes, Changes::from([(KEEP, 1)]));
        assert_eq!(settings.value(KEEP), 2);
        let told = settings.answer(Answer::Firm(number, with(KEEP, 2), Err(Failure::Full)));
        assert_eq!(told, Tell::Firm(Err(Failure::Full)));
        assert!(!settings.has_changes() && settings.failure.is_none());
        assert_eq!(settings.value(KEEP), 2);
        assert!(Settings::new(&ITEMS, State::Busy)
            .change_firmly(KEEP, 1)
            .is_none());
    }

    #[test]
    fn each_column_has_its_own_setting() {
        use Field::*;
        let settings = Settings::new(&ITEMS, ready());
        assert_eq!(
            settings.columns(),
            [Name, Pid, Processor, Private, Moved, Traffic, Cards, Video]
        );
        let how = settings.how();
        assert_eq!((how.sort, how.falling), (Processor, true));
        assert_eq!(ITEMS.len(), COLUMN + COLUMNS.len() - 1);
        for (n, field) in COLUMNS.iter().enumerate() {
            assert_eq!(ITEMS[SORT].choices[n].raw, format!("\"{}\"", field.key()));
            if n > 0 {
                let key = format!("processes_show_{}", field.key());
                assert_eq!(ITEMS[COLUMN + n - 1].key, key);
            }
        }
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
