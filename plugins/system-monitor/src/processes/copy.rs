//! What goes into the clipboard (SM-REQ-435 to 438): a row or a cell as it is shown, without what is the person's own.

use std::net::Ipv6Addr;
use std::ops::Range;

use super::field::{before, members, missing, Cell, Field, Part};
use crate::metrics::outside::{mark, Outside, LONG};
use crate::words::{self, Word};

/// What is not to be copied, as far as this computer knows it by itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Names {
    pub computers: Vec<String>,
    pub accounts: Vec<String>,
    /// The folder of the account this program runs as.
    pub own_folder: Option<String>,
    /// Those of other accounts. The usual places are known without this.
    pub folders: Vec<String>,
}

/// Text for the clipboard, and what was done to it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Copied {
    pub text: String,
    /// How many names were replaced.
    pub replaced: usize,
    /// Those that are never copied with the others, although they are shown.
    pub left_out: Vec<Field>,
}

/// The titles and what is below them, with a tab between two.
pub fn row(cells: Vec<(Field, Cell)>, names: &Names) -> Copied {
    let mut copied = Copied::default();
    let (mut titles, mut values) = (Vec::new(), Vec::new());
    for (field, of) in cells {
        if field.is_private() {
            copied.left_out.push(field);
            continue;
        }
        titles.push(field.name().text().to_string());
        let value = cell(&of, names);
        copied.replaced += value.replaced;
        values.push(value.text);
    }
    copied.text = format!("{}\r\n{}", titles.join("\t"), values.join("\t"));
    copied
}

/// The same of any other list.
pub fn table(titles: &[Word], cells: &[Cell], names: &Names) -> Copied {
    let titles: Vec<_> = titles.iter().map(|t| t.text().to_string()).collect();
    let cells: Vec<Copied> = cells.iter().map(|of| cell(of, names)).collect();
    let values: Vec<&str> = cells.iter().map(|c| c.text.as_str()).collect();
    Copied {
        text: format!("{}\r\n{}", titles.join("\t"), values.join("\t")),
        replaced: cells.iter().map(|c| c.replaced).sum(),
        left_out: Vec::new(),
    }
}

/// One below the other.
pub fn lines(cells: &[Cell], names: &Names) -> Copied {
    let lines: Vec<Copied> = cells.iter().map(|of| cell(of, names)).collect();
    let text: Vec<&str> = lines.iter().map(|l| l.text.as_str()).collect();
    Copied {
        text: text.join("\r\n"),
        replaced: lines.iter().map(|l| l.replaced).sum(),
        left_out: Vec::new(),
    }
}

/// `field` is one that may be copied.
pub fn cell(cell: &Cell, names: &Names) -> Copied {
    let mut copied = Copied::default();
    for (n, part) in cell.iter().enumerate() {
        copied.text.push_str(&before(cell, n));
        match part {
            Part::Small(text) | Part::Unseen(text) => copied.text.push_str(text),
            Part::Members(count) => copied.text.push_str(&members(*count)),
            Part::Own(text) => copied.text.push_str(text),
            Part::Missing(count) => copied.text.push_str(&missing(*count)),
            Part::State(state) => copied.text.push_str(&state.text()),
            Part::Outside(of) if of.is_empty() => copied.text.push_str(&words::BLANK.text()),
            Part::Outside(of) => {
                let (text, replaced) = redacted(of, names);
                copied.text.push_str(&text);
                copied.replaced += replaced;
                if of.is_cut() {
                    let cut = words::BESIDE.with(&[&words::CUT.text()]);
                    copied.text.push_str(&cut);
                }
            }
        }
    }
    copied
}

/// What is put in the place of a part of the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Instead {
    Computer,
    Account,
    Address,
    OwnFolder,
    Folder,
}

impl Instead {
    fn text(self) -> gpui::SharedString {
        match self {
            Instead::Computer => words::INSTEAD_COMPUTER.text(),
            Instead::Account => words::INSTEAD_ACCOUNT.text(),
            Instead::Address => words::INSTEAD_ADDRESS.text(),
            Instead::OwnFolder => "%USERPROFILE%".into(),
            Instead::Folder => words::INSTEAD_FOLDER.text(),
        }
    }
}

type Letters = [char];
type Replaced = (Range<usize>, Instead);

