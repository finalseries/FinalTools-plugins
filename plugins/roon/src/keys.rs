//! The hotkeys that work while no window is open: what each does, and which keys the person gave it.

use std::fmt;

use serde::{Deserialize, Serialize};

/// What a hotkey is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    /// Play, or pause when it plays.
    Play,
    Previous,
    Next,
}

impl Press {
    pub const ALL: [Press; 3] = [Press::Play, Press::Previous, Press::Next];
}

/// The keys of each, as [`Combo`] writes them; empty for none.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default)]
pub struct Keys {
    pub play: String,
    pub previous: String,
    pub next: String,
}

impl Keys {
    pub fn of(&self, press: Press) -> &str {
        match press {
            Press::Play => &self.play,
            Press::Previous => &self.previous,
            Press::Next => &self.next,
        }
    }

    pub fn set(&mut self, press: Press, keys: String) {
        *match press {
            Press::Play => &mut self.play,
            Press::Previous => &mut self.previous,
            Press::Next => &mut self.next,
        } = keys;
    }

    /// With one that is easily pressed wherever there was none. What the person chose stays, also when it is one of these.
    pub fn filled(&self) -> Keys {
        let mut all = self.clone();
        let good = ["Ctrl+Alt+P", "Ctrl+Alt+Left", "Ctrl+Alt+Right"];
        for (press, good) in Press::ALL.into_iter().zip(good) {
            let used = Press::ALL.into_iter().any(|p| all.of(p) == good);
            if all.of(press).is_empty() && !used {
                all.set(press, good.into());
            }
        }
        all
    }

    /// Those that are to be heard.
    pub fn combos(&self) -> Vec<(Press, Combo)> {
        let combo = |press: Press| Some((press, Combo::read(self.of(press))?));
        Press::ALL.into_iter().filter_map(combo).collect()
    }
}

/// Keys that are pressed together, as Windows takes them: `MOD_*` and a virtual key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Combo {
    pub mods: u32,
    pub key: u16,
}

const MODS: [(&str, u32); 4] = [("Ctrl", 2), ("Alt", 1), ("Shift", 4), ("Win", 8)];
const NAMED: [(&str, u16); 11] = [
    ("Space", 0x20),
    ("PageUp", 0x21),
    ("PageDown", 0x22),
    ("End", 0x23),
    ("Home", 0x24),
    ("Left", 0x25),
    ("Up", 0x26),
    ("Right", 0x27),
    ("Down", 0x28),
    ("Insert", 0x2D),
    ("Delete", 0x2E),
];
/// F1's.
const F: u16 = 0x70;

impl Combo {
    /// As typed: `Ctrl+Alt+P`, `ctrl alt p`. Two of the four that are held down at least: one hotkey takes its keys away
    /// from every program, and those with one are what programs use themselves, such as Ctrl+C.
    pub fn read(typed: &str) -> Option<Combo> {
        // One language: what may be typed.
        let between = |c: char| c == '+' || c == '＋' || c.is_whitespace();
        let mut parts: Vec<&str> = typed.split(between).filter(|p| !p.is_empty()).collect();
        let key = key(parts.pop()?)?;
        let mut mods = 0;
        for part in parts {
            let same = |m: &&(&str, u32)| m.0.eq_ignore_ascii_case(part);
            mods |= MODS.iter().find(same)?.1;
        }
        (mods.count_ones() >= 2).then_some(Combo { mods, key })
    }
}

fn key(name: &str) -> Option<u16> {
    if let [one] = name.as_bytes() {
        let one = one.to_ascii_uppercase();
        return one.is_ascii_alphanumeric().then_some(one.into());
    }
    if let Some(number) = name.strip_prefix(['F', 'f']) {
        let number: u16 = number.parse().ok()?;
        return (1..=24).contains(&number).then(|| F + number - 1);
    }
    let named = NAMED.iter().find(|n| n.0.eq_ignore_ascii_case(name));
    named.map(|n| n.1)
}

impl fmt::Display for Combo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (name, _) in MODS.iter().filter(|m| self.mods & m.1 != 0) {
            write!(f, "{name}+")?;
        }
        match NAMED.iter().find(|n| n.1 == self.key) {
            Some((name, _)) => f.write_str(name),
            None if self.key >= F => write!(f, "F{}", self.key - F + 1),
            None => write!(f, "{}", char::from(self.key as u8)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_read_as_people_type_them() {
        for (typed, written) in [
            ("Ctrl+Alt+P", "Ctrl+Alt+P"),
            (" alt ＋ CTRL + p ", "Ctrl+Alt+P"),
            ("win shift 5", "Shift+Win+5"),
            ("ctrl+shift+f12", "Ctrl+Shift+F12"),
            ("ctrl+alt+shift+win+F24", "Ctrl+Alt+Shift+Win+F24"),
            ("ctrl+alt+pagedown", "Ctrl+Alt+PageDown"),
            ("Ctrl+Alt+Left", "Ctrl+Alt+Left"),
        ] {
            let read = Combo::read(typed).unwrap();
            assert_eq!(read.to_string(), written);
            assert_eq!(Combo::read(written), Some(read));
        }
        // None at all, one held down only, the same twice, no key, two keys, no such key.
        for typed in [
            "",
            "+",
            "P",
            "F5",
            "Ctrl+C",
            "Ctrl+Ctrl+C",
            "Ctrl+Alt",
            "Ctrl+A+B",
            "Ctrl+Alt+F25",
            "Ctrl+Alt+F0",
            "Ctrl+Alt+键",
            "Ctrl+Alt+;",
        ] {
            assert_eq!(Combo::read(typed), None, "{typed}");
        }
        let (mods, key) = (3, 0x50);
        assert_eq!(Combo::read("Ctrl+Alt+P"), Some(Combo { mods, key }));
    }

    #[test]
    fn only_where_there_is_none_one_is_filled_in() {
        let all = Keys::default().filled();
        assert_eq!(all.combos().len(), 3);
        assert_eq!(all.filled(), all);
        let mut own = Keys::default();
        own.set(Press::Play, "Ctrl+Alt+Right".into());
        let filled = own.filled();
        assert_eq!(filled.play, "Ctrl+Alt+Right");
        assert_eq!(filled.previous, "Ctrl+Alt+Left");
        assert_eq!(filled.next, "", "one is for one");
    }

    #[test]
    fn only_the_ones_that_are_set_are_heard() {
        let mut keys = Keys::default();
        assert_eq!(keys.combos(), []);
        keys.set(Press::Next, "Ctrl+Alt+Right".into());
        keys.set(Press::Previous, "nonsense".into());
        let next = Combo::read("Ctrl+Alt+Right").unwrap();
        assert_eq!(keys.combos(), [(Press::Next, next)]);
    }
}
