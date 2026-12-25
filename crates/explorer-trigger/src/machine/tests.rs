use super::*;

const ON: Options = Options {
    on: true,
    hold: true,
};
const LIST: List = List {
    window: 1,
    view: 10,
};

const fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

fn reading(selected: &[&str]) -> Reading {
    Reading {
        source: Source { window: 1, tab: 5 },
        view: 10,
        place: 100,
        busy: false,
        heading: false,
        selected: selected.len() as u32,
        first: selected.first().map(|name| Item::test(name)),
    }
}

fn shown(name: &str, total: u32) -> Vec<Effect> {
    vec![Effect::Show(Item::test(name), total, None, 1)]
}

/// Of a Space. When it came has a test of its own.
fn timeless(mut effects: Vec<Effect>) -> Vec<Effect> {
    for effect in &mut effects {
        if let Effect::Show(_, _, pressed, _) = effect {
            assert!(pressed.take().is_some());
        }
    }
    effects
}

/// A machine, the clock, and a list that is always in front and answers at once unless told otherwise.
struct Desk {
    machine: Machine,
    start: Instant,
    at: u64,
}

impl Desk {
    fn new() -> Desk {
        Desk {
            machine: Machine::new(ON),
            start: Instant::now(),
            at: 0,
        }
    }

    /// With a preview of `a` open.
    fn open() -> Desk {
        let mut desk = Desk::new();
        assert_eq!(desk.strike(Key::Space, &reading(&["a"])), shown("a", 1));
        desk.quiet(&reading(&["a"]));
        desk
    }

    fn now(&self) -> Instant {
        self.start + ms(self.at)
    }

    fn down(&mut self, key: Key) -> Option<u64> {
        let now = self.now();
        self.machine.press(key, Some(LIST), now).0
    }

    fn answer(&mut self, press: Option<u64>, said: &Reading) -> Vec<Effect> {
        let (Some(press), now) = (press, self.now()) else {
            return Vec::new();
        };
        let mut effects = self.machine.meant(press, true, None, now);
        effects.extend(self.machine.read(press, Some(said.clone()), now));
        timeless(effects)
    }

    fn up(&mut self, key: Key) -> Vec<Effect> {
        let up = Up::At(self.now());
        self.machine.up(key, up)
    }

    fn strike(&mut self, key: Key, said: &Reading) -> Vec<Effect> {
        let press = self.down(key);
        let mut effects = self.answer(press, said);
        self.at += 40;
        effects.extend(self.up(key));
        effects
    }

    /// Time goes by, and every look finds this. What comes of it, and when.
    fn pass(&mut self, time: u64, said: &Reading) -> Vec<(u64, Effect)> {
        let (from, mut all) = (self.at, Vec::new());
        while self.at < from + time {
            self.at += 10;
            let now = self.now();
            for effect in self.machine.tick(now) {
                match effect {
                    Effect::Look(number, _) => {
                        let looked = self.machine.looked(number, Some(said.clone()), now);
                        all.extend(looked.into_iter().map(|e| (self.at - from, e)));
                    }
                    other => all.push((self.at - from, other)),
                }
            }
        }
        all
    }

    fn quiet(&mut self, said: &Reading) {
        assert_eq!(self.pass(3_000, said), []);
    }

    /// The same when it was said that something changed.
    fn change(&mut self, said: &Reading) -> Vec<Effect> {
        let now = self.now();
        self.machine.hint(now);
        let all = self.pass(1_000, said);
        for (after, effect) in &all {
            assert!(*after <= 250, "{effect:?} after {after} ms");
        }
        all.into_iter().map(|e| e.1).collect()
    }
}

#[test]
fn it_says_when_the_space_came_and_that_none_did() {
    let mut desk = Desk::new();
    let (press, at) = (desk.down(Key::Space), desk.now());
    desk.at += 70;
    let now = desk.now();
    desk.machine.meant(press.unwrap(), true, None, now);
    let said = desk
        .machine
        .read(press.unwrap(), Some(reading(&["a"])), now);
    assert_eq!(said, [Effect::Show(Item::test("a"), 1, Some(at), 1)]);
    assert_eq!(desk.change(&reading(&["b"])), shown("b", 1));
}

#[test]
fn a_space_opens_and_the_next_one_closes() {
    let mut desk = Desk::open();
    assert_eq!(desk.strike(Key::Space, &reading(&["a"])), [Effect::Close]);
    assert_eq!(desk.machine.due(), None, "nothing is looked at any more");
    // Not caught up with the selection yet.
    let mut desk = Desk::open();
    assert_eq!(
        desk.strike(Key::Space, &reading(&["b", "c"])),
        shown("b", 2)
    );
}

