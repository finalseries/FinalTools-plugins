//! The page of what was recorded (10): how it is with the history, and the minutes of the item that is chosen. What the
//! other process says of it is taken in here, and the files are read by a thread of its own ([`crate::history::view`]).

mod curves;
mod flow;
#[cfg(test)]
mod tests;
mod view;

use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use gpui::{Bounds, Context, Pixels, SharedString, UniformListScrollHandle, Window};

pub use flow::Asked;

use super::saying::Saying;
use super::{Letter, Page, Shell};
use crate::between::ToResident;
use crate::history::recording::{letter, system};
use crate::history::said;
use crate::history::segment::Salt;
use crate::history::talk::{Ask, Now, Place, Plan, Stop, Told};
use crate::history::track::{self, summary, Spot, Summary, Track, What, SPANS};
use crate::history::view::{Bad, Busiest, Got, Index, Point, Strips, Viewer, Want};
use crate::history::{Charging, Key, Kind};
use crate::metrics::sys::device::Power;
use crate::originals::Failure;
use crate::processes::copy;
use crate::processes::field::{Cell as Said, Part};
use crate::words;
use flow::Flow;

/// The curves, and the parts one after the other, among the controls.
pub const CURVES: &str = "history-curves";
pub const PARTS: &str = "history-parts";
/// A day, as long as the person has chosen nothing else.
const USUAL: usize = 1;

/// What is shown of the item that is chosen, put together once for all frames.
pub struct Seen {
    pub track: Track,
    pub lines: Vec<(said::Line, Summary, SharedString)>,
    /// What is at the top of each.
    tops: Vec<f64>,
    /// The states of the battery.
    charges: Option<SharedString>,
}

/// The busiest by one measure: what they are called and their averages, and how many were not counted.
type Measured = (words::Word, Vec<Busier>, u16);

/// One of them.
struct Busier {
    name: Said,
    used: SharedString,
    amount: f32,
    /// Which one it is: its number, when it was made, and in which start of Windows.
    which: SharedString,
    short: SharedString,
}