fn same(a: char, b: char) -> bool {
    a == b || a.to_lowercase().eq(b.to_lowercase())
}

fn is_word(of: Option<&char>) -> bool {
    of.is_some_and(char::is_ascii_alphanumeric)
}

/// Neither before nor behind it is a letter or a digit (SM-REQ-636).
fn is_whole(text: &Letters, at: &Range<usize>) -> bool {
    let before = at.start.checked_sub(1).and_then(|n| text.get(n));
    !is_word(before) && !is_word(text.get(at.end))
}

fn begins(text: &Letters, at: usize, with: &Letters) -> bool {
    text.get(at..at + with.len())
        .is_some_and(|part| part.iter().zip(with).all(|(a, b)| same(*a, *b)))
}

fn letters(text: &str) -> Vec<char> {
    text.chars().collect()
}

fn is_slash(c: Option<&char>) -> bool {
    matches!(c, Some('\\' | '/'))
}

/// Whether the name of a folder ends before it: it is the end, or nothing that a name may have.
fn ends_name(c: Option<&char>) -> bool {
    c.is_none_or(|c| matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
}

/// Where names are in what came, the first of them first.
fn found(text: &Letters, names: &Names) -> Vec<Replaced> {
    let mut found = folders(text, names);
    let is_free = |found: &[Replaced], at: &Range<usize>| {
        found
            .iter()
            .all(|(f, _)| f.end <= at.start || at.end <= f.start)
    };
    for host in hosts(text) {
        if is_free(&found, &host) {
            found.push((host, Instead::Computer));
        }
    }
    let mut others = Vec::new();
    for (names, instead) in [
        (&names.computers, Instead::Computer),
        (&names.accounts, Instead::Account),
    ] {
        for name in names.iter().map(|n| letters(n)).filter(|n| !n.is_empty()) {
            let at = (0..text.len()).filter(|at| begins(text, *at, &name));
            let at = at.map(|at| at..at + name.len());
            others.extend(at.filter(|at| is_whole(text, at)).map(|at| (at, instead)));
        }
    }
    others.extend(addresses(text).into_iter().map(|at| (at, Instead::Address)));
    // The longest, then by kind, then the first of them.
    others.sort_by_key(|(at, instead)| (std::cmp::Reverse(at.len()), *instead, at.start));
    for (at, instead) in others {
        if is_free(&found, &at) {
            found.push((at, instead));
        }
    }
    found.sort_by_key(|(at, _)| at.start);
    found
}

/// The text with other words for the names in it and otherwise as it came, to be kept (SM-REQ-1011).
pub fn kept(of: &Outside, names: &Names) -> Outside {
    let all = of.letters();
    let text: Vec<char> = all.iter().map(|(c, _)| *c).collect();
    let mut next = found(&text, names).into_iter().peekable();
    if next.peek().is_none() {
        return of.clone();
    }
    let mut units = Vec::with_capacity(of.kept().len());
    let mut at = 0;
    while at < all.len() {
        if let Some((range, instead)) = next.next_if(|(range, _)| range.start == at) {
            units.extend(instead.text().encode_utf16());
            at = range.end;
            continue;
        }
        match all[at] {
            // Half of a character.
            (_, Some(unit @ 0xd800..0xe000)) => units.push(unit as u16),
            (c, _) => units.extend_from_slice(c.encode_utf16(&mut [0; 2])),
        }
        at += 1;
    }
    let new = Outside::new(&units, LONG);
    Outside::again(new.kept(), of.is_cut() || new.is_cut())
}

/// The text as it is shown, with other words for the names in it, and how many there were. It is looked for them in what
/// came, not in the marks.
fn redacted(of: &Outside, names: &Names) -> (String, usize) {
    let all = of.letters();
    let text: Vec<char> = all.iter().map(|(c, _)| *c).collect();
    let found = found(&text, names);
    let mut out = String::with_capacity(text.len());
    let mut next = found.iter().peekable();
    let mut at = 0;
    while at < all.len() {
        if let Some((range, instead)) = next.next_if(|(range, _)| range.start == at) {
            out.push_str(&instead.text());
            at = range.end;
            continue;
        }
        match all[at] {
            (_, Some(of)) => out.push_str(&mark(of)),
            (c, None) => out.push(c),
        }
        at += 1;
    }
    (out, found.len())
}

/// The folders of accounts, up to and with the name of the account (SM-REQ-436).
fn folders(text: &Letters, names: &Names) -> Vec<Replaced> {
    let own = names.own_folder.iter().map(|f| (f, Instead::OwnFolder));
    let others = names.folders.iter().map(|f| (f, Instead::Folder));
    let known: Vec<_> = own
        .chain(others)
        .map(|(folder, instead)| (letters(folder.trim_end_matches('\\')), instead))
        .filter(|(folder, _)| folder.len() > 3)
        .collect();
    let mut found: Vec<Replaced> = Vec::new();
    let mut at = 0;
    while at < text.len() {
        let is_known = |(folder, _): &&(Vec<char>, Instead)| {
            let before = at.checked_sub(1).and_then(|n| text.get(n));
            // `mia` is not the beginning of `mia-2`.
            begins(text, at, folder) && !is_word(before) && ends_name(text.get(at + folder.len()))
        };
        let longest = known.iter().filter(is_known).max_by_key(|(f, _)| f.len());
        let here = match longest {
            Some((folder, instead)) => Some((folder.len(), *instead)),
            None => usual_folder(text, at).map(|long| (long, Instead::Folder)),
        };
        match here {
            Some((long, instead)) => {
                found.push((at..at + long, instead));
                at += long;
            }
            None => at += 1,
        }
    }
    found
}

/// How long the folder of an account is that begins here, by where Windows has them: `C:\Users\somebody`. Also one of an
/// account that is gone, and by the name of the volume's device.
fn usual_folder(text: &Letters, at: usize) -> Option<usize> {
    const SHARED: [&str; 4] = ["Public", "Default", "Default User", "All Users"];
    let before = at.checked_sub(1).and_then(|n| text.get(n));
    if is_word(before) {
        return None;
    }
    let device = letters(r"\Device\HarddiskVolume");
    let mut end = if begins(text, at, &device) {
        let digits = text[at + device.len()..].iter();
        at + device.len() + digits.take_while(|c| c.is_ascii_digit()).count()
    } else {
        let is_drive = text[at].is_ascii_alphabetic() && text.get(at + 1) == Some(&':');
        is_drive.then_some(at + 2)?
    };
    if !is_slash(text.get(end)) || !begins(text, end + 1, &letters("Users")) {
        return None;
    }
    end += 1 + "Users".len();
    if !is_slash(text.get(end)) {
        return None;
    }
    let name = &text[end + 1..];
    let long = name.iter().take_while(|c| !ends_name(Some(c))).count();
    let name: String = name[..long].iter().collect();
    let is_shared = SHARED.iter().any(|s| s.eq_ignore_ascii_case(&name));
    (long > 0 && !is_shared).then_some(end + 1 + long - at)
}

/// The computer in `\\computer\folder`, whichever it is.
fn hosts(text: &Letters) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    for at in 0..text.len() {
        let is_first = at == 0 || !is_slash(text.get(at - 1));
        let long_form = letters(r"\\?\UNC\");
        let start = match text[at..] {
            _ if begins(text, at, &long_form) => at + long_form.len(),
            ['\\', '\\', ..] if is_first => at + 2,
            _ => continue,
        };
        let is_name = |c: &&char| !matches!(c, '\\' | '/' | ':' | '"' | '<' | '>' | '|');
        let long = text[start..].iter().take_while(is_name).count();
        let is_own_form = matches!(text[start..start + long], ['?' | '.']);
        if long > 0 && !is_own_form && is_slash(text.get(start + long)) {
            found.push(start..start + long);
        }
    }
    found
}

fn addresses(text: &Letters) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    for at in 0..text.len() {
        if is_word(at.checked_sub(1).and_then(|n| text.get(n))) {
            continue;
        }
        if let Some(long) = v4(&text[at..]).filter(|long| is_whole(text, &(at..at + long))) {
            found.push(at..at + long);
        }
        // The longest that is one. None is longer than this, with an address of the older kind at its end.
        let is_of_one = |c: &&char| c.is_ascii_hexdigit() || matches!(c, ':' | '.');
        let run = text[at..].iter().take(45).take_while(is_of_one).count();
        let has_two = |part: &Letters| part.iter().filter(|c| **c == ':').count() >= 2;
        let v6 = (2..=run).rev().find(|long| {
            let part = &text[at..at + long];
            has_two(part)
                && is_whole(text, &(at..at + long))
                && part.iter().collect::<String>().parse::<Ipv6Addr>().is_ok()
        });
        found.extend(v6.map(|long| at..at + long));
    }
    found
}

