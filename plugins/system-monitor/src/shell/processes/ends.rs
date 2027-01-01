//! Ending processes, as the person sees it (05): where it is offered, the question that always comes first, and what came
//! of it. What is done, and to which processes, [`crate::stop`] decides.

use std::cell::Cell as At;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use gpui::accesskit::Action;
use gpui::prelude::*;
use gpui::{
    div, list, px, relative, rems, AnyElement, Context, Div, KeyDownEvent, ListAlignment,
    ListOffset, ListState, MouseButton, Role, SharedString, Stateful, Window,
};

use super::super::controls::{faced, switched_off, Kind as Face, Region};
use super::super::saying::Saying;
use super::super::values::{named_quietly, spoken};
use super::super::{Does, Down, End as ToEnd, Home, PageDown, PageUp, Question, Shell, Up};
use super::{Key, Of};
use crate::metrics::identity::{Identity, Sequence};
use crate::metrics::outside::Outside;
use crate::processes::field::{created_at, why, Cell, Part, State};
use crate::source::{Lack, Shown};
use crate::stop::act::{End, NotDone, Report};
use crate::stop::guard::{Kept, Whose};
use crate::stop::plan::{NoPlan, Plan, Refusal, Target, Why};
use crate::stop::watch::{Seen, Watch};
use crate::stop::{News, Op, Stopper};
use crate::theme::color;
use crate::words::{self, Word};

/// The list in the question, and that of what became of each, among the controls.
pub const TARGETS: &str = "end-targets";
pub const EACH: &str = "end-each";

/// The key of what is told about the last operation, and about those before it.
const TOLD: &str = "ends";
const EARLIER: &str = "ends-earlier";

/// So many are named in one sentence; all are in the list.
const NAMED: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    One,
    Group,
    Tree,
}

impl Kind {
    pub fn name(self) -> Word {
        match self {
            Kind::One => words::END_PROCESS,
            Kind::Group => words::END_GROUP,
            Kind::Tree => words::END_TREE,
        }
    }

    fn of(op: &Op) -> Kind {
        match op {
            Op::One(_) => Kind::One,
            Op::Group(_) => Kind::Group,
            Op::Tree(_) => Kind::Tree,
        }
    }
}

/// A list that can be read with the keyboard, however long it and what is in it are. Nothing in it does anything.
#[derive(Clone)]
struct Lines {
    all: Rc<Vec<Line>>,
    state: ListState,
    at: Rc<At<usize>>,
}

struct Line {
    cell: Cell,
    level: usize,
}

impl Lines {
    fn new(all: Vec<Line>) -> Lines {
        Lines {
            state: ListState::new(all.len(), ListAlignment::Top, px(200.)),
            all: Rc::new(all),
            at: Rc::default(),
        }
    }

    /// The same ones, with something else said of them.
    fn change(&mut self, all: Vec<Line>) {
        match all.len() == self.all.len() {
            true => {
                self.all = Rc::new(all);
                self.state.remeasure();
            }
            false => *self = Lines::new(all),
        }
    }

    fn go(&self, to: usize) {
        let to = to.min(self.all.len().saturating_sub(1));
        self.at.set(to);
        self.state.scroll_to_reveal_item(to);
    }

    /// One further, or first the rest of one that is longer than there is room for.
    fn step(&self, is_down: bool) {
        let at = self.at.get();
        let view = self.state.viewport_bounds();
        let rest = self.state.bounds_for_item(at).map(|b| match is_down {
            true => b.bottom() - view.bottom(),
            false => view.top() - b.top(),
        });
        if let Some(rest) = rest.filter(|rest| *rest > px(1.)) {
            let by = rest.min(view.size.height * 0.8);
            return self.state.scroll_by(if is_down { by } else { -by });
        }
        self.go(if is_down {
            at + 1
        } else {
            at.saturating_sub(1)
        });
    }

    fn page(&self, is_down: bool) {
        let height = self.state.viewport_bounds().size.height * 0.8;
        self.state.scroll_by(if is_down { height } else { -height });
        self.at.set(self.state.logical_scroll_top().item_ix);
    }

    fn end(&self, is_last: bool) {
        match is_last {
            true => {
                self.at.set(self.all.len().saturating_sub(1));
                self.state.scroll_to_end();
            }
            false => {
                self.at.set(0);
                self.state.scroll_to(ListOffset::default());
            }
        }
    }
}

