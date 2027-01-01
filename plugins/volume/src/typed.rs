//! What is typed after the keyword: the program, and what to do with it. `30` is a volume, `-10` and `+10` are a change of
//! it, and `静音` and `恢复` what the buttons do. Without a program they are for the device.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Does {
    /// From 0 to 100.
    To(i32),
    /// From -100 to 100, not 0.
    By(i32),
    Muted(bool),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Typed {
    /// As [`plain`] has it; empty for the device.
    pub name: String,
    pub does: Option<Does>,
}

pub fn read(text: &str) -> Typed {
    let text = plain(text);
    let text = text.trim();
    let (name, last) = match text.rsplit_once(char::is_whitespace) {
        Some((name, last)) => (name.trim_end(), last),
        None => ("", text),
    };
    let does = does(last);
    // A sign alone is the beginning of a number.
    let name = if does.is_some() || matches!(last, "+" | "-") {
        name
    } else {
        text
    };
    let name = name.into();
    Typed { name, does }
}

/// A text as names are compared: neither capital letters nor how wide it is written make a difference.
pub fn plain(text: &str) -> String {
    text.chars().map(narrow).collect::<String>().to_lowercase()
}

fn does(word: &str) -> Option<Does> {
    // One language: what may be typed is the same in both.
    match word {
        "静音" | "mute" => return Some(Does::Muted(true)),
        "恢复" | "unmute" => return Some(Does::Muted(false)),
        _ => {}
    }
    let word = word.strip_suffix('%').unwrap_or(word);
    let digits = word.strip_prefix(['+', '-']).unwrap_or(word);
    // Neither a longer number nor one over 100 is a volume: it is part of a name.
    if digits.is_empty() || digits.len() > 3 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let number = digits.parse().ok().filter(|n| *n <= 100)?;
    match word.as_bytes()[0] {
        b'+' | b'-' if number == 0 => None,
        b'+' => Some(Does::By(number)),
        b'-' => Some(Does::By(-number)),
        _ => Some(Does::To(number)),
    }
}

/// The plain form of what an input method writes wide, and of the other minus signs.
fn narrow(c: char) -> char {
    // One language: the letters of an input method.
    match c {
        '！'..='～' => char::from_u32(c as u32 - 0xfee0).unwrap_or(c),
        '−' | '–' | '—' => '-',
        _ => c,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_word_may_say_what_to_do() {
        let cases = [
            ("", "", None),
            ("  ", "", None),
            ("30", "", Some(Does::To(30))),
            (" 0% ", "", Some(Does::To(0))),
            ("100", "", Some(Does::To(100))),
            ("-10", "", Some(Does::By(-10))),
            ("＋５％", "", Some(Does::By(5))),
            ("—5", "", Some(Does::By(-5))),
            ("静音", "", Some(Does::Muted(true))),
            ("Chrome 30", "chrome", Some(Does::To(30))),
            ("网易云　音乐　３０", "网易云　音乐", Some(Does::To(30))),
            ("web  恢复", "web", Some(Does::Muted(false))),
            ("Google Chrome", "google chrome", None),
            // On the way to `chrome +5`.
            ("chrome +", "chrome", None),
            ("-", "", None),
            // Names.
            ("360", "360", None),
            ("foobar 2000", "foobar 2000", None),
            ("foobar2000 5", "foobar2000", Some(Does::To(5))),
            ("7zip", "7zip", None),
            ("x -0", "x -0", None),
            ("%", "%", None),
            ("--5", "--5", None),
            ("٣", "٣", None),
        ];
        for (text, name, does) in cases {
            let name = name.into();
            assert_eq!(read(text), Typed { name, does }, "{text:?}");
        }
    }
}
