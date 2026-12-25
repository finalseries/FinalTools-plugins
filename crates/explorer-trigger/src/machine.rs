//! What becomes of the preview that follows a list: a machine without a clock, a thread or a window of its own. It is told
//! what was pressed and what File Explorer says, and when, and says what to do about it.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crate::before::List;
use crate::item::Item;

/// A Space held this long shows the item only while it is held.
const HELD: Duration = Duration::from_millis(600);
/// What File Explorer has not said by then counts no more.
pub const GIVE_UP: Duration = Duration::from_millis(800);
/// To close a preview nobody waits longer than this for what File Explorer has to say.
const CLOSE_ANYWAY: Duration = Duration::from_millis(100);
/// Between two looks at the selection while it changes, and while nothing seems to.
const APART: Duration = Duration::from_millis(100);
const IDLE: Duration = Duration::from_millis(250);
/// Another tab is in front: so long it may be that the one before it is just being closed.
const CLOSING: Duration = Duration::from_millis(80);
/// A new place has its list and selects nothing: so long that may still come.
const SETTLED: Duration = Duration::from_millis(150);
/// The longest wait for the list of a new place.
const SLOW: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    /// Off: no key does anything.
    pub on: bool,
    /// A Space that is held shows the item until it is let go.
    pub hold: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Space,
    Enter,
    Esc,
}

/// How a key came to be up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Up {
    At(Instant),
    /// Nobody saw it: the computer was locked meanwhile, or slept.
    Unseen,
}

/// The tab the preview follows. A window without tabs has one, and so has the desktop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Source {
    pub window: isize,
    pub tab: isize,
}

/// What File Explorer says of the tab in front in a window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reading {
    pub source: Source,
    pub view: isize,
    /// Tells this place from another; 0 if it has no address.
    pub place: u64,
    /// It is on its way to another place, or still looks what is there.
    pub busy: bool,
    /// The focus is on the heading of a group, which is no part of the list.
    pub heading: bool,
    pub selected: u32,
    /// The first that is selected, in the order they are seen.
    pub first: Option<Item>,
}

/// What can be told of a source without asking File Explorer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    There,
    /// The window or the tab was closed, or the tab dragged out of it.
    Closed,
    Minimised,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Ask what is selected in this list, for the press of that number.
    Read(u64, List),
    /// Ask what is selected in this window now, for the look of that number.
    Look(u64, Source),
    /// The item, how many are selected, and when the Space for it came. None if there was none: the selection changed.
    /// The window it is in comes last.
    Show(Item, u32, Option<Instant>, isize),
    /// The same item, and so many selected in all.
    Total(u32),
    Close,
}

#[derive(Debug)]
struct Press {
    number: u64,
    key: Key,
    at: Instant,
    /// Whether it was meant for a list, once that is told.
    meant: Option<bool>,
    said: Option<Reading>,
    /// What was so when it came, if that is not what is said now.
    before: Option<Reading>,
    up: Option<Up>,
}

#[derive(Debug)]
struct Active {
    source: Source,
    view: isize,
    place: u64,
    item: Item,
    selected: u32,
    /// Since when another tab is seen in front.
    other: Option<Instant>,
    moving: Option<Moving>,
}

#[derive(Clone, Copy, Debug)]
struct Moving {
    since: Instant,
    /// The place is another one already.
    there: bool,
    /// Its list has been complete and without a selection since then.
    bare: Option<Instant>,
}

#[derive(Debug)]
pub struct Machine {
    options: Options,
    presses: VecDeque<Press>,
    numbers: u64,
    /// Which keys are down.
    down: [bool; 3],
    active: Option<Active>,
    /// The Space that opened the preview is down since then.
    opener: Option<Instant>,
    /// The look that is not answered yet.
    looking: Option<(u64, Instant)>,
    looked: Option<Instant>,
    next: Option<Instant>,
}

impl Machine {
    pub fn new(options: Options) -> Machine {
        Machine {
            options,
            presses: VecDeque::new(),
            numbers: 0,
            down: [false; 3],
            active: None,
            opener: None,
            looking: None,
            looked: None,
            next: None,
        }
    }

    pub fn source(&self) -> Option<Source> {
        self.active.as_ref().map(|a| a.source)
    }

    /// Whether a key is down, or was when it was last heard of.
    pub fn is_down(&self, key: Key) -> bool {
        self.down[key as usize]
    }

    /// When there is something to do though nothing is heard.
    pub fn due(&self) -> Option<Instant> {
        let press = self.presses.front().map(|p| match p.key {
            Key::Space => p.at + GIVE_UP,
            _ if p.meant.is_none() => p.at + GIVE_UP,
            _ => p.at + CLOSE_ANYWAY,
        });
        let look = match self.looking {
            Some((_, asked)) => Some(asked + GIVE_UP),
            // First what the keys mean.
            None => self.next.filter(|_| self.presses.is_empty()),
        };
        let slow = self.active.as_ref().and_then(|a| a.moving);
        let slow = slow.map(|m| m.since + SLOW);
        [press, look, slow].into_iter().flatten().min()
    }