struct Asked {
    plan: Arc<Plan>,
    /// Tests have none: what they show does not run.
    watch: Option<Watch>,
    seen: Seen,
    /// How many of them the page did not show.
    hidden: usize,
    lines: Lines,
}

enum Now {
    Nothing,
    /// It is read which processes are meant.
    Planning,
    Asking(Asked),
    Acting,
}

/// What is told at the top of the last operation.
struct Told {
    what: What,
    text: SharedString,
    each: Option<Lines>,
    /// An administrator might be let.
    may_be_let: bool,
}

enum What {
    Report(Report),
    /// With whether it is read as an administrator.
    NoPlan(NoPlan, bool),
    /// Something else was being asked.
    AskedOther,
}

pub struct Ends {
    stopper: Stopper,
    /// Of the last operation: what is said of another is not for it.
    number: u64,
    now: Now,
    told: Option<Told>,
    /// Those of any operation that were asked to end and have not yet.
    still: HashSet<Identity>,
    /// Those of them that are not in what is told of the last one.
    earlier: Vec<Target>,
    /// All of those have stopped, which is to be told.
    earlier_done: bool,
    /// Tests see what was asked for in the place of anything being done.
    #[cfg(test)]
    pub given: Option<Vec<Op>>,
    #[cfg(test)]
    pub confirmed: usize,
}

pub(super) fn name(of: &Outside, id: &Identity) -> String {
    let pid = words::NUMBER_IS.with(&[&id.pid.to_string()]);
    format!("{}{pid}", of.within())
}

fn kept(why: Kept) -> SharedString {
    let word = match why {
        Kept::Critical => words::KEPT_CRITICAL,
        Kept::Kernel => words::KEPT_KERNEL,
        Kept::Session => words::KEPT_SESSION,
        Kept::Own => words::KEPT_OWN,
        Kept::Host => words::KEPT_HOST,
    };
    word.text()
}

fn why_refused(of: Why) -> SharedString {
    match of {
        Why::Kept(of) => kept(of),
        Why::Unsure(lack) => words::KEPT_UNSURE.with(&[&why(lack).text()]),
        Why::Unknown => words::KEPT_UNKNOWN.text(),
    }
}

fn result(of: End) -> Word {
    match of {
        End::Ended => words::END_ENDED,
        End::Before => words::END_BEFORE,
        End::Gone => words::END_GONE,
        End::Refused(_) => words::END_REFUSED,
        End::NotYet => words::END_NOT_YET,
        End::Unsaid => words::END_UNSAID,
        End::NotDone(_) => words::END_NOT_DONE,
    }
}

fn why_so(of: End) -> Option<SharedString> {
    Some(match of {
        End::Ended | End::Before | End::Gone => return None,
        End::Refused(Lack::Denied) => clause(&words::REFUSED_ALWAYS.text()),
        End::Refused(lack) => words::sentence(&why(lack).text()).into(),
        End::NotYet => words::END_NOT_YET_WHY.text(),
        End::Unsaid => words::END_UNSAID_WHY.text(),
        End::NotDone(NotDone::Kept(of)) => kept(of),
        End::NotDone(NotDone::Unsure(lack)) => words::KEPT_UNSURE.with(&[&why(lack).text()]),
        End::NotDone(NotDone::Unknown(lack)) => words::KEPT_UNKNOWN_WHY.with(&[&why(lack).text()]),
        End::NotDone(NotDone::Others) => words::END_OTHERS.text(),
        End::NotDone(NotDone::Closing) => words::END_CLOSED.text(),
        End::NotDone(NotDone::Declined) => words::HEAT_REFUSED.text(),
        End::NotDone(NotDone::NotRun) => words::END_NOT_RUN.text(),
    })
}

fn is_for_administrator(of: End) -> bool {
    matches!(
        of,
        End::Refused(Lack::Administrator)
            | End::NotDone(NotDone::Unsure(Lack::Administrator))
            | End::NotDone(NotDone::Unknown(Lack::Administrator))
    )
}

/// A sentence of this program's own as a part of another, which has a stop itself.
fn clause(text: &str) -> SharedString {
    // One language: the stop of either is taken off.
    text.trim_end_matches(['\u{3002}', '.']).to_owned().into()
}

/// The next sentence after those that are there.
fn push(text: &mut String, sentence: &str) {
    if !text.is_empty() {
        text.push_str(lang::gap());
    }
    text.push_str(sentence);
}

