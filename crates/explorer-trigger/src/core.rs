//! What is heard, put together: whether a key was meant for a list, and what to tell the [`Machine`] and to ask of File
//! Explorer.

use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use windows::Win32::UI::Input::KeyboardAndMouse::*;

use crate::before::{near_key, since, Before, Focus, List, Meant, Tick};
use crate::early::{Early, Seen, Verdict};
use crate::machine::{Effect, Key, Machine, Options, Reading, Up, GIVE_UP};
use crate::reader::{Ask, Reader, Said, Way};
use crate::trigger::{Act, From};
use crate::typing::Typing;
use crate::win::{self, Ear, Event, Heard, Hooks};

/// After a key, until what it did to the focus is known.
pub const SETTLE: Duration = Duration::from_millis(30);
/// After the selection changed, until it is looked at ahead of a key: not while an arrow key is held.
const AHEAD: Duration = Duration::from_millis(60);
/// Between two looks whether a key that is down is so still.
const WATCH: Duration = Duration::from_millis(100);
/// Between two looks whether all is as it should be, in case Windows did not say something.
const CHECK: Duration = Duration::from_secs(5);
/// Windows tells that a window comes to the front some moments before it says so when asked. Until then it is asked this
/// often, and no longer than this: it may have been another one's turn. A busy computer takes seconds.
const COMES: Duration = Duration::from_millis(10);
const COMES_BY: Duration = Duration::from_secs(10);
/// One that takes no longer than this is taken to be there since it was told. After that it is since it is seen there: a key
/// before that was another window's.
const SOON: i32 = 500;
/// Later than this a key comes only when the computer is busy, and then it counts from when it was pressed.
const LATE: i32 = 32;

pub enum Tell {
    Set(Options),
    Forget,
    Retry,
    Said(Box<Said>),
    End,
}

/// The windows of File Explorer that are listened to are those in front, and the one the preview is of.
struct Front {
    window: isize,
    /// File Explorer's, or none.
    process: Option<u32>,
}

/// A window that is about to be in front.
struct Coming {
    window: isize,
    tick: Tick,
    look: Instant,
    until: Instant,
}

impl Coming {
    /// Since when it is in front, when it is seen there.
    fn since(&self, seen: Tick) -> Tick {
        if since(self.tick, seen) <= SOON {
            self.tick
        } else {
            seen
        }
    }
}

/// A key whose meaning is not known yet.
struct Wait {
    press: u64,
    key: Key,
    at: Instant,
    tick: Tick,
    found: Focus,
    until: Instant,
}

pub struct Core<W: Way, A> {
    ear: Ear,
    act: A,
    reader: Reader<W>,
    options: Options,
    machine: Machine,
    typing: Typing,
    before: Before,
    front: Front,
    coming: Option<Coming>,
    hooks: Vec<Hooks>,
    waits: Vec<Wait>,
    /// A Space that came while no window was in front.
    early: Option<Early>,
    /// The window that was in front last, while none is.
    left: isize,
    /// What was written while none was: nobody knows what in.
    blind: Typing,
    /// Windows that show what an input method has.
    compositions: Vec<isize>,
    /// Counts the changes of selection and focus in the list in front.
    stirs: u64,
    ahead: Option<Instant>,
    /// What is selected in it, as long as nothing changed since.
    known: Option<Reading>,
    /// What was selected, and when that changed.
    was: Option<(Reading, Tick)>,
    /// Ctrl, Shift, Alt and Windows, by the keys that came: right in the order of the keys, where Windows says how it is now.
    modifiers: Vec<u16>,
    watch: Option<Instant>,
    /// Whether the last look found a key up that nobody saw come up.
    up: bool,
    check: Instant,
    works: Option<bool>,
}

