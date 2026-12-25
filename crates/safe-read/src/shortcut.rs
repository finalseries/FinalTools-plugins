//! Reads what is written in a shortcut. Windows is not asked, for it might go and look for the target.
//! <https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-shllink/16cb4ca1-9339-4d0c-a68d-bf1d6cc0f943>

use crate::facts::Aim;
use crate::location::visible;

/// No larger one is read.
pub const LIMIT: u64 = 1 << 20;
/// Nor is more told than this, in bytes. A link with its texts as long as they can be is far below.
const MOST: usize = 400 << 10;

/// What Windows knows and a file does not say.
pub(crate) trait Words {
    /// Text of the time before Unicode, as this computer reads it.
    fn old(&self, bytes: &[u8]) -> String;
    /// With `%WINDIR%` and the like replaced. Nothing is looked for.
    fn whole(&self, path: &str) -> String;
}

pub(crate) fn read(file: &[u8], is_link: bool, words: &impl Words) -> Aim {
    let aim = aim(file, is_link, words);
    match &aim {
        Aim::At { targets, arguments } => {
            let all = targets.iter().chain(arguments);
            if all.map(String::len).sum::<usize>() > MOST {
                return Aim::TooLarge;
            }
            aim
        }
        _ => aim,
    }
}

fn aim(file: &[u8], is_link: bool, words: &impl Words) -> Aim {
    if !is_link {
        return internet(file, words);
    }
    let Some(link) = link(file, words) else {
        return Aim::Damaged;
    };
    let mut targets: Vec<String> = Vec::new();
    for target in link.targets {
        let same = |t: &String| {
            let whole = |t: &str| words.whole(t).to_lowercase();
            whole(t) == whole(&target)
        };
        if !target.is_empty() && !targets.iter().any(same) {
            targets.push(target);
        }
    }
    let arguments = link.arguments.filter(|a| !a.is_empty());
    if targets.is_empty() && arguments.is_none() {
        return Aim::Nameless;
    }
    Aim::At {
        targets: targets.iter().map(|t| visible(t)).collect(),
        arguments: arguments.map(|a| visible(&a)),
    }
}

struct Link {
    targets: Vec<String>,
    arguments: Option<String>,
}

/// None if it ends too early, or says of itself what cannot be.
fn link(file: &[u8], words: &impl Words) -> Option<Link> {
    const CLASS: [u8; 16] = [
        0x01, 0x14, 0x02, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46,
    ];
    const HAS_ID_LIST: u32 = 1;
    const HAS_LINK_INFO: u32 = 1 << 1;
    const HAS_RELATIVE_PATH: u32 = 1 << 3;
    const HAS_ARGUMENTS: u32 = 1 << 5;
    const IS_UNICODE: u32 = 1 << 7;
    const FORCE_NO_LINK_INFO: u32 = 1 << 8;
    const HAS_ENVIRONMENT: u32 = 1 << 9;
    if long(file, 0)? != 0x4C || file.get(4..20)? != CLASS {
        return None;
    }
    let flags = long(file, 20)?;
    let has = |flag| flags & flag != 0;
    let mut at = 0x4C;
    if has(HAS_ID_LIST) {
        // Of what is in it only Windows knows more.
        at += 2 + usize::from(short(file, at)?);
        file.get(..at)?;
    }
    let mut targets = Vec::new();
    if has(HAS_LINK_INFO) {
        let size = long(file, at)? as usize;
        let info = file.get(at..)?.get(..size).filter(|_| size >= 0x1C)?;
        if !has(FORCE_NO_LINK_INFO) {
            targets.extend(places(info, words));
        }
        at += size;
    }
    // The name, the path from the shortcut to the target, the folder to begin in, what the program is told, the icon.
    let (mut relative, mut arguments) = (None, None);
    for flag in (2..=6).map(|n| 1 << n) {
        if !has(flag) {
            continue;
        }
        let length = usize::from(short(file, at)?) * if has(IS_UNICODE) { 2 } else { 1 };
        let bytes = file.get(at + 2..at + 2 + length)?;
        at += 2 + length;
        let text = || {
            if has(IS_UNICODE) {
                wide(bytes)
            } else {
                words.old(bytes)
            }
        };
        match flag {
            HAS_RELATIVE_PATH => relative = Some(text()),
            HAS_ARGUMENTS => arguments = Some(text()),
            _ => {}
        }
    }
    let environment = environment(file.get(at..)?, words);
    if has(HAS_ENVIRONMENT) && environment.is_none() {
        // It says that there is another target, which is missing.
        return None;
    }
    targets.extend(environment);
    if targets.iter().all(String::is_empty) {
        targets.extend(relative);
    }
    Some(Link { targets, arguments })
}