/// What is said of those nobody was asked about. `can_act`: it is read as an administrator already, and only that has not
/// come yet.
fn text_of_refused(all: &[Refusal], can_act: bool) -> String {
    let mut text = match all {
        [one] => words::NOT_ENDED.with(&[&name(&one.name, &one.id), &why_refused(one.why)]),
        all => words::NOT_ENDED_MANY.with(&[&all.len().to_string()]),
    }
    .to_string();
    if all.iter().any(may_be_let) {
        let more = match can_act {
            true => words::MAY_BE_LATE,
            false => words::MAY_BE_REFUSED,
        };
        push(&mut text, &more.text());
    }
    text
}

fn may_be_let(of: &Refusal) -> bool {
    of.why == Why::Unsure(Lack::Administrator)
}

fn text_of_no_plan(why: &NoPlan, can_act: bool) -> String {
    match why {
        NoPlan::Refused(all) => return text_of_refused(all, can_act),
        NoPlan::Gone => words::NOT_ENDED_GONE.text(),
        NoPlan::Still => words::NOT_ENDED_STILL.text(),
        NoPlan::Alone => words::NOT_ENDED_ALONE.text(),
        NoPlan::NoSequence => words::END_NO_NUMBERS.text(),
        NoPlan::Unread(lack) => words::NOT_ENDED_UNREAD.with(&[&why_text(*lack)]),
    }
    .to_string()
}

/// What is said of a whole operation. That it went well is said only when all have ended.
fn text_of(report: &Report) -> String {
    let (plan, ends) = (&report.plan, &report.ends);
    let one = |n: usize| {
        let (of, end) = (&plan.targets[n], ends[n]);
        let (of, is) = (name(&of.name, &of.id), result(end).text());
        match why_so(end) {
            None => words::END_IS.with(&[&of, &is]),
            Some(why) => words::END_IS_WHY.with(&[&of, &is, &why]),
        }
    };
    let mut text = String::new();
    if let [_] = ends[..] {
        push(&mut text, &one(0));
    } else {
        let kinds = [
            End::Ended,
            End::Before,
            End::Gone,
            End::Refused(Lack::Unknown),
            End::NotYet,
            End::Unsaid,
            End::NotDone(NotDone::Others),
        ];
        let counts = kinds.into_iter().filter_map(|kind| {
            let count = ends.iter().filter(|e| result(**e) == result(kind)).count();
            let count = (count > 0).then(|| count.to_string())?;
            let count = words::END_COUNT.with(&[&result(kind).text(), &count]);
            Some(count.to_string())
        });
        let counts: Vec<_> = counts.collect();
        let counts = counts.join(&words::LIST.text());
        let kind = Kind::of(&plan.op).name().text();
        push(&mut text, &words::END_IS.with(&[&kind, &counts]));
        if ends.iter().all(|e| *e == End::Before) {
            push(&mut text, &words::END_NOTHING.text());
        }
        // Those that are the reason, and not those that only had to wait for them.
        let own = |e: &End| {
            let is_cause = !matches!(e, End::NotDone(NotDone::Others) | End::NotYet);
            is_cause && !e.has_ended()
        };
        let causes = (0..ends.len()).filter(|n| own(&ends[*n]));
        causes.take(NAMED).for_each(|n| push(&mut text, &one(n)));
    }
    let has_ended = ends.iter().any(|e| matches!(e, End::Ended | End::Gone));
    if has_ended && ends.iter().any(|e| matches!(e, End::NotDone(_))) {
        push(&mut text, &words::END_LASTS.text());
    }
    if ends.iter().any(|e| is_for_administrator(*e)) {
        push(&mut text, &words::MAY_BE_REFUSED.text());
    }
    if report.new > 0 {
        let new = words::END_NEW.with(&[&report.new.to_string()]);
        push(&mut text, &new);
    }
    text
}

impl Told {
    fn new(what: What) -> Told {
        let mut told = Told {
            what,
            text: SharedString::default(),
            each: None,
            may_be_let: false,
        };
        told.again();
        told
    }