impl<W: Way, A: FnMut(Act)> Core<W, A> {
    pub fn new(ear: Ear, reader: Reader<W>, options: Options, act: A) -> Core<W, A> {
        Core {
            ear,
            act,
            reader,
            options,
            machine: Machine::new(options),
            typing: Typing::default(),
            before: Before::default(),
            front: Front {
                window: 0,
                process: None,
            },
            coming: None,
            hooks: Vec::new(),
            waits: Vec::new(),
            early: None,
            left: 0,
            blind: Typing::default(),
            compositions: Vec::new(),
            stirs: 0,
            ahead: None,
            known: None,
            was: None,
            modifiers: Vec::new(),
            watch: None,
            up: false,
            check: Instant::now(),
            works: None,
        }
    }

    pub fn run(mut self, told: &Receiver<Tell>) {
        self.begin();
        loop {
            let now = Instant::now();
            let most = self.due().map(|due| due.saturating_duration_since(now));
            let heard = self.ear.listen(most);
            for tell in told.try_iter() {
                match tell {
                    Tell::Set(options) => self.set(options),
                    Tell::Forget => {
                        self.machine.forget();
                        self.listen_to();
                    }
                    Tell::Retry => self.begin(),
                    Tell::Said(said) => self.said(*said),
                    Tell::End => return,
                }
            }
            let mut stirred = false;
            for heard in heard {
                match heard {
                    Heard::Key { key, down, at } => self.key(key, down, at),
                    Heard::Click => self.not_early(),
                    Heard::Event { event, window, at } => {
                        stirred = true;
                        self.event(event, window, at);
                    }
                    Heard::Away => {
                        self.machine.abandon();
                        self.quiet();
                    }
                    Heard::Back => self.back(),
                }
            }
            if stirred {
                self.machine.hint(Instant::now());
            }
            self.tick();
        }
    }

