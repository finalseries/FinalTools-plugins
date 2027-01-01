//! What was seen of the three devices since the test began. Nothing here knows Windows: the threads that listen put in what
//! happened and when, the window reads it, and the tests do both. Which keys were pressed is kept, never in which order.

use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, Instant};

use crate::keys::{Code, ESC};

/// Two presses with less than this between them are one press that the switch made two of. Fingers that go as fast as they
/// can leave some 40 ms, worn switches 5 to 25.
pub const CHATTER: Duration = Duration::from_millis(30);
/// A wheel that turns once against the way it goes, with less than this on either side, slipped.
const SLIP: Duration = Duration::from_millis(100);
/// How long a stick or a trigger is to stay before it counts as let go.
const SETTLE: Duration = Duration::from_millis(500);
/// A stick that stays farther out than this is one that games will notice: many leave out less.
pub const DRIFT: f32 = 0.08;
/// A trigger that stays pressed by more than this does not come back.
const STUCK: f32 = 0.05;
/// How long Esc is held for the keyboard to be given back, or for a window of its own to close.
pub const HOLD: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Device {
    Keyboard,
    Mouse,
    Pad,
}

impl Device {
    pub const ALL: [Device; 3] = [Device::Keyboard, Device::Mouse, Device::Pad];
}

/// When something happened, by two clocks. The exact one is read when the thread gets to hear of it, which is late if the
/// computer was busy; Windows' own is in steps of 16 ms, but of the time it really happened.
#[derive(Clone, Copy, Debug)]
pub struct When {
    pub at: Instant,
    /// Milliseconds, that go round.
    pub tick: u32,
}

impl When {
    /// How long after `before` this is, at the least. Two that were only heard of together are not taken for close.
    fn since(self, before: When) -> Duration {
        let ticks = self.tick.wrapping_sub(before.tick);
        let ticks = if ticks > u32::MAX / 2 { 0 } else { ticks };
        let ticks = Duration::from_millis(ticks.saturating_sub(16).into());
        self.at.saturating_duration_since(before.at).max(ticks)
    }
}

/// What one key or button did.
#[derive(Clone, Debug, Default)]
pub struct Press {
    pub down: bool,
    /// How often it was pressed, by a finger.
    pub times: u32,
    /// How many presses the switch made on top of that.
    pub extra: u32,
    /// The shortest time between two that were one.
    pub gap: Duration,
    up: Option<When>,
}

/// The keys or buttons of a device that did something.
#[derive(Clone, Debug)]
pub struct Presses<K>(BTreeMap<K, Press>);

impl<K> Default for Presses<K> {
    fn default() -> Self {
        Presses(BTreeMap::new())
    }
}

impl<K: Ord + Copy> Presses<K> {
    /// Whether it was up before: a key that is held says so again and again.
    fn down(&mut self, key: K, when: When) -> bool {
        let press = self.0.entry(key).or_default();
        if press.down {
            return false;
        }
        press.down = true;
        match press.up.map(|up| when.since(up)) {
            Some(gap) if gap < CHATTER => {
                press.gap = if press.extra == 0 {
                    gap
                } else {
                    gap.min(press.gap)
                };
                press.extra += 1;
            }
            _ => press.times += 1,
        }
        true
    }

    fn up(&mut self, key: K, when: When) -> bool {
        match self.0.get_mut(&key) {
            Some(press) if press.down => {
                press.down = false;
                press.up = Some(when);
                true
            }
            // It went down before the window was there.
            _ => false,
        }
    }

    /// Nobody tells any more when they go up. What is pressed next is not measured against this.
    fn let_go(&mut self) {
        for press in self.0.values_mut() {
            (press.down, press.up) = (false, None);
        }
    }

    pub fn get(&self, key: K) -> Option<&Press> {
        self.0.get(&key)
    }

    pub fn is_down(&self, key: K) -> bool {
        self.get(key).is_some_and(|p| p.down)
    }

    pub fn times(&self, key: K) -> u32 {
        self.get(key).map_or(0, |p| p.times)
    }

    pub fn seen(&self, key: K) -> bool {
        self.0.contains_key(&key)
    }

    pub fn held(&self) -> usize {
        self.0.values().filter(|p| p.down).count()
    }

    pub fn iter(&self) -> impl Iterator<Item = (K, &Press)> {
        self.0.iter().map(|(k, p)| (*k, p))
    }

    /// Those that made two of one press, the worst first.
    pub fn bad(&self) -> Vec<(K, &Press)> {
        let mut bad: Vec<_> = self.iter().filter(|(_, p)| p.extra > 0).collect();
        bad.sort_by_key(|(_, p)| std::cmp::Reverse(p.extra));
        bad
    }
}