    /// As it is now, and in the language that is shown.
    fn again(&mut self) {
        let lines: Vec<Line> = match &self.what {
            What::Report(report) => {
                self.text = text_of(report).into();
                self.may_be_let = report.ends.iter().any(|e| is_for_administrator(*e));
                let line = |(of, end): (&Target, &End)| {
                    let mut cell = vec![
                        Part::Outside(of.name.clone()),
                        Part::Own(words::NUMBER_IS.with(&[&of.id.pid.to_string()])),
                        Part::Own(words::SAYS.text()),
                        Part::Own(result(*end).text()),
                    ];
                    if let Some(why) = why_so(*end) {
                        cell.push(Part::Own(words::BECAUSE.text()));
                        cell.push(Part::Own(why));
                    }
                    let level = of.level;
                    Line { cell, level }
                };
                let all = report.plan.targets.iter().zip(&report.ends);
                all.filter(|_| report.ends.len() > 1).map(line).collect()
            }
            What::NoPlan(why, can_act) => {
                self.text = text_of_no_plan(why, *can_act).into();
                let all = match why {
                    NoPlan::Refused(all) => &all[..],
                    _ => &[],
                };
                self.may_be_let = all.iter().any(may_be_let);
                let line = |r: &Refusal| Line {
                    cell: vec![
                        Part::Outside(r.name.clone()),
                        Part::Own(words::NUMBER_IS.with(&[&r.id.pid.to_string()])),
                        Part::Own(words::SAYS.text()),
                        Part::Own(why_refused(r.why)),
                    ],
                    level: 0,
                };
                let all = all.iter().filter(|_| all.len() > 1);
                all.map(line).collect()
            }
            What::AskedOther => {
                self.text = words::END_ASKED_OTHER.text();
                Vec::new()
            }
        };
        // One alone is in the text.
        if !lines.is_empty() {
            match &mut self.each {
                Some(each) => each.change(lines),
                None => self.each = Some(Lines::new(lines)),
            }
        }
    }
}

impl Asked {
    fn count(&self, is: impl Fn(&Target) -> bool) -> usize {
        self.plan.targets.iter().filter(|t| is(t)).count()
    }

    /// What there is to know before answering, beside which they are.
    fn notes(&self) -> Vec<SharedString> {
        let plan = &self.plan;
        let is_one = matches!(plan.op, Op::One(_));
        let below = match is_one {
            true => words::END_BELOW_ONE,
            false => words::END_BELOW,
        };
        let mut all = Vec::new();
        let mut note = |word: Word, count: usize| {
            if count > 0 {
                all.push(word.with(&[&count.to_string()]));
            }
        };
        note(words::END_OTHER, self.count(|t| t.whose == Whose::Other));
        note(words::END_SYSTEM, self.count(|t| t.whose == Whose::System));
        note(words::END_BEYOND, self.count(|t| t.is_beyond));
        note(below, plan.below);
        note(words::END_HIDDEN, self.hidden);
        note(words::END_STILL, plan.still);
        if matches!(plan.op, Op::Tree(_)) {
            all.push(words::END_CERTAIN.text());
        }
        all
    }

    fn lines(&self) -> Vec<Line> {
        let note = |note| Line {
            cell: vec![Part::Own(note)],
            level: 0,
        };
        let target = |(n, of): (usize, &Target)| {
            let own = |word: SharedString| Part::Own(word);
            let created = match created_at(&of.id) {
                Shown::Value(at) => Part::Own(at),
                Shown::Reading => Part::State(State::Reading),
                Shown::Unavailable(lack) => Part::State(State::Unavailable(lack)),
            };
            let mut cell = vec![
                Part::Outside(of.name.clone()),
                own(words::NUMBER_IS.with(&[&of.id.pid.to_string()])),
                own(words::END_CREATED.text()),
                created,
            ];
            if matches!(self.plan.op, Op::Tree(_)) {
                let level = (of.level + 1).to_string();
                cell.push(own(words::END_LEVEL.with(&[&level])));
            }
            match of.whose {
                Whose::Own => {}
                Whose::Other => cell.push(own(words::END_TAG_OTHER.text())),
                Whose::System => cell.push(own(words::END_TAG_SYSTEM.text())),
            }
            if of.is_beyond {
                cell.push(own(words::END_TAG_BEYOND.text()));
            }
            if self.seen.ended.get(n) == Some(&true) {
                cell.push(own(words::END_TAG_ENDED.text()));
            }
            let level = of.level;
            Line { cell, level }
        };
        let mut all: Vec<_> = self.notes().into_iter().map(note).collect();
        all.extend(self.plan.targets.iter().enumerate().map(target));
        // Of one alone it is a line of its own.
        if let [only] = &self.plan.targets[..] {
            let path = match &only.path {
                Shown::Value(path) => Part::Outside(path.clone()),
                Shown::Reading => Part::State(State::Reading),
                Shown::Unavailable(lack) => Part::State(State::Unavailable(*lack)),
            };
            all.push(Line {
                cell: vec![Part::Own(words::END_PATH.text()), path],
                level: 0,
            });
        }
        all
    }