impl Busier {
    /// All of it in one line.
    fn said(&self) -> Said {
        let rest = words::WITH_SHARE.with(&[&self.used, &self.which]);
        let mut all = self.name.clone();
        all.push(Part::Own(words::IS.with(&["", &rest])));
        all
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Move {
    Earliest,
    Earlier,
    Later,
    Newest,
}

pub struct History {
    /// What the other process said last. None until it has.
    pub now: Option<Now>,
    viewer: Option<Viewer>,
    /// How many there were: what comes of one before is of no use.
    viewers: u64,
    /// Of what is read now, the version.
    version: Option<u64>,
    index: Arc<Index>,
    /// Of the one that the places below are of. It is known longer than the page is there.
    salt: Option<Salt>,
    /// Whether it was read at all.
    is_read: bool,
    strips: Option<Arc<Strips>>,
    failed: Option<Failure>,
    /// The items whose devices are there now, and the kinds of which one is there that is not known yet.
    there: Option<HashSet<Key>>,
    unknown: HashSet<Kind>,
    key: Key,
    span: usize,
    /// Before which place what is shown ends. None is the newest, whatever comes.
    end: Option<u64>,
    chosen: Option<Spot>,
    /// What the person had chosen, as long as its file cannot be read and the gap that is there is chosen for it.
    meant: Option<Spot>,
    busiest: Option<(u64, Result<Arc<Busiest>, Bad>)>,
    seen: Option<Seen>,
    /// The disk is asleep, and the person has not said yet that it may be woken for this; or has.
    waits: bool,
    is_let: Option<Page>,
    pub flow: Flow,
    told: Option<Plan>,
    /// The other process was asked to look at it again, because something of it cannot be read.
    is_doubted: bool,
    pub word: Saying,
    parts: UniformListScrollHandle,
    pub moved: Cell<bool>,
    row: Rc<Cell<Bounds<Pixels>>>,
}

impl Default for History {
    fn default() -> History {
        History {
            now: None,
            viewer: None,
            viewers: 0,
            version: None,
            index: Arc::default(),
            salt: None,
            is_read: false,
            strips: None,
            failed: None,
            there: None,
            unknown: HashSet::new(),
            key: Key::only(Kind::Processors),
            span: USUAL,
            end: None,
            chosen: None,
            meant: None,
            busiest: None,
            seen: None,
            waits: false,
            is_let: None,
            flow: Flow::default(),
            told: None,
            is_doubted: false,
            word: Saying::default(),
            parts: UniformListScrollHandle::new(),
            moved: Cell::default(),
            row: Rc::default(),
        }
    }
}

/// What was chosen, as it is by now: it may be readable again, or not any more. None when it is not there.
fn is_now(spot: Spot, index: &Index) -> Option<Spot> {
    let (place, (first, end)) = (spot.place(), index.range());
    // How many there are in the last one is not known as long as it cannot be read.
    let last = index.hours.last().filter(|h| h.head.is_err());
    if let Some(last) = last.filter(|h| place >= h.first) {
        return Some(Spot::Lost(last.first));
    }
    match (spot, index.time(place).is_some()) {
        (Spot::Lost(_), true) => Some(Spot::Minute(place)),
        (_, true) => Some(spot),
        // A file that is not there at all is missing between two that are.
        (Spot::Lost(_), false) => (first..end).contains(&place).then_some(spot),
        (_, false) => index.hour(place).map(|_| Spot::Lost(place)),
    }
}

impl History {
    /// From which place to which is shown.
    fn shown(&self) -> (u64, u64) {
        track::shown(self.index.range(), SPANS[self.span], self.end)
    }

    /// Whether it was read already which were the busiest of a minute, or that this cannot be read.
    fn has_busiest(&self, place: u64) -> bool {
        match &self.busiest {
            // Of the hour that is written now there may be more than when it was read.
            Some((_, Ok(all))) => (all.first..all.first + all.tops.len() as u64).contains(&place),
            Some((of, Err(_))) => self.index.hour(*of) == self.index.hour(place),
            None => false,
        }
    }

    fn strips(&self) -> Option<&Arc<Strips>> {
        self.strips.as_ref().filter(|s| s.key == self.key)
    }

    /// Puts together what is shown, after something of it has changed.
    fn look_along(&mut self) {
        let Some(strips) = self.strips().cloned() else {
            self.seen = None;
            return;
        };
        let (first, end) = self.shown();
        let index = &*self.index;
        let track = Track::new(index, first, end);
        let lines = said::lines(self.key.kind).into_iter().enumerate();
        let lines: Vec<_> = lines
            .map(|(n, line)| {
                let summary = summary(&track, index, &strips, n);
                (line, summary, said::summary(line, &summary, index))
            })
            .collect();
        let tops = lines.iter().map(|(line, summary, _)| match self.key.kind {
            Kind::Memory => said::most_memory(&strips, index, (first, end)).max(1.),
            _ => line
                .axis
                .top(summary.range.map_or(0., |(_, most, _)| most.into())),
        });
        let tops = tops.collect();
        let charges = (self.key.kind == Kind::Battery).then(|| {
            let mut all = Vec::new();
            track.each(index, &strips, 0, |_, place, _, point| {
                let hour = index.hour(place);
                if let (Point::Value { .. }, Some(hour)) = (point, hour) {
                    all.extend(strips.more(hour, place).map(Charging::of));
                }
            });
            said::charges(all.into_iter())
        });
        self.seen = Some(Seen {
            track,
            lines,
            tops,
            charges: charges.flatten(),
        });
    }

    pub(super) fn in_another_language(&mut self) {
        self.word.in_another_language();
        self.look_along();
    }

    /// Nothing more is read, and what was takes no room.
    fn close(&mut self) {
        self.viewer = None;
        (self.version, self.is_read, self.failed) = (None, false, None);
        self.index = Arc::default();
        (self.strips, self.seen, self.busiest, self.there) = (None, None, None, None);
        (self.waits, self.is_doubted) = (false, false);
    }
}

impl Shell {
    /// Something that asks the other process for how it is.
    fn shows_history(&self) -> bool {
        matches!(self.page, Page::History | Page::Settings) && !self.minimized
    }

    pub(super) fn asks_history(&self, ask: Ask) {
        self.background.way.say(ToResident::History(ask));
    }

    /// What the settings say of it, whenever that is something else.
    pub(super) fn tells_plan(&mut self) {
        let plan = self.settings.plan();
        if self.history.told.replace(plan) != Some(plan) {
            self.asks_history(Ask::Plan(plan));
        }
    }

    /// The page has come up, or is not to be seen any more.
    pub(super) fn begin_or_end_history(&mut self, cx: &mut Context<Self>) {
        if self.page != Page::History {
            self.history.close();
            self.history.word = Saying::default();
        }
        // It was said for the page it was said on, and only until that is left.
        self.history.is_let.take_if(|on| *on != self.page);
        if !self.shows_history() {
            return;
        }
        self.history.waits = !self.may_read_history();
        if self.history.waits {
            return cx.notify();
        }
        self.asks_history(Ask::Look { again: false });
        self.view_history();
    }

    /// The person has said that the disk may be woken.
    fn wake_for_history(&mut self, cx: &mut Context<Self>) {
        self.history.is_let = Some(self.page);
        self.history.waits = false;
        self.begin_or_end_history(cx);
        // What was chosen while it slept.
        self.want_of_history(Want::Item(self.history.key));
        self.wants_busiest();
        cx.notify();
    }

    fn view_history(&mut self) {
        if self.page != Page::History {
            return;
        }
        let history = &mut self.history;
        if history.viewer.is_none() {
            let mail = self.mail.clone();
            history.viewers += 1;
            let of = history.viewers;
            let tell = move |got| mail.send(Letter::History(of, got));
            let viewer = Viewer::start(&self.ending.folder, history.key, tell);
            viewer.want(Want::New);
            history.viewer = Some(viewer);
            history.version = history.now.as_ref().map(|n| n.version);
        }
    }

    /// Whether the disk it is on is awake, or is not one of those that sleep by themselves, or the person has said that it
    /// may be woken (SM-EDGE-1006).
    fn may_read_history(&self) -> bool {
        #[cfg(feature = "trial")]
        if crate::trial::wants("history-asleep") {
            return self.history.is_let.is_some();
        }
        let letter = letter(self.ending.folder.path());
        let Some(letter) = letter.filter(|_| self.history.is_let.is_none()) else {
            return true;
        };
        let hub = self.reader.hub.as_ref();
        let volume = hub.and_then(|h| h.volume(letter).map(|v| h.power()(&v.device)));
        match volume {
            Some(Power::On) => true,
            Some(Power::Asleep) => false,
            Some(Power::Unknown) | None => letter == system(),
        }
    }

    /// Something is to be read for the person. When the disk sleeps they are asked first.
    fn want_of_history(&mut self, what: Want) {
        if !self.may_read_history() {
            self.history.waits = true;
            return;
        }
        if let Some(viewer) = &self.history.viewer {
            viewer.want(what);
        }
    }

    /// Of the minute that is chosen, where that is not there.
    fn wants_busiest(&mut self) {
        let history = &mut self.history;
        if let Some(Spot::Minute(place)) = history.chosen.filter(|_| history.is_read) {
            if !history.has_busiest(place) {
                history.busiest = None;
                self.want_of_history(Want::Busiest(place));
            }
        }
    }

    pub(super) fn heard_history(
        &mut self,
        told: Told,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match told {
            Told::Now(now) => {
                let is_new = self.history.version != Some(now.version);
                if now.place.is_locked() {
                    self.history_was_locked(window, cx);
                }
                let is_well = now.stop.is_none();
                let was = self.history.now.replace(*now).and_then(|n| n.stop);
                let had_trouble =
                    |stop| matches!(stop, Stop::Full | Stop::Busy(_) | Stop::Failed(_));
                if is_well && was.is_some_and(had_trouble) {
                    self.read_news(&words::HISTORY_GOES_ON.text());
                }
                if is_new && self.history.viewer.is_some() {
                    self.history.version = self.history.now.as_ref().map(|n| n.version);
                    // It was just written to, and is awake.
                    if let Some(viewer) = &self.history.viewer {
                        viewer.want(Want::New);
                    }
                }
            }
            Told::Held(number, held) => self.history_held(number, held, window, cx),
            Told::Done(number, done) => self.history_done(number, done, window, cx),
        }
    }

    pub(super) fn history_got(&mut self, of: u64, got: Got, cx: &mut Context<Self>) {
        // What was still on its way as the page was left, whether or not it has come up again.
        if self.history.viewer.is_none() || self.history.viewers != of {
            return;
        }
        let history = &mut self.history;
        match got {
            Got::Seen(index, strips) => {
                // Begun anew: then a place is another minute than it was.
                let salt = index.salt();
                let is_another = history.salt.zip(salt).is_some_and(|(was, is)| was != is);
                history.salt = salt.or(history.salt);
                (history.index, history.is_read, history.failed) = (index, true, None);
                history.strips = strips;
                // It may be there by now, or not be any more.
                let index = &history.index;
                let is_there = |place: &u64| index.time(*place).is_some();
                history
                    .busiest
                    .take_if(|(place, got)| got.is_err() || !is_there(place));
                self.chosen_is_there(is_another);
                self.wants_busiest();
                self.history.look_along();
                self.which_are_there();
                let history = &mut self.history;
                let is_damaged = history.index.is_damaged();
                // Once for each time it is.
                history.is_doubted &= is_damaged && !is_another;
                let is_well = |n: &Now| n.place == Place::Ready;
                if history.now.as_ref().is_some_and(is_well)
                    && is_damaged
                    && !std::mem::replace(&mut history.is_doubted, true)
                {
                    // The other process has looked at it before it was damaged.
                    self.asks_history(Ask::Look { again: true });
                }
            }
            Got::Failed(why) => history.failed = Some(why),
            Got::Busiest(place, busiest) => history.busiest = Some((place, busiest)),
            Got::There(there) => history.there = Some(there),
        }
        cx.notify();
    }

    /// What was chosen may have been deleted, and nothing else is chosen for it (SM-REQ-1022).
    fn chosen_is_there(&mut self, is_another: bool) {
        let history = &mut self.history;
        let own = history.meant.take().or(history.chosen);
        let now = own.map(|spot| match is_another {
            true => None,
            false => is_now(spot, &history.index),
        });
        history.chosen = now.flatten();
        // It is what is chosen again once it can be read.
        history.meant = own.filter(|_| matches!(history.chosen, Some(Spot::Lost(_))));
        if now == Some(None) {
            history.busiest = None;
            history.word = words::HISTORY_GONE.into();
            self.read_news(&words::HISTORY_GONE.text());
        }
        if is_another {
            (self.history.end, self.history.busiest) = (None, None);
        }
        let keys = &self.history.index.items;
        let has = keys.iter().any(|(key, _)| *key == self.history.key);
        if !has && self.history.key != Key::only(Kind::Processors) {
            self.history.key = Key::only(Kind::Processors);
            self.want_of_history(Want::Item(self.history.key));
        }
    }

    /// Asks which of the items the devices of now are.
    fn which_are_there(&mut self) {
        let Some(hub) = &self.reader.hub else { return };
        let Some((all, unknown)) = crate::history::recording::there(hub, Instant::now()) else {
            return;
        };
        self.history.unknown = unknown;
        if let Some(viewer) = &self.history.viewer {
            viewer.want(Want::There(all));
        }
    }

    fn choose_history_item(&mut self, key: Key, cx: &mut Context<Self>) {
        if self.history.key != key {
            self.history.key = key;
            self.history.word = Saying::default();
            self.history.seen = None;
            self.want_of_history(Want::Item(key));
        }
        cx.notify();
    }

    fn choose_span(&mut self, span: usize, cx: &mut Context<Self>) {
        let history = &mut self.history;
        history.span = span;
        if let (Some(end), Some(spot)) = (history.end, history.chosen) {
            // What is chosen stays in sight.
            let (first, last) = track::shown(history.index.range(), SPANS[span], Some(end));
            if !(first..last).contains(&spot.place()) {
                history.end = Some(spot.place() + 1);
            }
        }
        history.look_along();
        cx.notify();
    }

    fn move_history(&mut self, to: Move, cx: &mut Context<Self>) {
        let history = &mut self.history;
        let (first, last) = history.index.range();
        let shown = history.shown();
        let span = SPANS[history.span].unwrap_or(last - first);
        history.end = match to {
            Move::Earliest => Some((first + span).min(last)),
            Move::Earlier => Some(shown.0.max((first + span).min(last))),
            Move::Later => Some(shown.1 + span).filter(|end| *end < last),
            Move::Newest => None,
        };
        if history.end.is_none() {
            // It goes on with what comes, and so nothing is chosen.
            (history.chosen, history.meant) = (None, None);
            history.busiest = None;
        }
        history.look_along();
        let range = self.range_of_history();
        self.read_aloud(&range);
        cx.notify();
    }

    /// From when to when it is that is shown.
    fn range_of_history(&self) -> SharedString {
        let (first, end) = self.history.shown();
        let index = &self.history.index;
        let from = (first..end).find_map(|p| index.time(p));
        let to = (first..end).rev().find_map(|p| index.time(p));
        match from.zip(to) {
            Some((from, to)) => {
                words::HISTORY_FROM_TO.with(&[&said::minute(from.at), &said::minute(said::end(to))])
            }
            None => words::WHY_UNREADABLE.text(),
        }
    }

    /// To the minute with the most in what is shown, by the first line of the item.
    fn go_to_peak(&mut self, cx: &mut Context<Self>) {
        let seen = self.history.seen.as_ref();
        let most = seen.and_then(|s| s.lines.first()?.1.range);
        if let Some((_, _, place)) = most {
            self.choose_spot(Spot::Minute(place), cx);
            self.read_spot();
        }
    }

    fn choose_spot(&mut self, spot: Spot, cx: &mut Context<Self>) {
        let history = &mut self.history;
        if history.chosen == Some(spot) {
            return;
        }
        // Where it is and what is shown stay as they are from now on, whatever comes.
        history.end = Some(history.shown().1);
        (history.chosen, history.meant) = (Some(spot), None);
        history.word = Saying::default();
        if let Some(row) = history.seen.as_ref().and_then(|s| s.track.row(spot)) {
            let strategy = gpui::ScrollStrategy::Nearest;
            history.parts.scroll_to_item(row, strategy);
            history.moved.set(true);
        }
        self.wants_busiest();
        cx.notify();
    }

    /// Escape: nothing is chosen any more.
    pub(super) fn leave_spot(&mut self, cx: &mut Context<Self>) {
        let history = &mut self.history;
        if history.chosen.take().is_some() {
            let last = history.index.range().1;
            history.end = history.end.filter(|end| *end < last);
            cx.notify();
        }
    }

    /// To the next one with the keyboard, which is read out.
    fn step_history(&mut self, is_right: bool, cx: &mut Context<Self>) {
        let Some(track) = self.history.seen.as_ref().map(|s| &s.track) else {
            return;
        };
        let to = match self.history.chosen.filter(|spot| track.has(*spot)) {
            None => track.last_spot(),
            Some(spot) => match track.next(spot, is_right) {
                Some(to) => Some(to),
                None => {
                    self.shift_history(spot, is_right);
                    let track = self.history.seen.as_ref().map(|s| &s.track);
                    track.and_then(|t| t.next(spot, is_right))
                }
            },
        };
        match to {
            Some(spot) => {
                self.choose_spot(spot, cx);
                self.read_spot();
            }
            None if is_right => self.read_aloud(&words::IS_NEWEST.text()),
            None => self.read_aloud(&words::IS_EARLIEST.text()),
        }
        cx.notify();
    }

    /// What is shown goes on by half, and has the spot at its end in it still.
    fn shift_history(&mut self, spot: Spot, is_right: bool) {
        let history = &mut self.history;
        let (first, end) = history.shown();
        let half = ((end - first) / 2).max(1);
        let last = history.index.range().1;
        history.end = Some(match is_right {
            true => (end + half).min(last),
            false => end.saturating_sub(half).max(spot.place() + 1),
        });
        history.look_along();
    }

    fn go_to_end_of_history(&mut self, is_right: bool, cx: &mut Context<Self>) {
        let track = self.history.seen.as_ref().map(|s| &s.track);
        let to = track.and_then(|t| match is_right {
            true => t.last_spot(),
            false => t.first_spot(),
        });
        if let Some(spot) = to {
            self.choose_spot(spot, cx);
            self.read_spot();
        }
    }

    /// Up and down in the list of the parts.
    fn step_part(&mut self, by: impl Fn(usize) -> usize, cx: &mut Context<Self>) {
        let Some(track) = self.history.seen.as_ref().map(|s| &s.track) else {
            return;
        };
        let count = track.pieces.len();
        let at = self.history.chosen.and_then(|spot| track.row(spot));
        let to = at.map_or(count.saturating_sub(1), |at| by(at).min(count - 1));
        if let Some(piece) = track.pieces.get(to) {
            let spot = piece.spot();
            self.choose_spot(spot, cx);
        }
    }

    fn read_spot(&mut self) {
        let text: Vec<String> = self
            .spot_lines()
            .iter()
            .map(super::values::spoken)
            .collect();
        self.read_aloud(&text.join(&words::AND.text()));
    }

    /// What is chosen, line by line: when it was, and what there is of each line of the item.
    fn spot_lines(&self) -> Vec<Said> {
        let history = &self.history;
        let own = |text: SharedString| vec![Part::Own(text)];
        let index = &history.index;
        let Some(spot) = history.chosen else {
            return Vec::new();
        };
        let place = match spot {
            Spot::Minute(place) => place,
            Spot::Before(place) => {
                let pieces = history.seen.iter().flat_map(|s| &s.track.pieces);
                let mut gaps = pieces.filter(|p| p.first == place);
                let gap = gaps.find_map(|p| match p.what {
                    What::Gap(long, why) => Some(said::gap(long, why)),
                    _ => None,
                });
                return gap.map(own).into_iter().collect();
            }
            Spot::Lost(_) => {
                let why = words::WHY_UNREADABLE.text();
                return vec![own(words::HISTORY_GAP.with(&[&why]))];
            }
        };
        let (Some(time), Some(hour)) = (index.time(place), index.hour(place)) else {
            return Vec::new();
        };
        let mut all = vec![own(words::HISTORY_AT.with(&[&said::minute(time.at)]))];
        if time.seconds < 60 {
            all.push(own(words::HISTORY_ONLY.with(&[&time.seconds.to_string()])));
        }
        let Some(strips) = history.strips() else {
            all.push(own(words::WHY_NOT_LOADED.text()));
            return all;
        };
        let mut has_value = false;
        for (n, line) in said::lines(history.key.kind).into_iter().enumerate() {
            let point = strips.points(hour, place, n).next().unwrap_or(Point::Lost);
            has_value |= matches!(point, Point::Value { .. });
            let text = said::point(line, point);
            all.push(own(words::IS.with(&[&line.name.text(), &text])));
        }
        let more = strips.more(hour, place).filter(|_| has_value);
        match (history.key.kind, more) {
            (Kind::Memory, Some(total)) => {
                let total = said::lines(Kind::Memory)[0].text(total as f64);
                all.push(own(words::HISTORY_OF.with(&[&total])));
            }
            (Kind::Total, Some(1..)) => all.push(own(words::HISTORY_PARTIAL.text())),
            (Kind::Battery, Some(more)) => all.push(own(said::charging(Charging::of(more)))),
            _ => {}
        }
        all
    }

    /// The busiest of the minute that is chosen, by each measure.
    fn busiest_lines(&self) -> Option<Result<Vec<Measured>, SharedString>> {
        let history = &self.history;
        let Some(Spot::Minute(place)) = history.chosen else {
            return None;
        };
        let busiest = match &history.busiest {
            None => return Some(Err(words::WHY_NOT_LOADED.text())),
            Some((_, Err(_))) => return Some(Err(words::WHY_UNREADABLE.text())),
            Some((_, Ok(busiest))) => busiest,
        };
        let n = place.checked_sub(busiest.first).map(|n| n as usize);
        let Some(tops) = n.and_then(|n| busiest.tops.get(n)) else {
            return Some(Err(words::WHY_UNREADABLE.text()));
        };
        let measures = [
            (words::BUSIEST_PROCESSOR, said::lines(Kind::Processors)[0]),
            (words::BUSIEST_MEMORY, said::lines(Kind::Memory)[0]),
            (words::BUSIEST_MOVED, said::lines(Kind::Disk)[1]),
        ];
        let all = tops.iter().zip(measures).map(|(top, (name, line))| {
            let row = |busy: &crate::history::Busy| {
                let program = busiest.programs.get(usize::from(busy.program))?;
                let (name, which, short) = said::program(program, &history.index);
                let mut value = line.text(busy.average.into());
                if busy.seconds < 60 {
                    let few = words::HISTORY_SECONDS.with(&[&busy.seconds.to_string()]);
                    value = words::SAID_WITH_MARK.with(&[&value, &few]);
                }
                Some(Busier {
                    name: vec![name],
                    used: value,
                    amount: busy.average,
                    which,
                    short,
                })
            };
            (
                name,
                top.all.iter().filter_map(row).collect(),
                top.uncounted,
            )
        });
        Some(Ok(all.collect()))
    }

    /// The item, what is shown of it in words, and what is chosen (SM-REQ-1043).
    pub(super) fn copy_history(&mut self) {
        let lines = self.history_text();
        if !lines.is_empty() {
            self.copy(move |names| copy::lines(&lines, names));
        }
    }

    fn history_text(&self) -> Vec<Said> {
        let history = &self.history;
        let Some(seen) = &history.seen else {
            return Vec::new();
        };
        let own = |text: SharedString| vec![Part::Own(text)];
        let mut items = history.index.items.iter();
        let name = items.find(|(key, _)| *key == history.key);
        let title = said::title(history.key, name.map_or(&None, |(_, name)| name));
        let mut all = vec![title, own(self.range_of_history())];
        for (line, _, text) in &seen.lines {
            all.push(own(words::IS.with(&[&line.name.text(), text])));
        }
        all.extend(seen.charges.clone().map(own));
        all.extend(self.spot_lines());
        if let Some(Ok(busiest)) = self.busiest_lines() {
            all.push(own(words::BUSIEST.text()));
            for (name, rows, uncounted) in busiest {
                all.push(own(words::IS.with(&[&name.text(), ""])));
                if rows.is_empty() {
                    all.push(own(words::BUSIEST_NONE.text()));
                }
                all.extend(rows.iter().map(Busier::said));
                if uncounted > 0 {
                    let text = words::BUSIEST_UNCOUNTED.with(&[&uncounted.to_string()]);
                    all.push(own(text));
                }
            }
        }
        all
    }

    /// Whether the device of an item is there now. None when it has none, or that is not known yet.
    fn is_item_there(&self, key: Key) -> Option<words::Word> {
        if !matches!(key.kind, Kind::Disk | Kind::Network | Kind::Card) {
            return None;
        }
        let there = self.history.there.as_ref()?;
        match (
            there.contains(&key),
            self.history.unknown.contains(&key.kind),
        ) {
            (true, _) => None,
            (false, true) => Some(words::MAYBE_THERE),
            (false, false) => Some(words::IS_NOT_THERE),
        }
    }

    /// Where the row is that the keyboard has just gone to.
    pub(super) fn history_place(&self, at: &str) -> Option<Bounds<Pixels>> {
        (at == PARTS).then(|| self.history.row.get())
    }
}
