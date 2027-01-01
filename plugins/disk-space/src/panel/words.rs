//! Sizes, counts and names as the person reads them.

use std::path::Path;

use lang::{tr, trf, Lang, Text};

/// How wide a name may be in a sentence, where a Chinese character is 2 and a letter 1.
const NAME: usize = 32;
/// And on the button under the rings, beside which there may be a reason to read.
const LABEL: usize = 24;
/// The same for a row's title: more than it has room for, and far from what FinalTools takes at most.
const TITLE: usize = 200;
/// And for a path, which breaks into lines.
const PATH: usize = 400;

/// The number and its unit, of at most three digits, cut off as Windows does it: a drive is never said to have more than it has.
pub fn parts(bytes: u64) -> (String, &'static str) {
    const UNITS: [&str; 5] = ["KB", "MB", "GB", "TB", "PB"];
    if bytes < 1000 {
        return if bytes == 0 {
            ("0".into(), "KB")
        } else {
            let one = bytes == 1;
            let unit = tr!("字节", "bytes");
            (
                bytes.to_string(),
                if one { tr!("字节", "byte") } else { unit },
            )
        };
    }
    let mut unit = 0;
    let mut of = 1u128 << 10;
    // From a thousand on it is a part of the next unit, or it would have four digits.
    while u128::from(bytes) >= of * 1000 && unit + 1 < UNITS.len() {
        of <<= 10;
        unit += 1;
    }
    (digits(bytes.into(), of), UNITS[unit])
}

pub fn size(bytes: u64) -> String {
    let (number, unit) = parts(bytes);
    format!("{number} {unit}")
}

/// So many of them: exact below ten thousand, and of three digits at most from there on, as one says it. In English always
/// exact, and `one` of them has a name of its own.
pub fn count(n: u64, many: Text, one: &str) -> String {
    let [what, many] = many.both();
    if lang::current() == Lang::En {
        return lang::count(n, one, many);
    }
    // One language: the units of Chinese, where each is ten thousand times the one before.
    let (of, unit) = match n {
        0..=999 => return format!("{n} {what}"),
        1_000..=9_999 => return format!("{},{:03} {what}", n / 1000, n % 1000),
        10_000..=99_999_999 => (10_000, "万"),
        _ => (100_000_000, "亿"),
    };
    format!("{} {unit}{what}", digits(n.into(), of))
}

pub fn files(n: u64) -> String {
    count(n, Text::new("个文件", "files"), "file")
}

/// `n` of `of`, cut off after three digits.
fn digits(n: u128, of: u128) -> String {
    let hundredths = n * 100 / of;
    let (whole, part) = (hundredths / 100, hundredths % 100);
    let number = match whole {
        0..=9 => format!("{whole}.{part:02}"),
        10..=99 => format!("{whole}.{}", part / 10),
        _ => return whole.to_string(),
    };
    number.trim_end_matches('0').trim_end_matches('.').into()
}

/// How much of `whole` was found, in the middle of the rings.
pub fn found(part: u64, whole: u64) -> String {
    let ((part, small), (whole, unit)) = (parts(part), parts(whole));
    if small == unit {
        trf!(
            "已扫描 {part} / {whole} {unit}",
            "Scanned {part} of {whole} {unit}"
        )
    } else {
        trf!(
            "已扫描 {part} {small} / {whole} {unit}",
            "Scanned {part} {small} of {whole} {unit}"
        )
    }
}