    pub fn set(&mut self, options: Options) -> Vec<Effect> {
        self.options = options;
        if options.on {
            return Vec::new();
        }
        self.abandon();
        self.close()
    }

    /// What is shown is somebody else's now: nothing is followed any more.
    pub fn forget(&mut self) {
        self.close();
    }

    /// A key went down. The number of the press, for what is told of it later; none if it is no new one, or can do nothing.
    /// `list` is where the focus is, for a look at the selection ahead of that.
    pub fn press(
        &mut self,
        key: Key,
        list: Option<List>,
        at: Instant,
    ) -> (Option<u64>, Vec<Effect>) {
        let again = std::mem::replace(&mut self.down[key as usize], true);
        if again || !self.options.on {
            return (None, Vec::new());
        }
        // One that is still waited for may open a preview.
        let nothing = self.active.is_none() && self.presses.is_empty();
        if key != Key::Space && nothing {
            return (None, Vec::new());
        }
        self.numbers += 1;
        let number = self.numbers;
        self.presses.push_back(Press {
            number,
            key,
            at,
            meant: None,
            said: None,
            before: None,
            up: None,
        });
        let read = list.map(|list| Effect::Read(number, list));
        (Some(number), read.into_iter().collect())
    }

    /// The key was typed, or pressed with others: it is down and does nothing.
    pub fn pass(&mut self, key: Key) {
        self.down[key as usize] = true;
    }

    /// `selected` is what was so when the key came, if File Explorer has changed it since and that is known.
    pub fn meant(
        &mut self,
        press: u64,
        for_list: bool,
        selected: Option<Reading>,
        now: Instant,
    ) -> Vec<Effect> {
        if let Some(p) = self.presses.iter_mut().find(|p| p.number == press) {
            (p.meant, p.before) = (Some(for_list), selected);
        }
        self.go_on(now)
    }

    /// The answer to [`Effect::Read`].
    pub fn read(&mut self, press: u64, said: Option<Reading>, now: Instant) -> Vec<Effect> {
        let of = |p: &&mut Press| p.number == press && now < p.at + GIVE_UP;
        if let Some(p) = self.presses.iter_mut().find(of) {
            match said {
                Some(said) => p.said = Some(said),
                // There is no list File Explorer knows of.
                None if p.key == Key::Space => p.meant = Some(false),
                None => {}
            }
        }
        self.go_on(now)
    }

    pub fn up(&mut self, key: Key, up: Up) -> Vec<Effect> {
        if !std::mem::take(&mut self.down[key as usize]) || key != Key::Space {
            return Vec::new();
        }
        let space = |p: &&mut Press| p.key == Key::Space;
        if let Some(p) = self.presses.iter_mut().rev().find(space) {
            p.up.get_or_insert(up);
        }
        match self.opener.take() {
            Some(since) if self.options.hold && was_held(since, up) => self.close(),
            _ => Vec::new(),
        }
    }

    /// Nobody will hear of what is down now.
    pub fn lost(&mut self) {
        for key in [Key::Space, Key::Enter, Key::Esc] {
            self.up(key, Up::Unseen);
        }
    }

    /// What was pressed and not told of yet counts no more.
    pub fn abandon(&mut self) {
        self.presses.clear();
        self.lost();
    }

    /// The selection may have changed.
    pub fn hint(&mut self, now: Instant) {
        if self.active.is_some() {
            self.look_at(self.looked.map_or(now, |l| now.max(l + APART)));
        }
    }

    fn look_at(&mut self, at: Instant) {
        self.next = Some(self.next.map_or(at, |n| n.min(at)));
    }

    pub fn stands(&mut self, source: Source, standing: Standing) -> Vec<Effect> {
        if self.source() == Some(source) && standing != Standing::There {
            return self.close();
        }
        Vec::new()
    }

    /// Time went by.
    pub fn tick(&mut self, now: Instant) -> Vec<Effect> {
        let mut effects = self.go_on(now);
        let slow = |m: Moving| now >= m.since + SLOW;
        let moving = self.active.as_ref().and_then(|a| a.moving);
        if moving.is_some_and(slow) {
            effects.extend(self.close());
        }
        if self.looking.is_some_and(|(_, at)| now >= at + GIVE_UP) {
            self.looking = None;
            self.look_at(now + IDLE);
        }
        let due = self.presses.is_empty() && self.next.is_some_and(|next| now >= next);
        if let (Some(source), None, true) = (self.source(), self.looking, due) {
            self.numbers += 1;
            (self.looking, self.looked) = (Some((self.numbers, now)), Some(now));
            self.next = None;
            effects.push(Effect::Look(self.numbers, source));
        }
        effects
    }