    fn have_all_ended(&self) -> bool {
        !self.seen.ended.is_empty() && self.seen.ended.iter().all(|e| *e)
    }
}

/// What the question says, beside the list.
pub struct Ask {
    pub title: SharedString,
    pub confirm: SharedString,
    pub why_not: Option<SharedString>,
    /// What a screen reader says of it as it comes up.
    pub spoken: String,
}

impl Ends {
    pub fn new(stopper: Stopper) -> Ends {
        Ends {
            stopper,
            number: 0,
            now: Now::Nothing,
            told: None,
            still: HashSet::new(),
            earlier: Vec::new(),
            earlier_done: false,
            #[cfg(test)]
            given: None,
            #[cfg(test)]
            confirmed: 0,
        }
    }

    /// The person did not want it after all: nothing was done, and nobody looks on any more.
    pub fn cancel(&mut self) {
        if matches!(self.now, Now::Asking(_)) {
            self.now = Now::Nothing;
        }
    }

    pub fn in_another_language(&mut self) {
        if let Some(told) = &mut self.told {
            told.again();
        }
        if let Now::Asking(asked) = &mut self.now {
            let lines = asked.lines();
            asked.lines.change(lines);
        }
    }

    pub fn notices(&self) -> Vec<(&'static str, SharedString, Vec<Does>)> {
        let mut all = Vec::new();
        if let Some(told) = &self.told {
            let mut does = Vec::new();
            if told.each.is_some() {
                does.push(Does::Each);
            }
            if told.may_be_let {
                does.push(Does::About);
            }
            does.push(Does::Dismiss);
            all.push((TOLD, told.text.clone(), does));
        }
        let earlier = match &self.earlier[..] {
            [] => self.earlier_done.then(|| words::EARLIER_DONE.text()),
            [one] => Some(words::EARLIER.with(&[&name(&one.name, &one.id)])),
            all => Some(words::EARLIER_MANY.with(&[&all.len().to_string()])),
        };
        if let Some(text) = earlier {
            let does = match self.earlier.is_empty() {
                true => vec![Does::Dismiss],
                false => Vec::new(),
            };
            all.push((EARLIER, text, does));
        }
        all
    }

    /// Whether it was one of these.
    pub fn dismiss(&mut self, key: &str) -> bool {
        match key {
            TOLD => self.make_room(),
            EARLIER => self.earlier_done = false,
            _ => return false,
        }
        true
    }

    /// What was told goes. Of those that have not stopped it is still told.
    fn make_room(&mut self) {
        if let Some(What::Report(report)) = self.told.take().map(|told| told.what) {
            let all = report.plan.targets.iter().zip(&report.ends);
            let still = all.filter(|(_, end)| **end == End::NotYet);
            self.earlier.extend(still.map(|(of, _)| of.clone()));
        }
    }

    fn stopped(&mut self, id: Identity) {
        self.still.remove(&id);
        if let Some(told) = &mut self.told {
            if let What::Report(report) = &mut told.what {
                let of = report.plan.targets.iter().position(|t| t.id == id);
                if let Some(end) = of.map(|n| &mut report.ends[n]) {
                    *end = End::Ended;
                    return told.again();
                }
            }
        }
        let before = self.earlier.len();
        self.earlier.retain(|t| t.id != id);
        self.earlier_done |= before > 0 && self.earlier.is_empty();
    }
}

impl Shell {
    /// What is to be done, or why it cannot be (SM-REQ-503, 506).
    pub(super) fn end_what(
        &self,
        kind: Kind,
        of: &Of,
        has_ended: bool,
    ) -> Result<Op, SharedString> {
        if self.closing {
            return Err(words::END_CLOSING.text());
        }
        if !matches!(self.processes.ends.now, Now::Nothing) {
            return Err(words::END_BUSY.text());
        }
        let of = match of {
            Of::Group(of) if kind == Kind::Group => return Ok(Op::Group(of.program.clone())),
            Of::Group(_) => return Err(words::END_OF_GROUP.text()),
            Of::Process(of) => of,
        };
        if has_ended {
            return Err(State::Ended.whole());
        }
        let id = *of.id();
        if !id.is_known() {
            return Err(words::NOT_CHOSEN_UNSURE.text());
        }
        if kind != Kind::Tree {
            return Ok(Op::One(id));
        }
        match id.sequence {
            Sequence::Known(_) => {}
            Sequence::Unsupported => return Err(words::END_NO_NUMBERS.text()),
            Sequence::Unread => return Err(words::END_NO_NUMBER.text()),
        }
        let snapshot = self.processes.table.snapshot();
        let is_above = |id: &Identity| {
            let mut all = snapshot.iter().flat_map(|s| s.all.iter());
            all.any(|e| e.parent.as_ref().is_some_and(|(parent, _)| parent == id))
        };
        match is_above(&id) {
            true => Ok(Op::Tree(id)),
            false => Err(words::END_ALONE.text()),
        }
    }