#[test]
fn a_space_on_nothing_only_closes() {
    let mut desk = Desk::new();
    assert_eq!(desk.strike(Key::Space, &reading(&[])), []);
    let mut desk = Desk::open();
    desk.quiet(&reading(&[]));
    assert_eq!(desk.strike(Key::Space, &reading(&[])), [Effect::Close]);
}

#[test]
fn one_press_counts_once_however_long_it_repeats() {
    let mut desk = Desk::new();
    desk.machine.set(Options { hold: false, ..ON });
    let press = desk.down(Key::Space);
    assert_eq!(desk.answer(press, &reading(&["a"])), shown("a", 1));
    for _ in 0..90 {
        desk.at += 33;
        assert_eq!(desk.down(Key::Space), None);
    }
    assert_eq!(desk.up(Key::Space), []);
    // Seven of them, faster than they are answered.
    let mut desk = Desk::new();
    let presses: Vec<_> = (0..7)
        .map(|_| {
            desk.at += 30;
            let press = desk.down(Key::Space);
            desk.at += 30;
            desk.up(Key::Space);
            press
        })
        .collect();
    let all: Vec<_> = presses
        .into_iter()
        .flat_map(|p| desk.answer(p, &reading(&["a"])))
        .collect();
    assert_eq!(all.len(), 7);
    assert!(matches!(all[6], Effect::Show(..)));
}

#[test]
fn held_long_enough_it_closes_when_let_go() {
    for (held, hold, closes) in [
        (590, true, false),
        (600, true, true),
        (1_500, true, true),
        (1_500, false, false),
    ] {
        let mut desk = Desk::new();
        desk.machine.set(Options { on: true, hold });
        let press = desk.down(Key::Space);
        desk.at += 20;
        desk.answer(press, &reading(&["a"]));
        // Meanwhile another item is selected; that changes nothing.
        desk.pass(held - 20, &reading(&["b"]));
        let closed = desk.up(Key::Space) == [Effect::Close];
        assert_eq!(closed, closes, "{held} {hold}");
    }
    // The one that closes a preview, or changes it, does not close another when it is let go.
    let mut desk = Desk::open();
    let press = desk.down(Key::Space);
    assert_eq!(desk.answer(press, &reading(&["b"])), shown("b", 1));
    desk.pass(900, &reading(&["b"]));
    assert_eq!(desk.up(Key::Space), []);
}

#[test]
fn let_go_of_before_there_is_an_answer() {
    for (held, opens) in [(590, true), (600, false)] {
        let mut desk = Desk::new();
        let press = desk.down(Key::Space);
        desk.at += held;
        desk.up(Key::Space);
        desk.at += 50;
        let expected = if opens { shown("a", 1) } else { vec![] };
        assert_eq!(desk.answer(press, &reading(&["a"])), expected);
    }
}

#[test]
fn a_key_nobody_saw_come_up_leaves_the_preview() {
    let mut desk = Desk::new();
    let press = desk.down(Key::Space);
    desk.answer(press, &reading(&["a"]));
    desk.at += 5_000;
    desk.machine.lost();
    desk.quiet(&reading(&["a"]));
    assert_eq!(desk.strike(Key::Space, &reading(&["a"])), [Effect::Close]);
}

#[test]
fn what_comes_too_late_is_not_shown() {
    for (after, opens) in [(799, true), (800, false), (10_000, false)] {
        for meant_first in [true, false] {
            let mut desk = Desk::new();
            let press = desk.down(Key::Space).unwrap();
            let start = desk.now();
            let meant = if meant_first { ms(30) } else { ms(after) };
            let mut effects = Vec::new();
            if meant_first {
                effects.extend(desk.machine.meant(press, true, None, start + meant));
            }
            let now = start + ms(after);
            effects.extend(desk.machine.read(press, Some(reading(&["a"])), now));
            if !meant_first {
                effects.extend(desk.machine.meant(press, true, None, now));
            }
            let expected = if opens { shown("a", 1) } else { vec![] };
            assert_eq!(timeless(effects), expected, "{after} {meant_first}");
        }
    }
    // Though what was selected before is known.
    let mut desk = Desk::new();
    let press = desk.down(Key::Space).unwrap();
    let before = Some(reading(&["a"]));
    let now = desk.now();
    assert_eq!(desk.machine.meant(press, true, before, now), []);
    assert_eq!(desk.pass(5_000, &reading(&["a"])), []);
    // And the next one is as any.
    desk.up(Key::Space);
    assert_eq!(desk.strike(Key::Space, &reading(&["a"])), shown("a", 1));
}