    /// The answer to [`Effect::Look`].
    pub fn looked(&mut self, look: u64, said: Option<Reading>, now: Instant) -> Vec<Effect> {
        if self.looking.is_none_or(|l| l.0 != look) {
            return Vec::new();
        }
        self.looking = None;
        // The list itself may have selected something for a key that closes the preview.
        if !self.presses.is_empty() {
            self.look_at(now);
            return Vec::new();
        }
        self.look_at(now + IDLE);
        match said {
            Some(said) => self.follow(said, now),
            None => Vec::new(),
        }
    }

    fn follow(&mut self, said: Reading, now: Instant) -> Vec<Effect> {
        let Some(active) = &mut self.active else {
            return Vec::new();
        };
        if said.source.window != active.source.window {
            return Vec::new();
        }
        if said.source.tab != active.source.tab {
            let since = *active.other.get_or_insert(now);
            if now < since + CLOSING {
                self.look_at(since + CLOSING);
                return Vec::new();
            }
            // It is there still, so it was left, not closed.
            active.source = said.source;
            (active.view, active.place) = (said.view, said.place);
            (active.other, active.moving) = (None, None);
            return match said.first {
                Some(item) => self.show(item, said.selected),
                None => self.close(),
            };
        }
        active.other = None;
        let same = match (said.place, active.place) {
            (0, 0) => said.view == active.view,
            (now, before) => now == before,
        };
        if !same {
            (active.view, active.place) = (said.view, said.place);
        }
        if !same || said.busy {
            let moving = active.moving.get_or_insert(Moving {
                since: now,
                there: false,
                bare: None,
            });
            moving.there |= !same;
        }
        if let Some(item) = said.first {
            // While it is on its way the old list is there still, and what is selected in it.
            if !said.busy || active.moving.is_some_and(|m| m.there) {
                active.moving = None;
            }
            return self.show(item, said.selected);
        }
        let Some(moving) = &mut active.moving else {
            // Nothing is selected in the same place: what is shown stays.
            return Vec::new();
        };
        if said.busy {
            moving.bare = None;
        } else if !moving.there {
            active.moving = None;
        } else {
            let since = *moving.bare.get_or_insert(now);
            if now >= since + SETTLED {
                return self.close();
            }
            self.look_at(since + SETTLED);
        }
        Vec::new()
    }

    /// In the preview there is.
    fn show(&mut self, item: Item, selected: u32) -> Vec<Effect> {
        let Some(active) = &mut self.active else {
            return Vec::new();
        };
        let before = std::mem::replace(&mut active.selected, selected);
        if active.item.id != item.id {
            active.item = item.clone();
            vec![Effect::Show(item, selected, None, active.source.window)]
        } else if before != selected {
            vec![Effect::Total(selected)]
        } else {
            Vec::new()
        }
    }

    fn close(&mut self) -> Vec<Effect> {
        (self.opener, self.next, self.looking) = (None, None, None);
        let was = self.active.take();
        was.map(|_| Effect::Close).into_iter().collect()
    }

    /// The presses one after another, as far as is known what they mean.
    fn go_on(&mut self, now: Instant) -> Vec<Effect> {
        let mut effects = Vec::new();
        while let Some(press) = self.presses.front() {
            let late = now >= press.at + GIVE_UP;
            let ready = match (press.meant, press.key) {
                (Some(false), _) => true,
                (None, _) => false,
                // Also when what was so before is known: File Explorer has to answer, or nothing is shown.
                (_, Key::Space) => press.said.is_some(),
                _ => press.said.is_some() || now >= press.at + CLOSE_ANYWAY,
            };
            if !ready && !late {
                break;
            }
            let Some(mut press) = self.presses.pop_front() else {
                break;
            };
            press.said = press.before.take().or(press.said);
            let heading = press.said.as_ref().is_some_and(|s| s.heading);
            if late || press.meant != Some(true) || heading {
                continue;
            }
            effects.extend(match press.key {
                Key::Space => self.space(press, now),
                Key::Enter | Key::Esc => self.close(),
            });
        }
        effects
    }

    fn space(&mut self, press: Press, now: Instant) -> Vec<Effect> {
        let Some(Reading {
            source,
            view,
            place,
            selected,
            first,
            ..
        }) = press.said
        else {
            return Vec::new();
        };
        let Some(item) = first else {
            return self.close();
        };
        if let Some(active) = &self.active {
            if active.source == source && active.item.id == item.id {
                return self.close();
            }
        } else if self.options.hold {
            match press.up {
                // Let go of before it was there to be seen.
                Some(up) if was_held(press.at, up) => return Vec::new(),
                Some(_) => {}
                None => self.opener = Some(press.at),
            }
        }
        self.active = Some(Active {
            source,
            view,
            place,
            item: item.clone(),
            selected,
            other: None,
            moving: None,
        });
        // The selection may be another one since the key.
        self.looking = None;
        self.next = Some(now);
        vec![Effect::Show(item, selected, Some(press.at), source.window)]
    }
}

fn was_held(since: Instant, up: Up) -> bool {
    matches!(up, Up::At(at) if at.saturating_duration_since(since) >= HELD)
}

#[cfg(test)]
mod tests;