    pub(super) fn end_buttons(
        &self,
        place: &str,
        of: &Of,
        has_ended: bool,
        cx: &mut Context<Self>,
    ) -> Vec<Stateful<Div>> {
        let kinds: &[(Kind, &str)] = match of {
            Of::Process(_) => &[(Kind::One, "end"), (Kind::Tree, "end-tree")],
            Of::Group(_) => &[(Kind::Group, "end")],
        };
        let button = |(kind, id): &(Kind, &str)| {
            let (kind, of) = (*kind, of.clone());
            self.button_or_why(
                format!("{place}-{id}"),
                kind.name().text(),
                self.end_what(kind, &of, has_ended).err(),
                Region::Page,
                cx,
                move |this, _, cx| this.end(kind, &of, has_ended, cx),
            )
        };
        kinds.iter().map(button).collect()
    }

    /// It is always there, so that anybody finds out how it is done. With all that is started by it, it is ended from the menu of
    /// its row and beside what is known of it.
    pub(super) fn end_button_of_chosen(
        &self,
        of: Option<&Of>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let kind = match of {
            Some(Of::Group(_)) => Kind::Group,
            _ => Kind::One,
        };
        let why = match of {
            Some(of) => self.end_what(kind, of, false).err(),
            None => Some(words::NOTHING_CHOSEN.text()),
        };
        let face = match why {
            Some(_) => Face::Off,
            None => Face::Ends,
        };
        let of = of.cloned();
        let button = self
            .pressable(
                "processes-end".into(),
                Role::Button,
                kind.name().text(),
                Some(Region::Page),
                cx,
                move |this, _, cx| match &of {
                    Some(of) => this.end(kind, of, false, cx),
                    None => this.say(words::NOTHING_CHOSEN, cx),
                },
            )
            .flex_none()
            .child(faced(words::END_SHORT.text(), face, self.colors()));
        match why {
            Some(why) => switched_off(button).aria_description(why),
            None => button,
        }
    }

    /// Finds out which processes that is. The person is asked when it is known.
    pub(super) fn end(&mut self, kind: Kind, of: &Of, has_ended: bool, cx: &mut Context<Self>) {
        let op = match self.end_what(kind, of, has_ended) {
            Ok(op) => op,
            Err(why) => {
                let what = kind.name().text();
                return self.say(words::END_NOT.with(&[&what, &why]), cx);
            }
        };
        let ends = &mut self.processes.ends;
        ends.make_room();
        ends.number += 1;
        ends.now = Now::Planning;
        self.processes.word = words::END_LOOKING.into();
        cx.notify();
        let may_ask = self.can_act();
        let ends = &mut self.processes.ends;
        #[cfg(test)]
        if let Some(given) = &mut ends.given {
            return given.push(op);
        }
        let (number, mail) = (ends.number, self.mail.clone());
        ends.stopper
            .plan(op, ends.still.clone(), may_ask, move |news| {
                mail.send(super::Letter::Ends(number, news));
            });
    }

    pub(in super::super) fn ends_news(
        &mut self,
        number: u64,
        news: News,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ends = &mut self.processes.ends;
        if let News::Stopped(id) = news {
            return ends.stopped(id);
        }
        if number != ends.number {
            return;
        }
        match news {
            News::Planned(planned) => {
                if !matches!(ends.now, Now::Planning) {
                    return;
                }
                ends.now = Now::Nothing;
                self.processes.word = Saying::default();
                self.planned(planned, window, cx);
            }
            News::Seen(seen) => {
                if let Now::Asking(asked) = &mut ends.now {
                    asked.seen = seen;
                    let lines = asked.lines();
                    asked.lines.change(lines);
                }
            }
            News::Done(report) => {
                ends.now = Now::Nothing;
                let all = report.plan.targets.iter().zip(&report.ends);
                let still = all.filter(|(_, end)| **end == End::NotYet);
                ends.still.extend(still.map(|(of, _)| of.id));
                ends.told = Some(Told::new(What::Report(report)));
            }
            News::Stopped(_) => {}
        }
    }