pub fn share(part: u64, whole: u64) -> String {
    match u128::from(part) * 100 / u128::from(whole.max(1)) {
        0 if part == 0 => "0%".into(),
        0 => tr!("不到 1%", "Less than 1%").into(),
        n => format!("{}%", n.min(100)),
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

/// How wide it is, near enough.
fn wide(c: char) -> usize {
    // One language: where the wide characters begin.
    if c < '\u{1100}' || ('\u{2000}'..'\u{2e80}').contains(&c) {
        1
    } else {
        2
    }
}

/// No wider than that: what is left out is in the middle, for the end of a name says what kind of file it is.
pub fn shorten(text: &str, most: usize) -> String {
    if text.chars().map(wide).sum::<usize>() <= most {
        return text.into();
    }
    let end = (most - 1) / 2;
    let fits = |room: usize| {
        let mut taken = 0;
        move |c: &char| {
            taken += wide(*c);
            taken <= room
        }
    };
    let start: String = text.chars().take_while(fits(most - 1 - end)).collect();
    let end: Vec<char> = text.chars().rev().take_while(fits(end)).collect();
    let end: String = end.into_iter().rev().collect();
    format!("{start}…{end}")
}

pub fn title(name: &str) -> String {
    // Printable ASCII needs no cleaning and takes one unit per byte.
    if name.len() <= TITLE && name.is_ascii() && !name.as_bytes().iter().any(u8::is_ascii_control) {
        return name.to_owned();
    }
    shorten(&clean(name), TITLE)
}

/// A name inside a sentence.
pub fn quoted(name: &str) -> String {
    format!("“{}”", shorten(&clean(name), NAME))
}

/// The same where there is less room.
pub fn labelled(name: &str) -> String {
    format!("“{}”", shorten(&clean(name), LABEL))
}

/// Without the sign Windows needs before a name it would take for another one.
pub fn path(path: &Path) -> String {
    let path = path.to_string_lossy();
    let plain = match path.strip_prefix(r"\\?\UNC\") {
        Some(share) => format!(r"\\{share}"),
        None => path.strip_prefix(r"\\?\").unwrap_or(&path).into(),
    };
    // The name is whole, however long: another one there may differ from it in one letter only.
    let name = plain.rfind('\\').map_or(0, |n| n + 1);
    let (folder, name) = plain.split_at(name);
    format!("{}{}", shorten(&clean(folder), PATH), clean(name))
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
        for (files, said) in [
            (0, "0 个文件"),
            (999, "999 个文件"),
            (1_000, "1,000 个文件"),
            (9_999, "9,999 个文件"),
            (10_000, "1 万个文件"),
            (12_345, "1.23 万个文件"),
            (3_900_000, "390 万个文件"),
            (14_300_000, "1430 万个文件"),
            (99_999_999, "9999 万个文件"),
            (123_456_789, "1.23 亿个文件"),
        ] {
            assert_eq!(super::files(files), said);
        }
        assert_eq!(share(32, 100), "32%");
        assert_eq!(share(1, 1000), "不到 1%");
        assert_eq!(share(0, 0), "0%");
        assert_eq!(share(u64::MAX, u64::MAX), "100%");
        assert_eq!(found(515 << 30, 894 << 30), "已扫描 515 / 894 GB");
        assert_eq!(found(3 << 20, 894 << 30), "已扫描 3 MB / 894 GB");
    }

    #[test]
    fn sizes_and_counts_in_english() {
        lang::with(Lang::En, || {
            assert_eq!(
                [size(0), size(1), size(512)],
                ["0 KB", "1 byte", "512 bytes"]
            );
            let of = [files(0), files(1), files(14_300_000)];
            assert_eq!(of, ["0 files", "1 file", "14,300,000 files"]);
            assert_eq!(found(515 << 30, 894 << 30), "Scanned 515 of 894 GB");
            assert_eq!(found(3 << 20, 894 << 30), "Scanned 3 MB of 894 GB");
            assert_eq!(share(1, 1000), "Less than 1%");
        });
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
    fn a_path_has_the_whole_name_and_as_much_of_the_folders_as_there_is_room_for() {
        let named = |c: &str| format!("{}{c}{}", "甲".repeat(105), "乙".repeat(105));
        let folder = format!(r"C:\{}", format!(r"{}\", "f".repeat(200)).repeat(5));
        let of = |c: &str| path(Path::new(&format!("{folder}{}", named(c))));
        assert_ne!(of("丙"), of("丁"));
        assert!(of("丙").ends_with(&format!(r"\{}", named("丙"))));
        assert!(of("丙").starts_with(r"C:\f") && of("丙").contains('…'));
        assert!(of("丙").chars().count() <= PATH + 211);
    }

    #[test]
    fn titles_are_cleaned_before_measuring_their_width() {
        for name in ["", " ~work-01.txt", "報告の写し.pdf", "a😀e\u{301}"] {
            assert_eq!(title(name), name);
        }
        for c in ['\0', '\n', '\x7f', '\u{85}', '\u{202e}', '\u{2069}'] {
            assert_eq!(title(&format!("a{c}b")), "a\u{fffd}b");
        }
        for name in [
            "a".repeat(TITLE),
            "b".repeat(TITLE + 1),
            "中".repeat(TITLE / 2),
            format!("{}\x7f", "x".repeat(TITLE - 1)),
        ] {
            assert_eq!(title(&name), shorten(&clean(&name), TITLE));
        }
    }

    #[test]
    fn a_long_name_keeps_its_end() {
        assert_eq!(quoted("node_modules"), "“node_modules”");
        let long = quoted("a very long name of a holiday film.mp4");
        assert_eq!(long, "“a very long name…oliday film.mp4”");
        assert_eq!(long.chars().count(), NAME + 2);
        assert_eq!(
            labelled("一个很长很长名字的文件用来试.iso"),
            "“一个很长很长…用来试.iso”"
        );
        assert_eq!(quoted("a\u{202e}gpj\n"), "“a\u{fffd}gpj\u{fffd}”");
    }
}