/// How often a device reports, while it has something to report.
#[derive(Clone, Debug, Default)]
pub struct Rate {
    /// Reports a second, of each tenth of a second.
    pub tenths: VecDeque<f32>,
    open: Option<(Instant, u32)>,
    last: Option<Instant>,
}

impl Rate {
    pub const KEPT: usize = 38;
    const TENTH: Duration = Duration::from_millis(100);
    /// After this it was still, and what was counted since the last tenth is of no use.
    const PAUSE: Duration = Duration::from_millis(30);

    /// Whether there is another tenth.
    fn add(&mut self, reports: u32, at: Instant) -> bool {
        let still = self
            .last
            .is_none_or(|l| at.saturating_duration_since(l) > Self::PAUSE);
        self.last = Some(at);
        let (Some((from, count)), false) = (&mut self.open, still) else {
            self.open = Some((at, 0));
            return false;
        };
        *count += reports;
        let took = at.saturating_duration_since(*from);
        if took < Self::TENTH {
            return false;
        }
        self.tenths.push_back(*count as f32 / took.as_secs_f32());
        if self.tenths.len() > Self::KEPT {
            self.tenths.pop_front();
        }
        self.open = Some((at, 0));
        true
    }

    /// The rate, once there is enough to tell. A mouse that is moved slowly leaves reports out, so it is not the average but
    /// what four of five tenths stay below. Near a rate that devices are made with, it is that one.
    pub fn hertz(&self) -> Option<u32> {
        if self.tenths.len() < 3 {
            return None;
        }
        let mut sorted: Vec<f32> = self.tenths.iter().copied().collect();
        sorted.sort_by(f32::total_cmp);
        let rate = sorted[(sorted.len() - 1) * 4 / 5];
        let made = [125., 250., 500., 1000., 2000., 4000., 8000.];
        let near = made
            .into_iter()
            .find(|m: &f32| (rate / m - 1.).abs() < 0.05);
        Some(near.unwrap_or(rate).round() as u32)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Button {
    Left,
    Right,
    Middle,
    Back,
    Forward,
}

#[derive(Clone, Debug, Default)]
pub struct Mouse {
    pub buttons: Presses<Button>,
    /// Notches of the wheel, away from the hand and towards it.
    pub up: u32,
    pub down: u32,
    /// How often the wheel went a notch the other way in the middle of a turn.
    pub slips: u32,
    /// Of the last mouse that moved.
    pub rate: Rate,
    from: isize,
    /// What a fine wheel turned since the last whole notch.
    turned: i32,
    notches: [Option<(bool, When)>; 2],
}

impl Mouse {
    fn wheel(&mut self, delta: i32, when: When) -> bool {
        if self.turned.signum() == -delta.signum() {
            self.turned = 0;
        }
        self.turned += delta;
        let count = self.turned.abs() / 120;
        if count == 0 {
            return false;
        }
        let up = self.turned > 0;
        self.turned %= 120;
        match up {
            true => self.up += count as u32,
            false => self.down += count as u32,
        }
        if let [Some((first, long_ago)), Some((middle, before))] = self.notches {
            let quick = when.since(before) < SLIP && before.since(long_ago) < SLIP;
            if quick && first == up && middle != up {
                self.slips += 1;
            }
        }
        // Of several at once the last two went the same way.
        let before = if count > 1 {
            Some((up, when))
        } else {
            self.notches[1]
        };
        self.notches = [before, Some((up, when))];
        true
    }

    pub fn touched(&self) -> bool {
        self.buttons.iter().next().is_some() || self.up + self.down > 0
    }
}

/// Waits for something that was moved to come to rest.
#[derive(Clone, Debug, Default)]
struct Settle {
    /// It was moved far since it last rested.
    moved: bool,
    still: Option<((f32, f32), Instant)>,
}

impl Settle {
    /// Where it rests, once each time.
    fn at(&mut self, p: (f32, f32), now: Instant) -> Option<(f32, f32)> {
        if p.0.hypot(p.1) > 0.5 {
            (self.moved, self.still) = (true, None);
            return None;
        }
        match self.still {
            Some((q, since)) if (p.0 - q.0).hypot(p.1 - q.1) < 0.02 => {
                let rests = self.moved && now.saturating_duration_since(since) >= SETTLE;
                self.moved &= !rests;
                rests.then_some(p)
            }
            _ => {
                self.still = Some((p, now));
                None
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct Stick {
    /// Right and down are positive, 1 is all the way.
    pub at: (f32, f32),
    /// Where it stayed when it was last let go.
    pub rest: Option<(f32, f32)>,
    /// How far out it was, for each 5 degrees from the right and then down.
    pub round: [f32; Stick::PARTS],
    settle: Settle,
    touched: bool,
    out: bool,
}

impl Default for Stick {
    fn default() -> Self {
        Stick {
            at: (0., 0.),
            rest: None,
            round: [0.; Stick::PARTS],
            settle: Settle::default(),
            touched: false,
            out: false,
        }
    }
}

impl Stick {
    pub const PARTS: usize = 72;
    /// Farther out than this it is led along the edge.
    pub const EDGE: f32 = 0.6;

    /// Whether it was just pushed.
    fn to(&mut self, p: (f32, f32), now: Instant) -> bool {
        let part = |(x, y): (f32, f32)| {
            let turn = y.atan2(x).rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU;
            (turn * Self::PARTS as f32).round() as usize % Self::PARTS
        };
        let (before, far) = (self.at.0.hypot(self.at.1), p.0.hypot(p.1));
        if far > Self::EDGE {
            let end = part(p);
            self.round[end] = self.round[end].max(far);
            // A quick turn leaves parts out between two reports.
            let start = part(self.at);
            let ahead = (end + Self::PARTS - start) % Self::PARTS;
            let steps = ahead.min(Self::PARTS - ahead);
            if before > Self::EDGE && (2..=5).contains(&steps) {
                for step in 1..steps {
                    let part = match steps == ahead {
                        true => start + step,
                        false => start + Self::PARTS - step,
                    } % Self::PARTS;
                    let between = before + (far - before) * step as f32 / steps as f32;
                    self.round[part] = self.round[part].max(between);
                }
            }
        }
        self.at = p;
        if let Some(rest) = self.settle.at(p, now) {
            self.rest = Some(rest);
        }
        let pushed = far > 0.35 && !self.out;
        self.touched |= pushed;
        self.out = far > if self.out { 0.2 } else { 0.35 };
        pushed
    }

    /// How far from the middle it stayed.
    pub fn off(&self) -> Option<f32> {
        self.rest.map(|r| r.0.hypot(r.1))
    }

    pub fn drifts(&self) -> bool {
        self.off().is_some_and(|off| off > DRIFT)
    }

    /// How far its way along the edge is from a circle, once it went round.
    pub fn error(&self) -> Option<f32> {
        let seen = self.round.iter().filter(|r| **r > 0.);
        let (count, sum) = seen.fold((0, 0.), |(n, sum), r| (n + 1, sum + (r - 1.).powi(2)));
        (count >= Self::PARTS - 4).then(|| (sum / count as f32).sqrt())
    }
}

#[derive(Clone, Debug, Default)]
pub struct Trigger {
    pub at: f32,
    pub most: f32,
    pub rest: Option<f32>,
    settle: Settle,
    out: bool,
}

impl Trigger {
    fn to(&mut self, at: f32, now: Instant) -> bool {
        self.at = at;
        self.most = self.most.max(at);
        if let Some(rest) = self.settle.at((at, 0.), now) {
            self.rest = Some(rest.0);
        }
        let pushed = at > 0.35 && !self.out;
        self.out = at > if self.out { 0.2 } else { 0.35 };
        pushed
    }

    pub fn sticks(&self) -> bool {
        self.rest.is_some_and(|r| r > STUCK)
    }

    pub fn whole(&self) -> bool {
        self.most > 0.99 && self.rest.is_some_and(|r| r <= STUCK)
    }
}

/// Which pad: one of the four that XInput knows, or any other by its handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PadId {
    Xbox(u32),
    Other(isize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Battery {
    Unknown,
    Wired,
    /// From 0, empty, to 3, full.
    Level(u8),
}

/// The buttons that have a place on the picture. A pad that is no Xbox pad has the four of the cross and others from
/// [`OTHER`] on, which have only numbers.
pub mod button {
    pub const UP: u8 = 0;
    pub const DOWN: u8 = 1;
    pub const LEFT: u8 = 2;
    pub const RIGHT: u8 = 3;
    pub const MENU: u8 = 4;
    pub const VIEW: u8 = 5;
    pub const LS: u8 = 6;
    pub const RS: u8 = 7;
    pub const LB: u8 = 8;
    pub const RB: u8 = 9;
    pub const A: u8 = 10;
    pub const B: u8 = 11;
    pub const X: u8 = 12;
    pub const Y: u8 = 13;
    pub const COUNT: u8 = 14;
    pub const OTHER: u8 = 16;
    /// What fits into the bits of a report.
    pub const MOST: u8 = 64 - OTHER;
}

/// What a pad says at once.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Report {
    /// A bit for each button that is down.
    pub buttons: u64,
    pub sticks: [(f32, f32); 2],
    pub triggers: [f32; 2],
}

/// What a pad has, for one that is no Xbox pad.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Parts {
    pub buttons: u8,
    pub cross: bool,
    pub sticks: [bool; 2],
    pub triggers: bool,
}

#[derive(Clone, Debug)]
pub struct Pad {
    pub id: PadId,
    pub there: bool,
    pub parts: Parts,
    pub battery: Battery,
    pub buttons: Presses<u8>,
    pub sticks: [Stick; 2],
    pub triggers: [Trigger; 2],
    pub rate: Rate,
    /// Which of its two motors were told to run.
    pub shaken: [bool; 2],
    last: Report,
}

impl Pad {
    pub fn new(id: PadId, parts: Parts) -> Pad {
        Pad {
            id,
            there: true,
            parts,
            battery: Battery::Unknown,
            buttons: Presses::default(),
            sticks: Default::default(),
            triggers: Default::default(),
            rate: Rate::default(),
            shaken: [false; 2],
            last: Report::default(),
        }
    }

    pub fn xbox(slot: u32) -> Pad {
        let parts = Parts {
            buttons: 0,
            cross: true,
            sticks: [true; 2],
            triggers: true,
        };
        Pad::new(PadId::Xbox(slot), parts)
    }

    pub fn is_xbox(&self) -> bool {
        matches!(self.id, PadId::Xbox(_))
    }

    /// The buttons it has.
    pub fn all(&self) -> Vec<u8> {
        match self.is_xbox() {
            true => (0..button::COUNT).collect(),
            false => (0..if self.parts.cross { 4 } else { 0 })
                .chain((0..self.parts.buttons).map(|b| b + button::OTHER))
                .collect(),
        }
    }

    pub fn touched(&self) -> bool {
        self.buttons.iter().next().is_some()
            || self.triggers.iter().any(|t| t.most > 0.35)
            || self.sticks.iter().any(|s| s.touched)
    }

    /// The same as before but later, or something new. Whether anything is to be drawn, and whether it was a person's doing.
    fn report(&mut self, report: Report, reports: u32, when: When) -> (bool, bool) {
        let mut pushed = false;
        let mut news = report != self.last;
        for bit in 0..64 {
            let (now, before) = (report.buttons >> bit & 1, self.last.buttons >> bit & 1);
            if now > before {
                pushed |= self.buttons.down(bit as u8, when);
            } else if now < before {
                self.buttons.up(bit as u8, when);
            }
        }
        self.last = report;
        let had = |pad: &Pad| {
            let rest = |s: &Stick| s.rest;
            (
                pad.sticks.each_ref().map(rest),
                pad.triggers.each_ref().map(|t| t.rest),
            )
        };
        let before = had(self);
        for (stick, at) in self.sticks.iter_mut().zip(report.sticks) {
            pushed |= stick.to(at, when.at);
        }
        for (trigger, at) in self.triggers.iter_mut().zip(report.triggers) {
            pushed |= trigger.to(at, when.at);
        }
        news |= had(self) != before;
        // It is told as a number alone, which seldom changes.
        let hertz = self.rate.hertz();
        news |= reports > 0 && self.rate.add(reports, when.at) && self.rate.hertz() != hertz;
        (news, pushed)
    }

    fn let_go(&mut self) {
        self.buttons.let_go();
        // A pad that speaks only when something changes may have changed since, and this is asked again.
        self.last = Report::default();
        for stick in &mut self.sticks {
            (stick.at, stick.out) = ((0., 0.), false);
            stick.settle = Settle::default();
        }
        for trigger in &mut self.triggers {
            (trigger.at, trigger.out) = (0., false);
            trigger.settle = Settle::default();
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct State {
    pub keys: Presses<Code>,
    /// The keys that are not on the board, and what Windows takes each for ([`crate::keys::other`]).
    pub others: BTreeMap<Code, u16>,
    /// The most that were held at once.
    pub most: usize,
    pub esc: Option<Instant>,
    pub mouse: Mouse,
    pub pads: Vec<Pad>,
    /// The pad that is shown: the one that was last touched.
    pub shown: usize,
    /// What a person last touched, and how often one was: a device that is touched is the one to look at.
    pub touched: (Option<Device>, u64),
}

impl State {
    fn touch(&mut self, device: Device) {
        self.touched = (Some(device), self.touched.1 + 1);
    }

    /// Each of these says whether there is something new to draw.
    pub fn key_down(&mut self, code: Code, other: Option<u16>, when: When) -> bool {
        if !self.keys.down(code, when) {
            return false;
        }
        if let Some(other) = other {
            self.others.insert(code, other);
        }
        self.most = self.most.max(self.keys.held());
        if code == ESC {
            self.esc = Some(when.at);
        }
        self.touch(Device::Keyboard);
        true
    }

    pub fn key_up(&mut self, code: Code, when: When) -> bool {
        if code == ESC {
            self.esc = None;
        }
        self.keys.up(code, when)
    }

    /// A click is not a touch: whether it was at one of the window's own buttons is not known here.
    pub fn button(&mut self, button: Button, down: bool, when: When) -> bool {
        match down {
            true => self.mouse.buttons.down(button, when),
            false => self.mouse.buttons.up(button, when),
        }
    }

    pub fn wheel(&mut self, delta: i32, when: When) -> bool {
        let turned = self.mouse.wheel(delta, when);
        if turned {
            self.touch(Device::Mouse);
        }
        turned
    }

    /// The mouse `from` reported that it moved.
    pub fn moved(&mut self, from: isize, when: When) -> bool {
        if self.mouse.from != from {
            self.mouse.from = from;
            self.mouse.rate = Rate::default();
        }
        self.mouse.rate.add(1, when.at)
    }

    /// A pad is there. It may have been before.
    pub fn pad_came(&mut self, pad: Pad) -> bool {
        match self.pads.iter_mut().find(|p| p.id == pad.id) {
            Some(known) => !std::mem::replace(&mut known.there, true),
            None => {
                self.pads.push(pad);
                // One that is gone and was not tried is of no interest.
                if self.pad().is_some_and(|p| !p.there && !p.touched()) {
                    self.shown = self.pads.len() - 1;
                }
                true
            }
        }
    }

    pub fn pad_left(&mut self, id: PadId) -> bool {
        let Some(pad) = self.pads.iter_mut().find(|p| p.id == id) else {
            return false;
        };
        pad.let_go();
        let was = std::mem::replace(&mut pad.there, false);
        if self.pad().is_some_and(|p| !p.there && !p.touched()) {
            if let Some(other) = self.pads.iter().position(|p| p.there) {
                self.shown = other;
            }
        }
        was
    }

    /// The pad says this, in so many reports since the last time. A pad that has nothing new to say is asked all the same,
    /// with no report: a stick that is let go comes to rest while nothing changes.
    pub fn pad_says(&mut self, id: PadId, report: Report, reports: u32, when: When) -> bool {
        let Some(at) = self.pads.iter().position(|p| p.id == id) else {
            return false;
        };
        let (news, pushed) = self.pads[at].report(report, reports, when);
        if pushed {
            self.shown = at;
            self.touch(Device::Pad);
        }
        news && at == self.shown
    }

    /// How a pad is found when it is first asked. What is held then was not pressed to be seen: the pad may lie under something.
    /// It is counted, and no touch.
    pub fn pad_is(&mut self, id: PadId, report: Report, when: When) -> bool {
        let Some(at) = self.pads.iter().position(|p| p.id == id) else {
            return false;
        };
        self.pads[at].report(report, 0, when).0 && at == self.shown
    }

    /// Time went by for the pads that speak only when something changes.
    pub fn tick(&mut self, when: When) -> bool {
        let mut news = false;
        for at in 0..self.pads.len() {
            let pad = &self.pads[at];
            if let (PadId::Other(_), true) = (pad.id, pad.there) {
                news |= self.pad_says(pad.id, pad.last, 0, when);
            }
        }
        news
    }

    pub fn battery(&mut self, id: PadId, battery: Battery) -> bool {
        match self.pads.iter_mut().find(|p| p.id == id) {
            Some(pad) => std::mem::replace(&mut pad.battery, battery) != battery,
            None => false,
        }
    }

    pub fn pad(&self) -> Option<&Pad> {
        self.pads.get(self.shown)
    }

    /// The same, but for one that went before it was tried: that is as if it never was there.
    pub fn known_pad(&self) -> Option<&Pad> {
        self.pad().filter(|p| p.there || p.touched())
    }

    pub fn pad_mut(&mut self) -> Option<&mut Pad> {
        self.pads.get_mut(self.shown)
    }

    /// The window is no longer in front: nothing is heard of what is held. Each of the two threads that listen says so of its
    /// own devices: they hear of it one after the other, and by then the other may have begun anew.
    pub fn let_go(&mut self) {
        self.keys.let_go();
        self.esc = None;
        self.mouse.buttons.let_go();
        let others = self.pads.iter_mut().filter(|p| !p.is_xbox());
        others.for_each(Pad::let_go);
    }

    /// The same for the pads that XInput knows.
    pub fn xbox_let_go(&mut self) {
        let own = self.pads.iter_mut().filter(|p| p.is_xbox());
        own.for_each(Pad::let_go);
    }

    /// Begins anew, with the pads that are there.
    pub fn forget(&mut self) {
        let old = std::mem::take(self);
        self.touched = (None, old.touched.1 + 1);
        for pad in old.pads.into_iter().filter(|p| p.there) {
            let mut new = Pad::new(pad.id, pad.parts);
            new.battery = pad.battery;
            // What is held stays held, and is not pressed anew.
            new.last = pad.last;
            self.pads.push(new);
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A clock that goes when it is told.
    #[derive(Clone, Copy)]
    pub struct Clock(Instant, Duration);

    impl Clock {
        #[allow(clippy::new_without_default)]
        pub fn new() -> Clock {
            Clock(Instant::now(), Duration::ZERO)
        }

        pub fn after(&mut self, ms: f32) -> When {
            self.1 += Duration::from_secs_f32(ms / 1000.);
            When {
                at: self.0 + self.1,
                tick: self.1.as_millis() as u32 / 16 * 16,
            }
        }
    }

    #[test]
    fn a_switch_that_makes_two_of_one_press_is_found() {
        let (mut state, mut t) = (State::default(), Clock::new());
        for gap in [200., 200., 18., 200., 9., 25.] {
            assert!(state.key_down(0x12, None, t.after(gap)));
            // Held keys repeat.
            assert!(!state.key_down(0x12, None, t.after(20.)));
            assert!(state.key_up(0x12, t.after(20.)));
        }
        let press = state.keys.get(0x12).unwrap();
        assert_eq!((press.times, press.extra), (3, 3));
        assert_eq!(press.gap.as_millis(), 9);
        assert_eq!(state.keys.bad().len(), 1);
    }

    #[test]
    fn fast_fingers_and_a_slow_computer_are_no_fault() {
        let (mut state, mut t) = (State::default(), Clock::new());
        for _ in 0..20 {
            state.button(Button::Left, true, t.after(40.));
            state.button(Button::Left, false, t.after(40.));
        }
        assert_eq!(state.mouse.buttons.times(Button::Left), 20);
        // All that was done in 300 ms is heard of in one.
        let now = t.after(300.);
        for (n, down) in [true, false, true, false].into_iter().enumerate() {
            let when = When {
                at: now.at + Duration::from_micros(n as u64),
                tick: now.tick + n as u32 * 64,
            };
            state.button(Button::Right, down, when);
        }
        assert_eq!(state.mouse.buttons.times(Button::Right), 2);
        assert!(state.mouse.buttons.bad().is_empty());
    }

    #[test]
    fn the_most_keys_at_once_and_those_that_were_down_before() {
        let (mut state, mut t) = (State::default(), Clock::new());
        assert!(!state.key_up(0x1c, t.after(1.)));
        assert!(!state.keys.seen(0x1c));
        for code in [0x1e, 0x1f, 0x20] {
            state.key_down(code, None, t.after(5.));
        }
        state.key_up(0x1e, t.after(5.));
        state.key_down(0x21, None, t.after(5.));
        assert_eq!((state.most, state.keys.held()), (3, 3));
        state.let_go();
        assert_eq!((state.most, state.keys.held()), (3, 0));
        // Pressed when the window is back, however soon.
        state.key_down(0x1f, None, t.after(5.));
        assert!(state.keys.bad().is_empty());
    }

    #[test]
    fn the_rate_is_that_of_a_mouse_that_moves() {
        for (hertz, jitter) in [(125., 1.), (1000., 0.2), (8000., 0.03)] {
            let (mut state, mut t) = (State::default(), Clock::new());
            for n in 0..(hertz as u32 * 2) {
                // It stands still now and then.
                let still = n % (hertz as u32 / 2) == 0;
                let pause = if still { 500. } else { 0. };
                let uneven = if n % 2 == 0 { jitter } else { -jitter };
                state.moved(7, t.after(1000. / hertz + uneven + pause));
            }
            assert_eq!(state.mouse.rate.hertz(), Some(hertz as u32));
            assert_eq!(state.touched.1, 0, "a mouse that only moves is no touch");
            state.moved(8, t.after(1.));
            assert_eq!(state.mouse.rate.hertz(), None, "another mouse");
        }
        assert_eq!(Rate::default().hertz(), None);
    }

    #[test]
    fn a_wheel_that_slips_is_told_from_one_that_is_turned_back() {
        let (mut state, mut t) = (State::default(), Clock::new());
        for delta in [120, 120, 120, -120, -120] {
            assert!(state.wheel(delta, t.after(40.)));
        }
        assert_eq!((state.mouse.up, state.mouse.down), (3, 2));
        assert_eq!(state.mouse.slips, 0);
        state.wheel(120, t.after(40.));
        state.wheel(-120, t.after(40.));
        assert_eq!(state.mouse.slips, 1, "down, up and down in 80 ms");
        // A fine wheel, and one that is turned back by hand.
        let (mut state, mut t) = (State::default(), Clock::new());
        for _ in 0..8 {
            state.wheel(30, t.after(5.));
        }
        assert_eq!((state.mouse.up, state.mouse.slips), (2, 0));
        for delta in [-120, 120, -120] {
            state.wheel(delta, t.after(300.));
        }
        assert_eq!(state.mouse.slips, 0);
        // Up, down, down and up, two of them at once.
        let (mut state, mut t) = (State::default(), Clock::new());
        for delta in [120, -240, 120] {
            state.wheel(delta, t.after(40.));
        }
        assert_eq!((state.mouse.up, state.mouse.down), (2, 2));
        assert_eq!(state.mouse.slips, 0);
        state.wheel(-240, t.after(40.));
        assert_eq!(state.mouse.slips, 1, "down, up and down");
    }

    fn with_pad() -> (State, Clock) {
        let mut state = State::default();
        assert!(state.pad_came(Pad::xbox(0)));
        (state, Clock::new())
    }

    fn stick(state: &mut State, at: (f32, f32), when: When) -> bool {
        let report = Report {
            sticks: [at, (0., 0.)],
            ..Default::default()
        };
        state.pad_says(PadId::Xbox(0), report, 1, when)
    }

    #[test]
    fn a_stick_is_judged_only_when_it_was_let_go() {
        let (mut state, mut t) = with_pad();
        let off = |s: &State| s.pad().unwrap().sticks[0].off();
        for _ in 0..1000 {
            stick(&mut state, (0.1, 0.), t.after(1.));
        }
        assert_eq!(off(&state), None, "nobody touched it");
        assert_eq!(state.touched.1, 0, "a stick that drifts is no touch");
        for step in 0..100 {
            stick(&mut state, (step as f32 / 100., 0.), t.after(1.));
        }
        assert_eq!(state.touched, (Some(Device::Pad), 1));
        for step in (8..100).rev() {
            stick(&mut state, (step as f32 / 100., 0.03), t.after(1.));
        }
        assert_eq!(off(&state), None, "it just came back");
        for _ in 0..600 {
            stick(&mut state, (0.085, 0.03), t.after(1.));
        }
        assert!((off(&state).unwrap() - 0.0901).abs() < 0.001);
        assert!(state.pad().unwrap().sticks[0].drifts());
        // Let go again, it finds the middle.
        stick(&mut state, (1., 0.), t.after(1.));
        for _ in 0..600 {
            stick(&mut state, (0.01, 0.), t.after(1.));
        }
        assert!(!state.pad().unwrap().sticks[0].drifts());
    }

    #[test]
    fn a_stick_that_goes_round_is_measured_even_when_it_goes_fast() {
        for (reports, way) in [(400, 1.), (30, 1.), (30, -1.)] {
            let (mut state, mut t) = with_pad();
            for n in 0..=reports {
                let a = way * std::f32::consts::TAU * n as f32 / reports as f32;
                stick(&mut state, (0.95 * a.cos(), 0.95 * a.sin()), t.after(1.));
                // Including the starting direction, 68 five-degree sectors are required.
                let sectors = 1 + (72 * n + reports / 2) / reports;
                assert_eq!(
                    state.pad().unwrap().sticks[0].error().is_some(),
                    sectors >= 68
                );
            }
            let error = state.pad().unwrap().sticks[0].error().unwrap();
            assert!((error - 0.05).abs() < 0.001, "{error}");
        }
    }

    #[test]
    fn a_trigger_goes_all_the_way_and_back() {
        let (mut state, mut t) = with_pad();
        let mut press = |state: &mut State, most: f32, rest: f32| {
            for n in 0..700 {
                let triggers = [if n < 100 { most } else { rest }, 0.];
                let report = Report {
                    triggers,
                    ..Default::default()
                };
                state.pad_says(PadId::Xbox(0), report, 0, t.after(1.));
            }
            let trigger = state.pad().unwrap().triggers[0].clone();
            (trigger.whole(), trigger.sticks())
        };
        assert_eq!(press(&mut state, 0.8, 0.), (false, false));
        assert_eq!(press(&mut state, 1., 0.), (true, false));
        assert_eq!(press(&mut state, 1., 0.1), (false, true));
    }

    #[test]
    fn pads_come_and_go() {
        let (mut state, mut t) = with_pad();
        assert!(state.pad_came(Pad::xbox(1)));
        assert!(!state.pad_came(Pad::xbox(1)));
        let press = Report {
            buttons: 1 << button::A,
            ..Default::default()
        };
        assert!(state.pad_says(PadId::Xbox(1), press, 1, t.after(1.)));
        assert_eq!(state.shown, 1, "the one that is touched is shown");
        // It is pulled out with a button held, and what it did stays.
        assert!(state.pad_left(PadId::Xbox(1)));
        let pad = state.pad().unwrap();
        assert!(!pad.there && pad.buttons.seen(button::A) && pad.buttons.held() == 0);
        state.forget();
        assert_eq!((state.pads.len(), state.shown), (1, 0));
        assert_eq!(state.pad().unwrap().id, PadId::Xbox(0));
        assert_eq!(state.touched.0, None);
    }

    #[test]
    fn other_pads_rest_while_they_say_nothing() {
        let mut t = Clock::new();
        let mut state = State::default();
        let parts = Parts {
            buttons: 13,
            cross: true,
            sticks: [true; 2],
            triggers: false,
        };
        let id = PadId::Other(9);
        state.pad_came(Pad::new(id, parts));
        assert_eq!(state.pad().unwrap().all().len(), 17);
        for x in [0.9, 0.02] {
            let sticks = [(x, 0.), (0., 0.)];
            let report = Report {
                sticks,
                ..Default::default()
            };
            state.pad_says(id, report, 1, t.after(10.));
        }
        for _ in 0..7 {
            state.tick(t.after(100.));
        }
        assert_eq!(state.pad().unwrap().sticks[0].off(), Some(0.02));
        // Let go while another window was in front, of which it is not told.
        let pushed = Report {
            sticks: [(0.9, 0.), (0., 0.)],
            triggers: [1., 0.],
            ..Default::default()
        };
        state.pad_says(id, pushed, 1, t.after(10.));
        state.let_go();
        let touches = state.touched.1;
        for _ in 0..7 {
            state.tick(t.after(100.));
        }
        let pad = state.pad().unwrap();
        assert_eq!((pad.sticks[0].at, pad.triggers[0].at), ((0., 0.), 0.));
        assert_eq!(pad.triggers[0].rest, None, "nobody saw it come back");
        assert_eq!(state.touched.1, touches);
        // The other thread is late, and does not undo what this one heard since.
        state.pad_says(id, pushed, 1, t.after(10.));
        state.pad_came(Pad::xbox(0));
        state.pad_says(PadId::Xbox(0), pushed, 1, t.after(10.));
        let at = |s: &State| [0, 1].map(|n| s.pads[n].triggers[0].at);
        state.xbox_let_go();
        assert_eq!(at(&state), [1., 0.]);
        state.pad_says(PadId::Xbox(0), pushed, 1, t.after(10.));
        state.let_go();
        assert_eq!(at(&state), [0., 1.]);
    }

    #[test]
    fn what_is_held_when_it_begins_anew_is_not_pressed_again() {
        let (mut state, mut t) = with_pad();
        let held = Report {
            buttons: 1 << button::B,
            ..Default::default()
        };
        state.pad_says(PadId::Xbox(0), held, 1, t.after(1.));
        state.forget();
        state.pad_says(PadId::Xbox(0), held, 1, t.after(1.));
        assert!(!state.pad().unwrap().touched());
    }

    #[test]
    fn a_pad_that_lies_under_something_is_not_touched_until_it_is() {
        let (mut state, mut t) = with_pad();
        let mut lies = Report {
            buttons: 1 << button::Y,
            sticks: [(0., 0.), (-0.6, 0.2)],
            ..Default::default()
        };
        assert!(state.pad_is(PadId::Xbox(0), lies, t.after(1.)));
        for _ in 0..100 {
            state.pad_says(PadId::Xbox(0), lies, 1, t.after(1.));
        }
        assert_eq!(state.touched, (None, 0));
        assert!(state.pad().unwrap().buttons.is_down(button::Y));
        lies.buttons |= 1 << button::A;
        state.pad_says(PadId::Xbox(0), lies, 1, t.after(1.));
        assert_eq!(state.touched, (Some(Device::Pad), 1));
    }
}