    fn planned(
        &mut self,
        planned: Result<Plan, NoPlan>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let plan = match planned {
            Ok(_) if self.closing => return,
            Ok(_) if self.asking.is_some() => {
                self.processes.ends.told = Some(Told::new(What::AskedOther));
                return;
            }
            Ok(plan) => Arc::new(plan),
            Err(why) => {
                let can_act = self.can_act();
                self.processes.ends.told = Some(Told::new(What::NoPlan(why, can_act)));
                return;
            }
        };
        let shown: HashSet<_> = self
            .processes
            .table
            .rows()
            .iter()
            .filter_map(|row| match &row.key {
                Key::Process(id) => Some(*id),
                Key::Group(_) => None,
            })
            .collect();
        let hidden = plan.targets.iter().filter(|t| !shown.contains(&t.id));
        let hidden = match plan.op {
            Op::One(_) => 0,
            _ => hidden.count(),
        };
        let ends = &mut self.processes.ends;
        let (number, mail) = (ends.number, self.mail.clone());
        let watch = || {
            Watch::new(plan.clone(), move |seen| {
                mail.send(super::Letter::Ends(number, News::Seen(seen)));
            })
        };
        #[cfg(test)]
        let watch = ends.given.is_none().then(watch);
        #[cfg(not(test))]
        let watch = Some(watch());
        let mut asked = Asked {
            seen: Seen::default(),
            watch,
            hidden,
            lines: Lines::new(Vec::new()),
            plan,
        };
        asked.lines = Lines::new(asked.lines());
        ends.now = Now::Asking(asked);
        self.ask(Question::End, window, cx);
    }

    pub(in super::super) fn asks_to_end(&self) -> bool {
        let asking = self.asking.as_ref();
        asking.is_some_and(|a| a.question == Question::End)
    }

    /// What the question says, if it is this one.
    pub(in super::super) fn asked_to_end(&self) -> Option<Ask> {
        let Now::Asking(asked) = &self.processes.ends.now else {
            return None;
        };
        if !self.asks_to_end() {
            return None;
        }
        let kind = Kind::of(&asked.plan.op).name().text();
        let count = asked.plan.targets.len().to_string();
        let title = match asked.plan.op {
            Op::One(_) => words::END_ASK.with(&[&kind]),
            _ => words::END_ASK_MANY.with(&[&kind, &count]),
        };
        let mut said: Vec<String> = asked.notes().iter().map(|n| n.to_string()).collect();
        if asked.plan.targets.len() == 1 {
            let of = asked.lines.all.iter().filter(|l| l.cell.len() > 1);
            let of: Vec<_> = of.map(|l| spoken(&l.cell)).collect();
            said.insert(0, of.join(&words::AND.text()));
        }
        Some(Ask {
            title,
            confirm: words::END_CONFIRM.with(&[&count]),
            why_not: asked.have_all_ended().then(|| words::END_ALL_ENDED.text()),
            spoken: format!(" {}", said.join(" ")),
        })
    }

    pub(in super::super) fn ends_lines(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let Now::Asking(asked) = &self.processes.ends.now else {
            return None;
        };
        if !self.asks_to_end() {
            return None;
        }
        let label = words::END_LIST.text();
        Some(self.lines_view(TARGETS, label, &asked.lines, Region::Question, window, cx))
    }