    fn due(&self) -> Option<Instant> {
        if !self.options.on {
            return None;
        }
        let settled = self.waits.iter().map(|w| w.until).min();
        [
            Some(self.check),
            self.machine.due(),
            self.reader.due(),
            settled,
            self.ahead,
            self.watch,
            self.coming.as_ref().map(|c| c.look),
            self.early.as_ref().map(|e| e.look),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    fn set(&mut self, options: Options) {
        let was = std::mem::replace(&mut self.options, options).on;
        let effects = self.machine.set(options);
        self.do_all(effects);
        if was != options.on {
            self.begin();
        }
    }

    /// Hears the keys, or no more, as it is set.
    fn begin(&mut self) {
        self.quiet();
        self.machine.abandon();
        self.front.window = 0;
        self.coming = None;
        self.hooks.clear();
        if self.options.on {
            self.hear_keys();
            self.look_in_front(win::tick());
        } else {
            let _ = self.ear.keys(false);
            self.works = None;
        }
    }

    fn hear_keys(&mut self) {
        let works = self.ear.keys(true).is_ok() && self.ear.has_keys();
        if self.works.replace(works) != Some(works) {
            (self.act)(Act::Works(works));
        }
    }

    /// File Explorer may be another one, and what Windows was asked to tell may be told no more.
    fn back(&mut self) {
        self.reader.ask(Ask::Forget, Instant::now());
        if self.options.on {
            self.begin();
        }
    }

    /// Forgets what was true of the window in front.
    fn quiet(&mut self) {
        self.typing.moved();
        self.before.forget();
        self.waits.clear();
        self.not_early();
        self.left = 0;
        self.blind.moved();
        self.compositions.clear();
        self.modifiers.clear();
        self.stirs += 1;
        (self.known, self.was, self.ahead) = (None, None, None);
    }

    /// Which window is in front, if it is another one.
    fn look_in_front(&mut self, at: Tick) {
        let window = win::foreground();
        if window == self.front.window {
            return;
        }
        // A key may be the first to see it, and it was there before that.
        let said = self.coming.as_ref().filter(|c| c.window == window);
        let at = said.map_or(at, |c| c.since(at));
        self.typing.moved();
        self.compositions.clear();
        self.before.composing(at, false);
        let process = win::explorer(window);
        if self.front.window != 0 {
            self.left = self.front.window;
        }
        self.front = Front { window, process };
        if window != 0 {
            self.blind.moved();
        }
        self.listen_to();
        // Whatever was known is of another window.
        self.known = None;
        // After it is listened to, so that nothing is missed in between.
        self.focus_moved(at);
    }

    /// Looks whether the window that was said to come to the front is there.
    fn comes(&mut self, now: Instant) {
        let Some(coming) = self.coming.as_mut().filter(|c| now >= c.look) else {
            return;
        };
        coming.look = now + COMES;
        let done = win::foreground() == coming.window || now >= coming.until;
        self.look_in_front(win::tick());
        if done {
            self.coming = None;
        }
    }

    /// Hears what happens in the processes it is to be heard of, and in no other.
    fn listen_to(&mut self) {
        let source = self.machine.source().map(|s| win::process(s.window));
        let wanted: Vec<u32> = [self.front.process, source].into_iter().flatten().collect();
        self.hooks.retain(|h| wanted.contains(&h.process));
        for process in wanted {
            if process != 0 && !self.hooks.iter().any(|h| h.process == process) {
                self.hooks.push(Hooks::new(process));
            }
        }
    }

    fn focus_moved(&mut self, at: Tick) {
        let focus = match self.front.process {
            Some(_) => win::now().focus,
            None => Focus::Elsewhere,
        };
        self.before.moved(at, focus);
        self.stirred(at, matches!(focus, Focus::List(_)));
    }

    /// The selection in front may be another one now.
    fn stirred(&mut self, at: Tick, list: bool) {
        self.stirs += 1;
        if let Some(known) = self.known.take() {
            self.was = Some((known, at));
        }
        self.ahead = list.then(|| Instant::now() + AHEAD);
    }

    fn event(&mut self, event: Event, window: isize, at: Tick) {
        if event == Event::Foreground {
            let first = self.early.as_mut().is_none_or(|e| e.comes(window));
            if !first || (self.is_after_early(at) && win::explorer(window).is_none()) {
                self.not_early();
            }
            let now = Instant::now();
            self.coming = Some(Coming {
                window,
                tick: at,
                look: now,
                until: now + COMES_BY,
            });
            return self.comes(now);
        }
        // The one the preview is of need not be in front: then only that something happened is of interest.
        if self.front.process != Some(win::process(window)) && win::process(window) != 0 {
            return;
        }
        match event {
            Event::Foreground => {}
            Event::Focus => {
                let focus = win::focus(window);
                self.before.moved(at, focus);
                self.stirred(at, matches!(focus, Focus::List(_)));
                if !matches!(focus, Focus::List(_)) && self.is_after_early(at) {
                    self.not_early();
                }
            }
            Event::Selection => {
                let list = matches!(win::now().focus, Focus::List(_));
                self.stirred(at, list);
            }
            Event::Pressed => {
                if matches!(win::focus(window), Focus::List(_)) {
                    self.typing.moved();
                }
            }
            Event::MenuClosed => {
                self.before.menu_closed(at);
                if self.is_after_early(at) {
                    self.not_early();
                }
            }
            Event::Window => {
                let shown = win::is_composition(window) && win::is_visible(window);
                self.compositions.retain(|w| *w != window);
                if shown {
                    self.compositions.push(window);
                }
                self.before.composing(at, !self.compositions.is_empty());
            }
        }
    }

    fn key(&mut self, code: u16, down: bool, tick: Tick) {
        if !self.options.on {
            return;
        }
        let key = match VIRTUAL_KEY(code) {
            VK_SPACE => Some(Key::Space),
            VK_RETURN => Some(Key::Enter),
            VK_ESCAPE => Some(Key::Esc),
            _ => None,
        };
        let late = since(tick, win::tick());
        let now = Instant::now();
        let ago = if late > LATE { late } else { 0 };
        let ago = Duration::from_millis(ago.unsigned_abs().into());
        let at = now.checked_sub(ago).unwrap_or(now);
        self.modifier(code, down);
        // Any key after it, but not that Space itself, which repeats while it is down.
        let repeats = key == Some(Key::Space) && self.machine.is_down(Key::Space);
        if down && !repeats {
            self.not_early();
        }
        let Some(key) = key else {
            // However late it is: the Space after it is not as late.
            if down {
                self.other_key(code, at);
            }
            return;
        };
        if !down {
            let effects = self.machine.up(key, Up::At(at));
            return self.do_all(effects);
        }
        if self.machine.is_down(key) {
            return;
        }
        self.watch = Some(now + WATCH);
        self.up = false;
        // One that is late may be older than that no window is in front.
        if key == Key::Space && ago.is_zero() && self.comes_early(at, tick) {
            return;
        }
        let Some(found) = self.can_act(key, at).filter(|_| ago < GIVE_UP) else {
            return self.machine.pass(key);
        };
        let list = match found {
            Focus::List(list) => Some(list),
            _ => None,
        };
        let (press, effects) = self.machine.press(key, list, at);
        self.do_all(effects);
        if let Some(press) = press {
            self.waits.push(Wait {
                press,
                key,
                at,
                tick,
                found,
                until: now + SETTLE,
            });
        }
    }

    /// Where the focus is, if this key can be one that does something.
    fn can_act(&mut self, key: Key, at: Instant) -> Option<Focus> {
        self.look_in_front(win::tick());
        self.front.process?;
        let now = win::now();
        // It may have changed just now.
        if now.window != self.front.window {
            return None;
        }
        let list = matches!(now.focus, Focus::List(_));
        let held = win::held();
        let shift = held.shift
            || self
                .modifiers
                .iter()
                .any(|m| SHIFTS.contains(&VIRTUAL_KEY(*m)));
        let others = held.ctrl || held.alt || held.win;
        let others = others
            || self
                .modifiers
                .iter()
                .any(|m| !SHIFTS.contains(&VIRTUAL_KEY(*m)));
        self.modifiers.retain(|m| win::is_down(VIRTUAL_KEY(*m)));
        // Of a file's name, with Shift or without.
        let typed = list
            && !others
            && !now.busy
            && match key {
                Key::Space => self.typing.space(at),
                Key::Enter | Key::Esc => !shift && self.typing.ends(),
            };
        if typed || shift || others || now.busy {
            return None;
        }
        // Enter may have moved the focus on already, to what it opened.
        (list || key == Key::Enter).then_some(now.focus)
    }

    /// Whether this Space came while no window is in front, and may be for the one that comes.
    fn comes_early(&mut self, at: Instant, tick: Tick) -> bool {
        let now = win::now();
        if now.window != 0 {
            return false;
        }
        let typed = self.typing.space(at) || self.blind.space(at);
        let held = win::held();
        let held = held.ctrl || held.shift || held.alt || held.win || !self.modifiers.is_empty();
        self.look_in_front(win::tick());
        // The next space is one more too, though what was typed in the window that is gone is forgotten.
        if typed && self.front.window == 0 {
            self.blind.letter(at);
        }
        // One that is gone may have gone for this very key.
        if typed || held || now.busy || !win::is_visible(self.left) {
            return false;
        }
        // Without them nobody would know of a click.
        if self.ear.clicks(true).is_err() {
            return false;
        }
        // Nor of one that came after the key and before they are heard: there is something newer than the key then, or, with
        // both in one step of the clock, the button is still down. That may be no click, but nobody can tell. To hear the
        // mouse all the time instead would wake this thread at every move of it.
        let newer = win::last_input().is_none_or(|last| since(tick, last) > 0);
        let missed = newer || win::is_button_down();
        let press = if missed {
            None
        } else {
            let (press, effects) = self.machine.press(Key::Space, None, at);
            self.do_all(effects);
            press
        };
        let Some(press) = press else {
            let _ = self.ear.clicks(false);
            return false;
        };
        let mut early = Early::new(press, at, tick, Instant::now());
        if let Some(coming) = &self.coming {
            early.comes(coming.window);
        }
        self.early = Some(early);
        true
    }

    /// Whether something that was told happened after a Space that waits.
    fn is_after_early(&self, at: Tick) -> bool {
        self.early.as_ref().is_some_and(|e| since(e.tick, at) > 0)
    }

    /// The Space that came while no window was in front does nothing.
    fn not_early(&mut self) {
        if let Some(early) = self.end_early() {
            let effects = self.machine.meant(early.press, false, None, Instant::now());
            self.do_all(effects);
        }
    }

    fn end_early(&mut self) -> Option<Early> {
        let early = self.early.take()?;
        let _ = self.ear.clicks(false);
        Some(early)
    }

    fn look_early(&mut self, now: Instant) {
        let Some(early) = self.early.as_mut().filter(|e| now >= e.look) else {
            return;
        };
        early.look = now + COMES;
        self.look_in_front(win::tick());
        let found = win::now();
        // It changed just now.
        if found.window != self.front.window {
            return;
        }
        let seen = Seen {
            window: found.window,
            explorer: self.front.process.is_some(),
            focus: found.focus,
            focused: found.focused != 0,
            busy: found.busy && !found.captured,
            clicked: found.captured,
        };
        let verdict = self.early.as_mut().map(|e| e.see(seen, now));
        let list = match verdict {
            Some(Verdict::List(list)) => list,
            Some(Verdict::Nothing) => return self.not_early(),
            Some(Verdict::Wait) | None => return,
        };
        match self.before.meant(win::tick(), found.focus) {
            Meant::List(meant) if meant == list => {
                if let Some(Early { press, .. }) = self.end_early() {
                    self.reader.ask(Ask::Press(press, list), now);
                    let effects = self.machine.meant(press, true, None, now);
                    self.do_all(effects);
                }
            }
            Meant::Composing => self.not_early(),
            // The focus is there only just now.
            Meant::List(_) | Meant::Other => {}
        }
    }

    fn modifier(&mut self, code: u16, down: bool) {
        let all = [
            VK_SHIFT,
            VK_LSHIFT,
            VK_RSHIFT,
            VK_CONTROL,
            VK_LCONTROL,
            VK_RCONTROL,
            VK_MENU,
            VK_LMENU,
            VK_RMENU,
            VK_LWIN,
            VK_RWIN,
        ];
        if all.contains(&VIRTUAL_KEY(code)) {
            self.modifiers.retain(|m| *m != code);
            if down {
                self.modifiers.push(code);
            }
        }
    }

    /// A key that opens and closes nothing: a letter, or one that moves on from what was typed.
    fn other_key(&mut self, code: u16, at: Instant) {
        self.look_in_front(win::tick());
        if self.front.window == 0 && win::writes(code, 0) {
            self.blind.letter(at);
        }
        if self.front.process.is_none() {
            return;
        }
        let now = win::now();
        if now.busy || !matches!(now.focus, Focus::List(_)) {
            return;
        }
        match VIRTUAL_KEY(code) {
            VK_LEFT | VK_UP | VK_RIGHT | VK_DOWN | VK_PRIOR | VK_NEXT | VK_HOME | VK_END
            | VK_TAB => {
                // Among the words of an input method they move too, and that goes on.
                if self.compositions.is_empty() {
                    self.typing.moved();
                }
            }
            _ => {
                let held = win::held();
                let command = (held.ctrl || held.alt || held.win) && !held.right_alt;
                if !command && win::writes(code, now.focused) {
                    let letter = self.typing.letter(at);
                    let ask = Ask::InputMethod(letter, now.focused);
                    self.reader.ask(ask, Instant::now());
                }
            }
        }
    }

    fn said(&mut self, said: Said) {
        let now = Instant::now();
        let effects = match said {
            Said::Press(press, reading) => self.machine.read(press, reading, now),
            Said::Look(look, reading) => self.machine.looked(look, reading, now),
            Said::Ahead(stirs, reading) => {
                if stirs == self.stirs {
                    self.known = reading;
                }
                return;
            }
            Said::InputMethod(letter, has) => {
                if has {
                    self.typing.has_input_method(letter);
                }
                return;
            }
        };
        self.do_all(effects);
    }

    fn tick(&mut self) {
        if !self.options.on {
            return;
        }
        let now = Instant::now();
        self.settle(now);
        self.comes(now);
        self.look_early(now);
        if let Some(source) = self.machine.source() {
            let effects = self.machine.stands(source, win::standing(source));
            self.do_all(effects);
        }
        let effects = self.machine.tick(now);
        self.do_all(effects);
        self.reader.tick(now);
        if self.ahead.is_some_and(|at| now >= at) {
            self.ahead = None;
            if let Focus::List(list) = win::now().focus {
                self.reader.ask(Ask::Ahead(self.stirs, list), now);
            }
        }
        if self.watch.is_some_and(|at| now >= at) {
            self.watch_keys(now);
        }
        if now >= self.check {
            self.check = now + CHECK;
            if !self.ear.has_keys() {
                self.hear_keys();
            }
            self.look_in_front(win::tick());
        }
    }

    /// Says of the keys that waited for it whom they were for.
    fn settle(&mut self, now: Instant) {
        while let Some(at) = self.waits.iter().position(|w| now >= w.until) {
            let wait = self.waits.remove(at);
            let meant = self.before.meant(wait.tick, wait.found);
            if meant == Meant::Composing {
                self.typing.composed(wait.at);
            }
            let list = match (meant, wait.found, wait.key) {
                // It is that list still, or it was Enter, which leads to another.
                (Meant::List(list), Focus::List(found), _) if list == found => Some(list),
                (Meant::List(list), _, Key::Enter) => Some(list),
                _ => None,
            };
            let selected = list.and_then(|list| self.selected_before(list, wait.tick));
            let effects = self
                .machine
                .meant(wait.press, list.is_some(), selected, now);
            self.do_all(effects);
        }
    }

    /// What was selected when a key came, if that has changed since and is known.
    fn selected_before(&self, list: List, key: Tick) -> Option<Reading> {
        let (reading, changed) = self.was.as_ref()?;
        (near_key(*changed, key) && reading.view == list.view).then(|| reading.clone())
    }

    /// Of a key that is down and comes up where nobody sees it, Windows knows at least that it is up.
    fn watch_keys(&mut self, now: Instant) {
        let keys = [
            (Key::Space, VK_SPACE),
            (Key::Enter, VK_RETURN),
            (Key::Esc, VK_ESCAPE),
        ];
        let mut down = keys.iter().filter(|k| self.machine.is_down(k.0)).peekable();
        if down.peek().is_none() {
            self.watch = None;
            return;
        }
        let up = down.all(|k| !win::is_down(k.1));
        // That it came up may be on its way here.
        if up && self.up {
            self.machine.lost();
            self.watch = None;
        } else {
            self.up = up;
            self.watch = Some(now + WATCH);
        }
    }

    fn do_all(&mut self, effects: Vec<Effect>) {
        for effect in effects {
            let now = Instant::now();
            match effect {
                Effect::Read(press, list) => self.reader.ask(Ask::Press(press, list), now),
                Effect::Look(look, source) => self.reader.ask(Ask::Look(look, source), now),
                Effect::Show(item, total, pressed, window) => {
                    let ago = pressed.map(|at| now.saturating_duration_since(at).as_millis());
                    let from = From {
                        // The machine may be further already, and follow none.
                        window,
                        pressed: ago.map(|ago| win::tick().wrapping_sub(ago as u32)),
                    };
                    (self.act)(Act::Show(item, total, from));
                    self.listen_to();
                }
                Effect::Total(total) => (self.act)(Act::Total(total)),
                Effect::Close => {
                    (self.act)(Act::Close);
                    self.listen_to();
                }
            }
        }
    }
}

const SHIFTS: [VIRTUAL_KEY; 3] = [VK_SHIFT, VK_LSHIFT, VK_RSHIFT];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_that_took_long_to_come_is_there_since_it_is_seen() {
        let now = Instant::now();
        // The clock starts over in between.
        let tick = 100_u32.wrapping_neg();
        let coming = Coming {
            window: 1,
            tick,
            look: now,
            until: now,
        };
        for (after, since) in [(0, 0), (500, 0), (501, 501), (9_000, 9_000)] {
            let seen = coming.since(tick.wrapping_add(after));
            assert_eq!(seen, tick.wrapping_add(since), "{after}");
        }
    }
}