/// How long the four numbers are that the text begins with. With zeros in front too, which people write.
fn v4(text: &Letters) -> Option<usize> {
    let mut at = 0;
    for n in 0..4 {
        if n > 0 {
            if text.get(at) != Some(&'.') {
                return None;
            }
            at += 1;
        }
        let digits = text[at..].iter().take_while(|c| c.is_ascii_digit()).count();
        let number: String = text[at..at + digits.min(3)].iter().collect();
        if digits > 3 || !number.parse().is_ok_and(|n: u16| n < 256) {
            return None;
        }
        at += digits;
    }
    Some(at)
}

#[cfg(test)]
mod tests {
    use super::super::field::State;
    use super::super::tests::outside;
    use super::*;
    use crate::source::Lack;

    fn names() -> Names {
        Names {
            computers: vec!["PC".into(), "pc.lan".into()],
            accounts: vec!["mia".into(), "Jörg".into(), "PC".into(), "a.b".into()],
            own_folder: Some(r"C:\Users\mia".into()),
            folders: vec![r"D:\People\Jörg".into(), r"C:\Users\mia.PC".into()],
        }
    }

    fn of(text: &str) -> (String, usize) {
        redacted(&outside(text), &names())
    }

    fn is(text: &str, to: &str, replaced: usize) {
        assert_eq!(of(text), (to.to_owned(), replaced), "{text}");
    }

