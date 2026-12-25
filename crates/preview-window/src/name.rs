//! Names that are too long for the room there is.

/// `name` if it is no wider than `room`, or its beginning and its end with a mark between them. The end has the last
/// extension in it, so that nobody takes a file for another kind.
pub fn shorten(name: &str, room: i32, width: impl Fn(&str) -> i32) -> String {
    if width(name) <= room {
        return name.into();
    }
    let chars: Vec<char> = name.chars().collect();
    let extension = chars.iter().rposition(|&c| c == '.').filter(|&at| at > 0);
    let extension = extension.map_or(0, |at| chars.len() - at);
    let with = |begin: usize, end: usize| -> String {
        let (begin, end) = (chars[..begin].iter(), chars[chars.len() - end..].iter());
        begin.chain(['…'].iter()).chain(end).collect()
    };
    // Some of what is before the extension stays too, as long as it is a short one. A long one is whole if there is room.
    let end = match extension {
        ..=16 => extension + 3,
        _ if width(&with(0, extension)) <= room => extension,
        _ => 16,
    };
    let end = end.min(chars.len());
    let (mut fits, mut not) = (0, chars.len() - end + 1);
    while fits + 1 < not {
        let half = (fits + not) / 2;
        if width(&with(half, end)) <= room {
            fits = half;
        } else {
            not = half;
        }
    }
    let mut end = end;
    while fits == 0 && end > 1 && width(&with(0, end)) > room {
        end -= 1;
    }
    with(fits, end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_extension_is_always_seen() {
        let width = |s: &str| s.chars().count() as i32;
        assert_eq!(shorten("a.txt", 5, width), "a.txt");
        assert_eq!(shorten("abcdefghij.txt", 10, width), "ab…hij.txt");
        let long = format!("{}.jpg.exe", "很长".repeat(100));
        for room in [8, 12, 20, 60, 150] {
            let short = shorten(&long, room, width);
            assert!(width(&short) <= room, "{short}");
            assert!(short.ends_with(".exe") && short.contains('…'));
        }
        assert_eq!(shorten(&long, 3, width), "…xe");
        let long = "abcdefghij.settingcontent-ms";
        assert_eq!(shorten(long, 20, width), "a….settingcontent-ms");
        assert_eq!(shorten(long, 19, width), "….settingcontent-ms");
        assert_eq!(shorten(long, 18, width), "a…ettingcontent-ms");
        let all = format!("a.{}", "x".repeat(300));
        assert_eq!(width(&shorten(&all, 40, width)), 40);
        assert_eq!(width(&shorten(&"x".repeat(300), 40, width)), 40);
        assert!(shorten(&all, 0, width).starts_with('…'));
    }
}
