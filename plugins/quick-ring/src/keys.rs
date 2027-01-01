//! The keys that are held, as FinalTools writes them (`alt+q`), as the ring takes them, and as people read them.

use drag_ring::Keys;
use lang::{tr, trf, Text};

/// Ctrl pressed twice: what is held until the person chooses something else. Keys with Alt are for the abilities in many games.
pub const TWICE: &str = "ctrl+ctrl";
/// For who wants keys that are held together: the first of these that no other program has.
pub const TOGETHER: [&str; 4] = ["alt+q", "alt+w", "alt+x", "ctrl+alt+q"];

const MODS: [(&str, &str, u32); 4] = [
    ("ctrl", "Ctrl", 2),
    ("alt", "Alt", 1),
    ("shift", "Shift", 4),
    ("win", "Win", 8),
];
const CTRL: u32 = 2;
const SHIFT: u32 = 4;
const NAMED: [(&str, Text, u16); 11] = [
    ("space", Text::new("空格", "Space"), 0x20),
    ("pageup", Text::same("PageUp"), 0x21),
    ("pagedown", Text::same("PageDown"), 0x22),
    ("end", Text::same("End"), 0x23),
    ("home", Text::same("Home"), 0x24),
    ("left", Text::same("←"), 0x25),
    ("up", Text::same("↑"), 0x26),
    ("right", Text::same("→"), 0x27),
    ("down", Text::same("↓"), 0x28),
    ("insert", Text::same("Insert"), 0x2D),
    ("delete", Text::same("Delete"), 0x2E),
];
/// F1's.
const F: u16 = 0x70;

pub fn read(typed: &str) -> Result<Keys, Text> {
    const NO: Text = Text::new(
        "这个键不能用，换一个",
        "This key can’t be used. Choose another.",
    );
    if typed == TWICE {
        return Ok(Keys::CtrlTwice);
    }
    let mut mods = 0;
    let mut held: Vec<&str> = typed.split('+').collect();
    let (_, code) = held.pop().and_then(key).ok_or(NO)?;
    for name in held {
        mods |= MODS.iter().find(|m| m.0 == name).ok_or(NO)?.2;
    }
    // Programs have these for themselves, such as Ctrl+C, or they type.
    let is_theirs = [0, CTRL, SHIFT, CTRL | SHIFT].contains(&mods);
    if is_theirs && !(F..F + 24).contains(&code) {
        return Err(Text::new(
            "要有 Alt 或 Win，不然会和别的程序的快捷键冲突",
            "Include Alt or Win, so the shortcut doesn’t conflict with other apps.",
        ));
    }
    Ok(Keys::Together { mods, key: code })
}

/// What the person is to do.
pub fn how(typed: &str) -> String {
    match typed == TWICE {
        true => tr!("连按两下 Ctrl，第二下按住不放", "Press Ctrl twice and hold").into(),
        false => trf!("按住 {}", "Hold {}", says(typed)),
    }
}

/// As the keys are labelled.
pub fn says(typed: &str) -> String {
    let word = |part: &str| {
        let held = MODS.iter().find(|m| m.0 == part).map(|m| m.1.to_owned());
        held.or_else(|| Some(key(part)?.0)).unwrap_or_default()
    };
    typed.split('+').map(word).collect::<Vec<_>>().join("+")
}

fn key(name: &str) -> Option<(String, u16)> {
    if let [one] = name.as_bytes() {
        let one = one.to_ascii_uppercase();
        let is_key = one.is_ascii_alphanumeric();
        return is_key.then(|| (char::from(one).to_string(), one.into()));
    }
    if let Some(number) = name.strip_prefix('f') {
        let number: u16 = number.parse().ok()?;
        let is_key = (1..=24).contains(&number);
        return is_key.then(|| (format!("F{number}"), F + number - 1));
    }
    let named = NAMED.iter().find(|n| n.0 == name)?;
    Some((named.1.into(), named.2))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_what_they_say() {
        for (typed, mods, code, says_) in [
            ("alt+q", 1, 0x51, "Alt+Q"),
            ("ctrl+alt+space", 3, 0x20, "Ctrl+Alt+空格"),
            ("win+f2", 8, 0x71, "Win+F2"),
            ("ctrl+f24", 2, 0x87, "Ctrl+F24"),
            ("alt+shift+left", 5, 0x25, "Alt+Shift+←"),
        ] {
            assert_eq!(read(typed), Ok(Keys::Together { mods, key: code }));
            assert_eq!(how(typed), format!("按住 {says_}"));
        }
        assert!(TOGETHER.iter().all(|k| read(k).is_ok()));
        assert_eq!(read(TWICE), Ok(Keys::CtrlTwice));
        assert!(how(TWICE).contains("两下 Ctrl"));
        for typed in ["ctrl+c", "ctrl+shift+t", "shift+a", "q", "f", "ctrl+f"] {
            assert!(read(typed).unwrap_err().contains("Alt"), "{typed}");
        }
        for typed in ["", "alt+", "alt+f25", "alt+ctrl", "alt+tab", "foo+q"] {
            assert!(read(typed).unwrap_err().contains("换一个"), "{typed}");
        }
    }
}