#[test]
fn a_key_that_was_meant_for_something_else_does_nothing() {
    for key in [Key::Space, Key::Enter, Key::Esc] {
        let mut desk = Desk::open();
        let press = desk.down(key).unwrap();
        let now = desk.now();
        let mut effects = desk.machine.read(press, Some(reading(&["b"])), now);
        effects.extend(desk.machine.meant(press, false, None, now));
        // On the heading of a group.
        desk.up(key);
        let heading = Reading {
            heading: true,
            ..reading(&["b"])
        };
        effects.extend(desk.strike(key, &heading));
        assert_eq!(effects, [], "{key:?}");
        desk.quiet(&reading(&["a"]));
    }
}

#[test]
fn enter_and_esc_close_and_never_open() {
    for key in [Key::Enter, Key::Esc] {
        assert_eq!(Desk::new().strike(key, &reading(&["a"])), []);
        assert_eq!(Desk::open().strike(key, &reading(&["b"])), [Effect::Close]);
        // File Explorer is busy with what Enter opens.
        let mut desk = Desk::open();
        let press = desk.down(key).unwrap();
        let now = desk.now();
        assert_eq!(desk.machine.meant(press, true, None, now), []);
        let closed = desk.pass(500, &reading(&["a"]));
        assert_eq!(closed, [(100, Effect::Close)]);
        // Right after the Space, before that is answered.
        let mut desk = Desk::new();
        let space = desk.down(Key::Space);
        let press = desk.down(key);
        let mut effects = desk.answer(press, &reading(&["a"]));
        effects.extend(desk.answer(space, &reading(&["a"])));
        assert_eq!(effects.last(), Some(&Effect::Close));
    }
}

#[test]
fn what_was_selected_when_the_key_came_counts() {
    // The Space itself selects what had the focus only.
    let mut desk = Desk::new();
    let press = desk.down(Key::Space).unwrap();
    let now = desk.now();
    desk.machine.meant(press, true, Some(reading(&[])), now);
    assert_eq!(desk.machine.read(press, Some(reading(&["b"])), now), []);
    desk.up(Key::Space);
    assert_eq!(desk.strike(Key::Space, &reading(&["b"])), shown("b", 1));
    // It adds one in front of what was selected.
    let mut desk = Desk::new();
    let press = desk.down(Key::Space).unwrap();
    let now = desk.now();
    let after = reading(&["a", "b"]);
    let mut effects = desk.machine.read(press, Some(after.clone()), now);
    effects.extend(desk.machine.meant(press, true, Some(reading(&["b"])), now));
    assert_eq!(timeless(effects), shown("b", 1));
    let followed = desk.pass(400, &after);
    assert!(followed[0].0 <= 20);
    assert_eq!(followed[0].1, shown("a", 2)[0]);
}

/// File Explorer selects the one with the focus on Space, and that may be seen before the key is understood.
#[test]
fn while_a_key_is_waited_for_nothing_is_followed() {
    let mut desk = Desk::open();
    let look = (0..100).find_map(|_| {
        desk.at += 10;
        let now = desk.now();
        match desk.machine.tick(now).pop() {
            Some(Effect::Look(look, _)) => Some(look),
            _ => None,
        }
    });
    let press = desk.down(Key::Space).unwrap();
    let now = desk.now();
    let after = reading(&["a", "b"]);
    assert_eq!(
        desk.machine.looked(look.unwrap(), Some(after.clone()), now),
        []
    );
    assert_eq!(desk.machine.tick(now), []);
    assert_eq!(desk.machine.read(press, Some(after), now), []);
    assert!(
        desk.machine.due().unwrap() > now,
        "it does not go round and round"
    );
    let effects = desk.machine.meant(press, true, Some(reading(&[])), now);
    assert_eq!(effects, [Effect::Close]);
}

#[test]
fn it_follows_the_first_that_is_selected() {
    let mut desk = Desk::open();
    assert_eq!(desk.change(&reading(&["b"])), shown("b", 1));
    assert_eq!(desk.change(&reading(&["b", "c"])), [Effect::Total(2)]);
    assert_eq!(desk.change(&reading(&["a", "b", "c"])), shown("a", 3));
    assert_eq!(desk.change(&reading(&[])), []);
    assert_eq!(desk.change(&reading(&["a"])), [Effect::Total(1)]);
    // Nobody said that it changed.
    let all = desk.pass(1_000, &reading(&["d"]));
    assert!(all.len() == 1 && all[0].0 <= 260, "{all:?}");
}