    #[test]
    fn the_folder_of_every_account_has_another_name() {
        is(r"C:\Users\Mia\a.exe", r"%USERPROFILE%\a.exe", 1);
        is(r"c:\users\MIA", "%USERPROFILE%", 1);
        is(r"C:\Users\mia.PC\a.exe", r"<用户文件夹>\a.exe", 1);
        is(r"C:\Users\miaow\a.exe", r"<用户文件夹>\a.exe", 1);
        is(r"C:\Users\mia-chen\a.exe", r"<用户文件夹>\a.exe", 1);
        is(r"C:\Users\mia chen", "<用户文件夹>", 1);
        is(r#""C:\Users\mia" x"#, r#""%USERPROFILE%" x"#, 1);
        is(r"C:\Users\some body\a.exe", r"<用户文件夹>\a.exe", 1);
        is(r"\\?\C:\Users\x\a.exe", r"\\?\<用户文件夹>\a.exe", 1);
        is(r"D:\people\jÖrg\a.exe", r"<用户文件夹>\a.exe", 1);
        let device = r"\Device\HarddiskVolume12\Users\x\a.exe";
        is(device, r"<用户文件夹>\a.exe", 1);
        for shared in [r"C:\Users\Public\a.exe", r"C:\Users\", r"C:\Userson\x\y"] {
            is(shared, shared, 0);
        }
        is(
            r"C:\Users\mia\mia\Jörg.exe",
            r"%USERPROFILE%\<账号名称>\<账号名称>.exe",
            3,
        );
        // With a mark in it: the name of the folder is what came.
        is("C:\\Users\\x\u{202e}y\\a", r"<用户文件夹>\a", 1);
    }

    #[test]
    fn names_are_replaced_whole_and_the_longest_first() {
        is(
            "On pc, PCIe and PC_1",
            "On <电脑名称>, PCIe and <电脑名称>_1",
            2,
        );
        is("pc.lan.txt", "<电脑名称>.txt", 1);
        is("mia/miaow/MIA", "<账号名称>/miaow/<账号名称>", 2);
        is("mia在这里", "<账号名称>在这里", 1);
        is("x.a.b.y", "x.<账号名称>.y", 1);
        is("a\u{200b}mia", "a[U+200B]<账号名称>", 1);
        is(r"\\Server-1\share\pc", r"\\<电脑名称>\share\<电脑名称>", 2);
        is(r"\\?\UNC\10.0.0.1\s", r"\\?\UNC\<电脑名称>\s", 1);
        is(r"\\?\Volume{1}\x", r"\\?\Volume{1}\x", 0);
    }

    /// SM-REQ-636: of names that have letters in common the longest counts, and then the first.
    #[test]
    fn letters_of_two_names_are_replaced_once() {
        let names = |computer: &str, accounts: &[&str]| Names {
            computers: vec![computer.into()],
            accounts: accounts.iter().map(ToString::to_string).collect(),
            ..Names::default()
        };
        let of = |text, names| redacted(&outside(text), &names);
        assert_eq!(
            of("LAB-PC-USER", names("LAB-PC", &["PC-USER"])),
            ("LAB-<账号名称>".into(), 1)
        );
        for accounts in [["QA-AB", "AB-CD"], ["AB-CD", "QA-AB"]] {
            assert_eq!(
                of("QA-AB-CD", names("X", &accounts)),
                ("<账号名称>-CD".into(), 1)
            );
        }
        assert_eq!(of("del /q Guest", names("X", &[])).1, 0);
    }

    #[test]
    fn addresses_are_found_by_what_they_are() {
        is("to 192.168.001.7:80", "to <IP 地址>:80", 1);
        is("v10.0.0.1", "v10.0.0.1", 0);
        is("10.0.26100.1", "10.0.26100.1", 0);
        is("1.2.3", "1.2.3", 0);
        is("[fe80::1%12]", "[<IP 地址>%12]", 1);
        is("2001:DB8:0:0:0:0:0:1", "<IP 地址>", 1);
        is("::ffff:10.1.2.3", "<IP 地址>", 1);
        is("std::vector 12:30:05", "std::vector 12:30:05", 0);
    }

    #[test]
    fn what_a_name_is_replaced_by_is_not_looked_at_again() {
        let mut names = names();
        names.accounts = vec!["USERPROFILE".into(), "U".into()];
        let of = redacted(&outside("C:\\Users\\mia\\x\u{202e}"), &names);
        assert_eq!(of, (r"%USERPROFILE%\x[U+202E]".into(), 1));
    }

    #[test]
    fn what_is_kept_is_otherwise_as_it_came() {
        let units = |text: &str| text.encode_utf16().collect::<Vec<_>>();
        let of = |text: &[u16], is_cut| super::kept(&Outside::again(text, is_cut), &names());
        let mut text = units("a\u{202e}\u{1f600} mia ");
        text.push(0xd800);
        let mut kept = units("a\u{202e}\u{1f600} <账号名称> ");
        kept.push(0xd800);
        assert_eq!(of(&text, true), Outside::again(&kept, true));
        // Nothing to be replaced.
        let text = [0xdc00, u16::from(b'x')];
        assert_eq!(of(&text, false), Outside::again(&text, false));
        assert_eq!(of(&units("PC"), false).shown(), "<电脑名称>");
    }

    #[test]
    fn why_there_is_no_answer_is_a_sentence_after_it() {
        let answer = vec![
            Part::Own(words::UNSURE.text()),
            Part::State(State::Unavailable(Lack::Denied)),
        ];
        assert_eq!(cell(&answer, &names()).text, "无法确认，无法取得");
        let alone = vec![Part::State(State::Unavailable(Lack::Denied))];
        assert_eq!(cell(&alone, &names()).text, "无法取得");
    }

    #[test]
    fn a_row_has_as_many_values_as_titles_and_says_what_it_left_out() {
        let cells = vec![
            (Field::Name, vec![Part::Outside(outside("mia\t\n.exe"))]),
            (Field::Pid, vec![Part::Own("10.0.0.1".into())]),
            (Field::Account, vec![Part::Outside(outside("secret"))]),
            (
                Field::Moved,
                vec![Part::State(State::Unavailable(Lack::Denied))],
            ),
            (Field::Title, vec![Part::Outside(outside("secret"))]),
            (Field::Company, vec![Part::Outside(outside(""))]),
        ];
        let copied = row(cells, &names());
        assert_eq!(
            copied.text,
            "名称\t进程编号\t读写\t公司\r\n<账号名称>[U+0009][U+000A].exe\t10.0.0.1\t无法取得\t（空白）"
        );
        assert_eq!(copied.replaced, 1);
        assert_eq!(copied.left_out, [Field::Account, Field::Title]);
    }
}