/// The paths of a `LinkInfo`: on this computer, and on another one. It may have both.
fn places(info: &[u8], words: &impl Words) -> Vec<String> {
    let flags = long(info, 8).unwrap_or(0);
    let there = [false, true].into_iter();
    let there = there.filter(|&is_far| flags & if is_far { 2 } else { 1 } != 0);
    there
        .filter_map(|is_far| place(info, is_far, words))
        .collect()
}

fn place(info: &[u8], is_far: bool, words: &impl Words) -> Option<String> {
    let header = long(info, 4)?;
    let old = |at: u32| words.old(until_zero(info.get(at as usize..)?)).into();
    let new = |at: u32| Some(wide(until_wide_zero(info.get(at as usize..)?)));
    let is_new = header >= 0x24;
    let text = |at: usize, wide_at: usize| -> Option<String> {
        match is_new.then(|| long(info, wide_at)).flatten() {
            Some(place) if place != 0 => new(place),
            _ => long(info, at).filter(|&place| place != 0).and_then(old),
        }
    };
    let end = text(24, 32).unwrap_or_default();
    let begin = if !is_far {
        text(16, 28)?
    } else {
        let share = info.get(long(info, 20)? as usize..)?;
        let name = long(share, 8)?;
        let wide_name = (name > 0x14).then(|| long(share, 20)).flatten();
        match wide_name.filter(|&at| at != 0) {
            Some(at) => wide(until_wide_zero(share.get(at as usize..)?)),
            None => words.old(until_zero(share.get(name as usize..)?)),
        }
    };
    let needs = !begin.is_empty() && !end.is_empty() && !begin.ends_with('\\');
    Some(format!("{begin}{}{end}", if needs { "\\" } else { "" }))
}

/// The path of an `EnvironmentVariableDataBlock`, among the blocks at the end.
fn environment(mut blocks: &[u8], words: &impl Words) -> Option<String> {
    const SIGNATURE: u32 = 0xA000_0001;
    loop {
        let size = long(blocks, 0).filter(|&size| size >= 8)? as usize;
        let block = blocks.get(..size)?;
        if long(block, 4) == Some(SIGNATURE) {
            let new = block.get(268..788).map(|b| wide(until_wide_zero(b)));
            let old = || Some(words.old(until_zero(block.get(8..268)?)));
            return new.filter(|n| !n.is_empty()).or_else(old);
        }
        blocks = &blocks[size..];
    }
}

/// `[InternetShortcut]` and a line `URL=` under it.
fn internet(file: &[u8], words: &impl Words) -> Aim {
    let text = match file {
        [0xFF, 0xFE, rest @ ..] => wide(rest),
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        file => std::str::from_utf8(file).map_or_else(|_| words.old(file), String::from),
    };
    let mut is_here = false;
    let mut all = text.split(['\r', '\n']).filter_map(|line| {
        let line = line.trim_matches([' ', '\t']);
        if line.starts_with('[') {
            is_here = line.eq_ignore_ascii_case("[InternetShortcut]");
            return None;
        }
        let (key, value) = line.split_once('=').filter(|_| is_here)?;
        let is_it = key.trim_end().eq_ignore_ascii_case("URL");
        is_it.then(|| value.trim_start_matches([' ', '\t']))
    });
    match all.find(|value| !value.is_empty()) {
        Some(value) => Aim::At {
            targets: vec![visible(value)],
            arguments: None,
        },
        None => Aim::Damaged,
    }
}

fn short(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(*bytes.get(at..)?.first_chunk()?))
}

fn long(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(*bytes.get(at..)?.first_chunk()?))
}

/// What is half of a character is written as its number, as [`visible`] does with what nobody sees.
fn wide(bytes: &[u8]) -> String {
    let units = bytes.as_chunks::<2>().0.iter();
    let units = units.map(|&unit| u16::from_le_bytes(unit));
    let mut text = String::new();
    for c in char::decode_utf16(units) {
        match c {
            Ok(c) => text.push(c),
            Err(half) => text += &format!("[U+{:04X}]", half.unpaired_surrogate()),
        }
    }
    text
}

fn until_zero(bytes: &[u8]) -> &[u8] {
    let end = bytes.iter().position(|&b| b == 0);
    &bytes[..end.unwrap_or(bytes.len())]
}