#[test]
fn a_list_that_changes_all_the_time_is_not_asked_all_the_time() {
    let mut desk = Desk::open();
    let mut looks = 0;
    for n in 0..500 {
        desk.at += 10;
        let now = desk.now();
        desk.machine.hint(now);
        for effect in desk.machine.tick(now) {
            if let Effect::Look(number, _) = effect {
                looks += 1;
                let said = reading(&[&format!("{n}")]);
                desk.machine.looked(number, Some(said), now);
            }
        }
    }
    assert!((45..=51).contains(&looks), "{looks}");
    assert_eq!(desk.change(&reading(&["last"])), shown("last", 1));
}

#[test]
fn another_place_shows_what_is_selected_there_or_nothing() {
    let there = |selected: &[&str]| Reading {
        place: 200,
        view: 11,
        ..reading(selected)
    };
    let busy = |r: Reading| Reading { busy: true, ..r };
    let mut desk = Desk::open();
    assert_eq!(desk.change(&there(&["sub"])), shown("sub", 1));
    // Nothing comes to be selected.
    let mut desk = Desk::open();
    let now = desk.now();
    desk.machine.hint(now);
    let all = desk.pass(1_000, &there(&[]));
    assert!(all.len() == 1 && all[0].0 <= 300, "{all:?}");
    assert_eq!(all[0].1, Effect::Close);
    // Something does, a little later.
    let mut desk = Desk::open();
    assert_eq!(desk.pass(120, &there(&[])), []);
    assert_eq!(desk.pass(300, &there(&["sub"]))[0].1, shown("sub", 1)[0]);
    // It takes its time: with the old list still there, and with none.
    for (slow, name) in [(busy(reading(&["a"])), "old"), (busy(there(&[])), "none")] {
        let mut desk = Desk::open();
        assert_eq!(desk.pass(1_500, &slow), [], "{name}");
        assert_eq!(desk.pass(200, &there(&["b"])).len(), 1, "{name}");
        let mut desk = Desk::open();
        let all = desk.pass(3_000, &slow);
        assert!(all.len() == 1 && (2_000..=2_300).contains(&all[0].0));
    }
    // Looked at again, in the same place.
    let mut desk = Desk::open();
    assert_eq!(desk.pass(400, &busy(reading(&[]))), []);
    desk.quiet(&reading(&[]));
    // A place without an address is told by its view.
    let without = |view| Reading {
        view,
        place: 0,
        ..reading(&[])
    };
    let mut desk = Desk::new();
    let mut said = without(1);
    said.first = Some(Item::test("a"));
    desk.strike(Key::Space, &said);
    desk.quiet(&without(1));
    assert_eq!(desk.change(&without(2)), [Effect::Close]);
}

#[test]
fn another_tab_is_followed_and_a_closed_one_is_the_end() {
    let other = |selected: &[&str]| Reading {
        source: Source { window: 1, tab: 6 },
        place: 300,
        view: 20,
        ..reading(selected)
    };
    let mut desk = Desk::open();
    assert_eq!(desk.change(&other(&["x"])), shown("x", 1));
    assert_eq!(desk.machine.source(), Some(other(&[]).source));
    assert_eq!(desk.change(&other(&["y"])), shown("y", 1));
    assert_eq!(Desk::open().change(&other(&[])), [Effect::Close]);

    // The tab goes a moment after the other one is seen.
    let mut desk = Desk::open();
    let now = desk.now();
    desk.machine.hint(now);
    assert_eq!(desk.pass(60, &other(&["x"])), []);
    let source = reading(&[]).source;
    assert_eq!(
        desk.machine.stands(source, Standing::Closed),
        [Effect::Close]
    );
    assert_eq!(desk.pass(1_000, &other(&["x"])), []);
}

#[test]
fn a_window_that_goes_takes_the_preview_with_it() {
    let source = reading(&[]).source;
    for standing in [Standing::Closed, Standing::Minimised] {
        let mut desk = Desk::open();
        assert_eq!(desk.machine.stands(source, standing), [Effect::Close]);
        // It comes back, and nothing with it.
        assert_eq!(desk.pass(3_000, &reading(&["a"])), []);
    }
    let mut desk = Desk::open();
    assert_eq!(desk.machine.stands(source, Standing::There), []);
    let other = Source { window: 2, tab: 7 };
    assert_eq!(desk.machine.stands(other, Standing::Closed), []);
}

