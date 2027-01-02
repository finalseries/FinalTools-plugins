//! What is typed after the keyword: `45`, `1.5h` and `2小时` are how long the PC is to stay awake, and a part of a switch's name
//! is that switch.

use crate::Switch;

/// A day: who wants longer has 一直.
pub const LONGEST: u32 = 24 * 60;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Typed {
    #[default]
    Nothing,
    /// In minutes, from 1 to [`LONGEST`].
    Awake(u32),
    Name(Switch),
    Unclear,
}

// One language: what may be typed is the same in both.
const NAMES: [(Switch, &[&str]); 3] = [
    (
        Switch::Awake,
        &[
            "保持唤醒",
            "唤醒",
            "不睡眠",
            "baochihuanxing",
            "bchx",
            "huanxing",
            "keep awake",
            "awake",
            "caffeine",
        ],
    ),
    (
        Switch::Dark,
        &[
            "深色外观",
            "浅色外观",
            "深色模式",
            "浅色模式",
            "夜间模式",
            "shense",
            "qianse",
            "dark appearance",
            "dark mode",
            "light mode",
            "light",
        ],
    ),
    (
        Switch::Mic,
        &[
            "麦克风",
            "静音",
            "maikefeng",
            "mkf",
            "jingyin",
            "microphone",
            "mute",
        ],
    ),
];
const HOURS: [&str; 7] = ["h", "hr", "hrs", "hour", "hours", "小时", "时"];
const MINUTES: [&str; 8] = ["", "m", "min", "mins", "minute", "minutes", "分", "分钟"];

pub fn read(text: &str) -> Typed {
    let text: String = text.trim().chars().map(narrow).collect();
    let text = text.to_lowercase();
    if text.is_empty() {
        return Typed::Nothing;
    }
    let digits = text.find(|c: char| !c.is_ascii_digit() && c != '.');
    let (number, unit) = text.split_at(digits.unwrap_or(text.len()));
    if !number.is_empty() {
        return long(number, unit.trim()).map_or(Typed::Unclear, Typed::Awake);
    }
    let named = NAMES
        .iter()
        .find(|(_, names)| names.iter().any(|n| n.starts_with(&text)));
    // A part from the middle counts too, but one letter there says nothing.
    let inside = || {
        NAMES
            .iter()
            .find(|(_, names)| text.chars().count() > 1 && names.iter().any(|n| n.contains(&text)))
    };
    named
        .or_else(inside)
        .map_or(Typed::Unclear, |(switch, _)| Typed::Name(*switch))
}

fn long(number: &str, unit: &str) -> Option<u32> {
    let each = match unit {
        u if MINUTES.contains(&u) => 1.0,
        u if HOURS.contains(&u) => 60.0,
        _ => return None,
    };
    // `1.2.3` and `.` are no numbers.
    let minutes = (number.parse::<f64>().ok()? * each).round();
    (1.0..=f64::from(LONGEST))
        .contains(&minutes)
        .then_some(minutes as u32)
}

/// The plain form of what an input method writes wide.
fn narrow(c: char) -> char {
    // One language: the letters of an input method.
    match c {
        '！'..='～' => char::from_u32(c as u32 - 0xfee0).unwrap_or(c),
        '。' => '.',
        '\u{3000}' => ' ',
        _ => c,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_is_how_long_and_a_name_is_a_switch() {
        let cases = [
            ("", Typed::Nothing),
            ("  ", Typed::Nothing),
            ("45", Typed::Awake(45)),
            (" 45 分钟 ", Typed::Awake(45)),
            ("４５", Typed::Awake(45)),
            ("1.5h", Typed::Awake(90)),
            ("1。5 小时", Typed::Awake(90)),
            ("2小时", Typed::Awake(120)),
            ("24h", Typed::Awake(1440)),
            ("1440", Typed::Awake(1440)),
            ("深色", Typed::Name(Switch::Dark)),
            ("d", Typed::Name(Switch::Dark)),
            ("Light", Typed::Name(Switch::Dark)),
            ("色", Typed::Unclear),
            ("外观", Typed::Name(Switch::Dark)),
            ("mic", Typed::Name(Switch::Mic)),
            ("mu", Typed::Name(Switch::Mic)),
            ("静音", Typed::Name(Switch::Mic)),
            ("jingyin", Typed::Name(Switch::Mic)),
            ("唤醒", Typed::Name(Switch::Awake)),
            ("AWAKE", Typed::Name(Switch::Awake)),
        ];
        for (text, to) in cases {
            assert_eq!(read(text), to, "{text:?}");
        }
        for text in [
            "0",
            "0.2",
            "1441",
            "25h",
            "45s",
            "1.2.3",
            ".",
            "-5",
            "4 5",
            "zzz",
            "99999999999999999999",
        ] {
            assert_eq!(read(text), Typed::Unclear, "{text:?}");
        }
    }
}
