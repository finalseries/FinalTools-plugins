//! Sizes, counts and names as the person reads them.

use std::path::Path;

/// Characters of a name in a sentence or on a button.
const NAME: usize = 24;
/// Characters of a row's title: more than it has room for, and far from what FinalTools takes at most.
const TITLE: usize = 200;
/// Characters of a path, which breaks into lines.
const PATH: usize = 400;

/// The number and its unit, of at most three digits, cut off as Windows does it: a drive is never said to have more than it has.
pub fn parts(bytes: u64) -> (String, &'static str) {
    const UNITS: [&str; 5] = ["KB", "MB", "GB", "TB", "PB"];
    if bytes < 1000 {
        return if bytes == 0 {
            ("0".into(), "KB")
        } else {
            (bytes.to_string(), "字节")
        };
    }
    let mut unit = 0;
    let mut of = 1u128 << 10;
    // From a thousand on it is a part of the next unit, or it would have four digits.
    while u128::from(bytes) >= of * 1000 && unit + 1 < UNITS.len() {
        of <<= 10;
        unit += 1;
    }
    let hundredths = (u128::from(bytes) * 100 / of) as u64;
    let (whole, part) = (hundredths / 100, hundredths % 100);
    let number = match whole {
        0..=9 => format!("{whole}.{part:02}"),
        10..=99 => format!("{whole}.{}", part / 10),
        _ => format!("{whole}"),
    };
    let short = if number.contains('.') {
        number.trim_end_matches('0').trim_end_matches('.')
    } else {
        &number
    };
    (short.into(), UNITS[unit])
}

pub fn size(bytes: u64) -> String {
    let (number, unit) = parts(bytes);
    format!("{number} {unit}")
}

/// With a comma after each three digits.
pub fn count(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

pub fn share(part: u64, whole: u64) -> String {
    match u128::from(part) * 100 / u128::from(whole.max(1)) {
        0 if part == 0 => "占 0%".into(),
        0 => "占不到 1%".into(),
        n => format!("占 {}%", n.min(100)),
    }
}

/// Without what FinalTools does not take, or what makes a name look like another one: Linux tools under Windows write any.
fn clean(name: &str) -> String {
    let turns = |c: char| matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    let shown = |c: char| {
        if c.is_control() || turns(c) {
            '\u{fffd}'
        } else {
            c
        }
    };
    name.chars().map(shown).collect()
}

/// At most so many characters: what is left out is in the middle, for the end of a name says what kind of file it is.
pub fn shorten(text: &str, most: usize) -> String {
    let all: Vec<char> = text.chars().collect();
    if all.len() <= most {
        return text.into();
    }
    let end = (most - 1) / 2;
    let start = most - 1 - end;
    let cut = [&all[..start], &['…'], &all[all.len() - end..]];
    cut.concat().into_iter().collect()
}

pub fn title(name: &str) -> String {
    shorten(&clean(name), TITLE)
}

/// A name inside a sentence.
pub fn quoted(name: &str) -> String {
    format!("“{}”", shorten(&clean(name), NAME))
}

/// Without the sign Windows needs before a name it would take for another one.
pub fn path(path: &Path) -> String {
    let path = path.to_string_lossy();
    let plain = match path.strip_prefix(r"\\?\UNC\") {
        Some(share) => format!(r"\\{share}"),
        None => path.strip_prefix(r"\\?\").unwrap_or(&path).into(),
    };
    shorten(&clean(&plain), PATH)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_size_has_three_digits_at_most() {
        for (bytes, said) in [
            (0, "0 KB"),
            (512, "512 字节"),
            (1000, "0.97 KB"),
            (4096, "4 KB"),
            (830 << 20, "830 MB"),
            (1010 << 20, "0.98 GB"),
            ((12 << 30) + (3 << 30) / 10, "12.2 GB"),
            (1_099_511_627_776, "1 TB"),
            (1_125_899_906_842, "1.02 TB"),
            (u64::MAX, "16383 PB"),
        ] {
            assert_eq!(size(bytes), said);
        }
        for shift in 0..45 {
            for part in [1000, 1023, 1024, 1025, 9999, 10_239] {
                let (number, _) = parts(part << shift);
                let digits = number.chars().filter(char::is_ascii_digit).count();
                assert!(digits <= 3, "{number}");
            }
        }
    }

    #[test]
    fn counts_and_shares() {
        let all = [0, 999, 1_000, 1_234_567].map(count);
        assert_eq!(all, ["0", "999", "1,000", "1,234,567"]);
        assert_eq!(share(32, 100), "占 32%");
        assert_eq!(share(1, 1000), "占不到 1%");
        assert_eq!(share(0, 0), "占 0%");
        assert_eq!(share(u64::MAX, u64::MAX), "占 100%");
    }

    #[test]
    fn a_path_is_as_the_person_knows_it() {
        for (is, said) in [
            (r"C:\a", r"C:\a"),
            (r"\\?\C:\a.", r"C:\a."),
            (r"\\?\UNC\server\a.", r"\\server\a."),
        ] {
            assert_eq!(path(Path::new(is)), said);
        }
    }

    #[test]
    fn a_long_name_keeps_its_end() {
        assert_eq!(quoted("node_modules"), "“node_modules”");
        let long = quoted("a very long name of a holiday film.mp4");
        assert_eq!(long, "“a very long …ay film.mp4”");
        assert_eq!(long.chars().count(), NAME + 2);
        assert_eq!(quoted("a\u{202e}gpj\n"), "“a\u{fffd}gpj\u{fffd}”");
    }
}