#[test]
fn another_window_is_followed_once_it_is_asked_there() {
    let mut desk = Desk::open();
    // The same file in it.
    let second = |selected: &[&str]| Reading {
        source: Source { window: 2, tab: 7 },
        ..reading(selected)
    };
    let shown = |name| [Effect::Show(Item::test(name), 1, None, 2)];
    assert_eq!(desk.strike(Key::Space, &second(&["a"])), shown("a"));
    assert_eq!(desk.change(&second(&["b"])), shown("b"));
    assert_eq!(desk.change(&reading(&["c"])), []);
    assert_eq!(desk.strike(Key::Space, &second(&["b"])), [Effect::Close]);
}

#[test]
fn switched_off_it_closes_and_hears_nothing() {
    let mut desk = Desk::open();
    let off = Options { on: false, ..ON };
    assert_eq!(desk.machine.set(off), [Effect::Close]);
    for key in [Key::Space, Key::Enter, Key::Esc] {
        assert_eq!(desk.strike(key, &reading(&["a"])), []);
    }
    desk.machine.set(ON);
    assert_eq!(desk.strike(Key::Space, &reading(&["a"])), shown("a", 1));
    // Off while File Explorer is asked.
    let mut desk = Desk::new();
    let press = desk.down(Key::Space);
    desk.machine.set(off);
    assert_eq!(desk.answer(press, &reading(&["a"])), []);
}

#[test]
fn one_that_does_not_answer_is_asked_again_and_not_without_end() {
    let mut desk = Desk::open();
    let mut looks = Vec::new();
    for _ in 0..500 {
        desk.at += 10;
        let now = desk.now();
        for effect in desk.machine.tick(now) {
            match effect {
                Effect::Look(number, _) => looks.push(number),
                other => panic!("{other:?}"),
            }
        }
    }
    assert!((4..=6).contains(&looks.len()), "{looks:?}");
    // What the first ones say at last is old.
    let now = desk.now();
    let said = desk.machine.looked(looks[0], Some(reading(&["b"])), now);
    assert_eq!(said, []);
    assert_eq!(desk.pass(1_500, &reading(&["c"])).len(), 1);
}

/// Whatever is done in whatever order, only a key that is meant for a list opens a preview, and it shows what was the
/// first there. Against a model that knows nothing of time.
#[test]
fn five_thousand_things_in_any_order() {
    let mut desk = Desk::new();
    let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
    let mut random = |n: u64| {
        // xorshift64
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % n
    };
    let mut selected = [Some(0_u64), None];
    let mut window = 0;
    let mut open: Option<(usize, u64)> = None;
    let name = |n: u64| format!("{n}");
    let list = |window: usize, item: Option<u64>| {
        let item = item.map(name);
        let names: Vec<&str> = item.iter().map(String::as_str).collect();
        Reading {
            source: Source {
                window: window as isize,
                tab: window as isize,
            },
            ..reading(&names)
        }
    };
    for step in 0..5_000 {
        let before = open;
        match random(8) {
            0 => window = 1 - window,
            1 | 2 => selected[window] = Some(random(6)),
            3 => selected[window] = None,
            // Typed, in a menu, while a file is renamed: not for the list.
            4 | 5 => {
                let key = [Key::Space, Key::Enter, Key::Esc][random(3) as usize];
                if let Some(press) = desk.down(key) {
                    let now = desk.now();
                    let mut effects = desk.machine.meant(press, false, None, now);
                    let said = list(window, selected[window]);
                    effects.extend(desk.machine.read(press, Some(said), now));
                    assert_eq!(effects, [], "step {step}");
                }
                desk.at += 20;
                desk.up(key);
            }
            6 => {
                let key = [Key::Enter, Key::Esc][random(2) as usize];
                desk.strike(key, &list(window, selected[window]));
                open = None;
            }
            _ => {
                desk.strike(Key::Space, &list(window, selected[window]));
                let here = selected[window].map(|item| (window, item));
                open = here.filter(|_| open != here);
            }
        }
        // What the source has selected is caught up with.
        if let Some((of, item)) = open {
            open = Some((of, selected[of].unwrap_or(item)));
            desk.pass(400, &list(of, selected[of]));
        }
        let active = desk.machine.active.as_ref();
        let shows = active.map(|a| (a.source.window as usize, a.item.title.clone()));
        let expected = open.map(|(of, item)| (of, name(item)));
        assert_eq!(shows, expected, "step {step}, after {before:?}");
    }
}