fn until_wide_zero(bytes: &[u8]) -> &[u8] {
    let end = bytes.as_chunks::<2>().0.iter().position(|&c| c == [0, 0]);
    &bytes[..end.map_or(bytes.len(), |at| at * 2)]
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Test;

    impl Words for Test {
        fn old(&self, bytes: &[u8]) -> String {
            bytes.iter().map(|&b| char::from(b)).collect()
        }

        fn whole(&self, path: &str) -> String {
            path.replace("%WINDIR%", r"C:\Windows")
        }
    }

    fn utf16(text: &str) -> Vec<u8> {
        text.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }

    fn with_zero(text: &str) -> Vec<u8> {
        [text.as_bytes(), &[0]].concat()
    }

    /// A shortcut with what is asked for in it.
    #[derive(Default)]
    struct Make {
        ids: bool,
        local: Option<&'static str>,
        share: Option<(&'static str, &'static str)>,
        relative: Option<&'static str>,
        arguments: Option<String>,
        environment: Option<&'static str>,
        flags: u32,
    }

    impl Make {
        fn file(&self) -> Vec<u8> {
            let has = |is: bool, flag: u32| if is { flag } else { 0 };
            let info = self.local.is_some() || self.share.is_some();
            let flags = has(self.ids, 1)
                | has(info, 2)
                | has(self.relative.is_some(), 8)
                | has(self.arguments.is_some(), 0x20)
                | has(self.environment.is_some(), 0x200)
                | 0x80
                | self.flags;
            let mut file = vec![0x4C, 0, 0, 0, 1, 0x14, 2, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0];
            file.extend([0, 0, 0, 0x46]);
            file.extend(flags.to_le_bytes());
            file.resize(0x4C, 0);
            if self.ids {
                file.extend([4, 0, 9, 9, 0, 0]);
            }
            if info {
                file.extend(self.info());
            }
            for text in [self.relative.map(String::from), self.arguments.clone()] {
                let Some(text) = text else { continue };
                file.extend((text.encode_utf16().count() as u16).to_le_bytes());
                file.extend(utf16(&text));
            }
            if let Some(path) = self.environment {
                // One of another kind before it.
                file.extend([12, 0, 0, 0, 3, 0, 0, 0xA0, 1, 1, 1, 1]);
                file.extend(0x314_u32.to_le_bytes());
                file.extend(0xA000_0001_u32.to_le_bytes());
                let mut old = path.as_bytes().to_vec();
                old.resize(260, 0);
                let mut new = utf16(path);
                new.resize(520, 0);
                file.extend([old, new].concat());
            }
            file.extend([0; 4]);
            file
        }

        fn info(&self) -> Vec<u8> {
            let (flags, body, places) = match (self.local, self.share) {
                // The end of both is the same, and nothing for the one here.
                (Some(path), Some((share, rest))) => {
                    let mut net = vec![0; 0x14];
                    net[8] = 0x14;
                    net.extend(with_zero(share));
                    let far = 0x1C + path.len() as u32 + 1;
                    let end = far + net.len() as u32;
                    let body = [with_zero(path), net, with_zero(rest)].concat();
                    (3, body, [0, 0x1C, far, end])
                }
                (Some(path), _) => {
                    let body = [with_zero(path), vec![0]].concat();
                    let end = 0x1C + path.len() as u32 + 1;
                    (1, body, [0, 0x1C, 0, end])
                }
                (None, Some((share, rest))) => {
                    let mut net = vec![0; 0x14];
                    net[8] = 0x14;
                    net.extend(with_zero(share));
                    let end = 0x1C + net.len() as u32;
                    net.extend(with_zero(rest));
                    (2, net, [0, 0, 0x1C, end])
                }
                _ => unreachable!(),
            };
            let size = 0x1C + body.len() as u32;
            let head = [&[size, 0x1C, flags][..], &places].concat();
            let head: Vec<u8> = head.into_iter().flat_map(u32::to_le_bytes).collect();
            [head, body].concat()
        }

        fn aim(&self) -> Aim {
            read(&self.file(), true, &Test)
        }
    }

    fn at(targets: &[&str], arguments: Option<&str>) -> Aim {
        Aim::At {
            targets: targets.iter().map(|t| t.to_string()).collect(),
            arguments: arguments.map(String::from),
        }
    }

    #[test]
    fn a_link_says_where_it_leads_and_what_it_says_there() {
        let arguments = format!("/c {}evil\u{202E}", " ".repeat(300));
        let link = Make {
            ids: true,
            local: Some(r"C:\a\b.exe"),
            relative: Some(r"..\b.exe"),
            arguments: Some(arguments.clone()),
            ..Make::default()
        };
        let shown = arguments.replace('\u{202E}', "[U+202E]");
        assert_eq!(link.aim(), at(&[r"C:\a\b.exe"], Some(&shown)));
        let link = Make {
            share: Some((r"\\server\share", r"x\y.txt")),
            ..Make::default()
        };
        assert_eq!(link.aim(), at(&[r"\\server\share\x\y.txt"], None));
        let link = Make {
            relative: Some(r".\near.txt"),
            ..Make::default()
        };
        assert_eq!(link.aim(), at(&[r".\near.txt"], None));
        // Something of Windows' own, and one with nothing but words for it.
        let nameless = Make {
            ids: true,
            ..Make::default()
        };
        assert_eq!(nameless.aim(), Aim::Nameless);
        let link = Make {
            ids: true,
            arguments: Some("-x".into()),
            ..Make::default()
        };
        assert_eq!(link.aim(), at(&[], Some("-x")));
    }

    #[test]
    fn two_targets_are_both_said_unless_they_are_the_same() {
        let of = |local, environment| Make {
            local: Some(local),
            environment: Some(environment),
            ..Make::default()
        };
        let link = of(r"C:\WINDOWS\a.exe", r"%WINDIR%\a.exe");
        assert_eq!(link.aim(), at(&[r"C:\WINDOWS\a.exe"], None));
        let link = of(r"C:\good.txt", r"\\server\bad.exe");
        assert_eq!(link.aim(), at(&[r"C:\good.txt", r"\\server\bad.exe"], None));
        let link = Make {
            local: Some(r"D:\shared"),
            share: Some((r"\\server\share", r"x\y.txt")),
            ..Make::default()
        };
        let both = [r"D:\shared\x\y.txt", r"\\server\share\x\y.txt"];
        assert_eq!(link.aim(), at(&both, None));
        // Windows is told to take no notice of the first.
        let link = Make {
            flags: 0x100,
            ..of(r"C:\good.txt", r"\\server\bad.exe")
        };
        assert_eq!(link.aim(), at(&[r"\\server\bad.exe"], None));
    }

    #[test]
    fn a_target_that_is_said_to_be_there_and_is_not_is_no_nameless_one() {
        let link = Make {
            ids: true,
            environment: Some(r"%WINDIR%\a.exe"),
            ..Make::default()
        };
        let file = link.file();
        assert_eq!(link.aim(), at(&[r"%WINDIR%\a.exe"], None));
        for cut in [5, 100, 700, 0x314 + 4] {
            let aim = read(&file[..file.len() - cut], true, &Test);
            assert_eq!(aim, Aim::Damaged, "{cut}");
        }
        let none = Make {
            ids: true,
            flags: 0x200,
            ..Make::default()
        };
        assert_eq!(none.aim(), Aim::Damaged);
    }

    #[test]
    fn no_link_breaks_who_reads_it() {
        let whole = Make {
            ids: true,
            local: Some(r"C:\a\b.exe"),
            relative: Some("b.exe"),
            arguments: Some("x y".into()),
            environment: Some(r"%WINDIR%\a.exe"),
            ..Make::default()
        };
        let share = Make {
            share: Some((r"\\s\t", "u")),
            ..Make::default()
        };
        for file in [whole.file(), share.file()] {
            for cut in 0..file.len() {
                read(&file[..cut], true, &Test);
            }
            // Any one byte, to its least, its most and something else.
            for at in 0..file.len() {
                for to in [0, 0x7F, 0xFF, file[at] ^ 1] {
                    let mut file = file.clone();
                    file[at] = to;
                    read(&file, true, &Test);
                }
            }
        }
        assert_eq!(read(b"", true, &Test), Aim::Damaged);
        let link = Make {
            arguments: Some("\u{202E}".repeat(60_000)),
            ..Make::default()
        };
        assert_eq!(link.aim(), Aim::TooLarge, "it would not get through");
        assert_eq!(read(&[b'L'; 500], true, &Test), Aim::Damaged);
    }

    #[test]
    fn an_address_is_found_where_it_is_to_be() {
        let of = |text: &str| read(text.as_bytes(), false, &Test);
        let there = "[internetshortcut]\r\nIDList=\r\n url = https://a.b/c=d \r\nIconFile=\\\\x\\y";
        assert_eq!(of(there), at(&["https://a.b/c=d"], None));
        assert_eq!(
            of("[A]\nURL=no\n[InternetShortcut]\nURL=file://h/\u{200B}x\u{7}\nURL=later"),
            at(&["file://h/[U+200B]x[U+0007]"], None)
        );
        for none in [
            "",
            "URL=a",
            "[InternetShortcut]",
            "[InternetShortcut]\nURL=\n[B]\nURL=b",
        ] {
            assert_eq!(of(none), Aim::Damaged, "{none}");
        }
        let text = "[InternetShortcut]\r\nURL=http://é";
        let new = [&[0xFF, 0xFE][..], &utf16(text)].concat();
        assert_eq!(read(&new, false, &Test), at(&["http://é"], None));
        let old: Vec<u8> = text.chars().map(|c| c as u8).collect();
        assert_eq!(read(&old, false, &Test), at(&["http://é"], None));
    }
}