    /// The person has said so: only now is anything done.
    pub(in super::super) fn end_confirmed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let owner = || crate::system::handle(window).map(|own| own.0 as isize);
        let asks = self.can_act().then(owner);
        let ends = &mut self.processes.ends;
        let asked = match std::mem::replace(&mut ends.now, Now::Acting) {
            Now::Asking(asked) if !asked.have_all_ended() && !self.closing => asked,
            other => {
                ends.now = other;
                return;
            }
        };
        let (number, mail) = (ends.number, self.mail.clone());
        #[cfg(test)]
        {
            ends.confirmed += usize::from(ends.given.is_some());
        }
        if let Some(watch) = asked.watch {
            ends.stopper.act(asked.plan, watch, asks, move |news| {
                mail.send(super::Letter::Ends(number, news));
            });
        }
        self.settle(window, cx);
    }

    pub(super) fn each_view(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let told = self.processes.ends.told.as_ref();
        let lines = told.and_then(|told| told.each.clone());
        let lines = lines.unwrap_or_else(|| Lines::new(Vec::new()));
        let label = words::END_RESULTS.text();
        let list = self.lines_view(EACH, label.clone(), &lines, Region::Popup, window, cx);
        let close = self.button(
            "each-close",
            words::CLOSE.text(),
            Region::Popup,
            cx,
            |this, window, cx| {
                this.close_popup(window, cx);
            },
        );
        self.popup_box()
            .role(Role::Dialog)
            .aria_label(label.clone())
            .p_3()
            .gap_2()
            .w(rems(38.))
            .max_w(relative(0.94))
            .max_h(relative(0.94))
            .child(self.heading("each-title", label))
            .child(list)
            .child(div().flex_none().flex().justify_end().child(close))
    }

    fn lines_view(
        &self,
        name: &'static str,
        label: SharedString,
        lines: &Lines,
        region: Region,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = self.colors();
        let handle = self.controls.borrow_mut().part(name, region, None, cx);
        let handle = handle.tab_stop(self.is_reached(Some(region)));
        let is_focused = handle.is_focused(window);
        let go = |to: fn(&Lines)| {
            let lines = lines.clone();
            move |cx: &mut Context<Self>| {
                to(&lines);
                cx.notify();
            }
        };
        let (down, up) = (go(|l| l.step(true)), go(|l| l.step(false)));
        let (further, back) = (go(|l| l.page(true)), go(|l| l.page(false)));
        let (last, first) = (go(|l| l.end(true)), go(|l| l.end(false)));
        // Two lines of text for each, and never so high that the answers have no room.
        let height = (lines.all.len() as f32 * 2.2 + 0.5).min(18.);
        let of = lines.clone();
        let rows = list(
            lines.state.clone(),
            cx.processor(move |this: &mut Shell, n: usize, _, cx| {
                this.line_view(name, region, &of, n, is_focused, cx)
            }),
        );
        div()
            .id(name)
            .role(Role::ListBox)
            .aria_label(label)
            .aria_size_of_set(lines.all.len())
            .track_focus(&handle)
            .h(rems(height))
            .min_h(rems(2.2))
            .flex_shrink(1.)
            .on_action(cx.listener(move |_, _: &Down, _, cx| down(cx)))
            .on_action(cx.listener(move |_, _: &Up, _, cx| up(cx)))
            .on_action(cx.listener(move |_, _: &PageDown, _, cx| further(cx)))
            .on_action(cx.listener(move |_, _: &PageUp, _, cx| back(cx)))
            .on_action(cx.listener(move |_, _: &ToEnd, _, cx| last(cx)))
            .on_action(cx.listener(move |_, _: &Home, _, cx| first(cx)))
            // They are no buttons here, and do nothing to anything (SM-REQ-514).
            .on_key_down(|e: &KeyDownEvent, _, cx| {
                if matches!(&*e.keystroke.key, "enter" | "space") {
                    cx.stop_propagation();
                }
            })
            .border_2()
            .border_color(color(match is_focused {
                true => colors.focus,
                false => colors.line,
            }))
            .rounded_md()
            .bg(color(colors.paper))
            .child(rows.size_full())
            .into_any_element()
    }

    fn line_view(
        &self,
        name: &'static str,
        region: Region,
        lines: &Lines,
        n: usize,
        is_focused: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = self.colors();
        let Some(line) = lines.all.get(n) else {
            return div().into_any_element();
        };
        let is_at = lines.at.get() == n;
        let (of, own) = (lines.clone(), lines.clone());
        let come_to = cx.listener(move |this, _: &(), window, cx| {
            if this.is_reached(Some(region)) {
                own.go(n);
                this.focus_on(name, window, cx);
            }
        });
        // Deep down there would be no room left for the name.
        let aside = rems(line.level.min(12) as f32 * 0.8);
        named_quietly(
            div()
                .id(SharedString::from(format!("{name}-{n}")))
                .role(Role::ListBoxOption),
            spoken(&line.cell),
        )
        .aria_position_in_set(n)
        .when(is_at, |d| d.aria_active_descendant())
        .on_a11y_action(Action::Focus, move |_, window, cx| {
            come_to(&(), window, cx);
        })
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _, window, cx| {
                of.at.set(n);
                this.focus_on(name, window, cx);
            }),
        )
        .w_full()
        .px_2()
        .py(rems(0.2))
        .border_2()
        .rounded_sm()
        .border_color(match is_at && is_focused {
            true => color(colors.focus),
            false => gpui::transparent_black(),
        })
        .child(self.in_full(&line.cell).pl(aside))
        .into_any_element()
    }
}

fn why_text(lack: Lack) -> SharedString {
    why(lack).text()
}

#[cfg(test)]
mod tests;
