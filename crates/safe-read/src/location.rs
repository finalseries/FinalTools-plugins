//! Where a file is, taken apart: a path is given to Windows only as this writes it, with `\\?\` in front. Written so, it may
//! be longer than 260 characters whatever the computer's settings, and it names this file alone: Windows drops no space or
//! dot at its end and takes no `CON` in it for the console.

use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::{OsStrExt, OsStringExt};

/// The longest path Windows takes, in UTF-16 units with the NUL at its end.
pub(crate) const MAX_PATH: usize = 32_767;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Root {
    /// `C:`, by its letter in upper case.
    Drive(char),
    /// `Volume{…}`: a volume without a letter.
    Volume(String),
    Share {
        server: String,
        share: String,
    },
}

/// A folder or file under a root, by the names on the way to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Location {
    pub root: Root,
    names: Vec<OsString>,
}

impl Location {
    /// From a path as File Explorer or a link writes it. None for one that is not whole, that names no file on a disk or a
    /// share (a device, a pipe), or with a name in it that no file has.
    pub fn parse(path: &OsStr) -> Option<Location> {
        let wide: Vec<u16> = path.encode_wide().collect();
        let (nt, ask) = (starts(&wide, r"\??\"), starts(&wide, r"\\?\"));
        let (root, rest) = if nt || ask {
            let rest = &wide[4..];
            if starts_unc(rest) {
                share(&rest[4..])?
            } else {
                drive(rest).or_else(|| volume(rest))?
            }
        } else if starts(&wide, r"\\") {
            share(&wide[2..])?
        } else {
            drive(&wide)?
        };
        let mut place = Location {
            root,
            names: Vec::new(),
        };
        let rest = rest.strip_suffix(&[SLASH]).unwrap_or(rest);
        if !rest.is_empty() {
            for name in rest.split(|&c| c == SLASH) {
                place.names.push(plain(name)?);
            }
        }
        (place.wide().len() < MAX_PATH).then_some(place)
    }

    /// Where the target of a link leads that is written from the folder it is in: `..\a`, or `\a` for the root's.
    pub fn from_here(&self, target: &OsStr) -> Option<Location> {
        let wide: Vec<u16> = target.encode_wide().collect();
        let mut to = self.clone();
        let rest = match wide.strip_prefix(&[SLASH]) {
            Some(rest) => {
                to.names.clear();
                rest
            }
            None => &wide[..],
        };
        for name in rest.split(|&c| c == SLASH) {
            match name {
                [] | [DOT] => {}
                [DOT, DOT] => {
                    to.names.pop();
                }
                name => to.names.push(plain(name)?),
            }
        }
        (to.wide().len() < MAX_PATH).then_some(to)
    }

    pub fn is_share(&self) -> bool {
        matches!(self.root, Root::Share { .. })
    }

    pub fn name(&self) -> Option<&OsStr> {
        self.names.last().map(OsString::as_os_str)
    }

    pub fn names(&self) -> &[OsString] {
        &self.names
    }

    /// The one with the first `count` names.
    pub fn first(&self, count: usize) -> Location {
        Location {
            root: self.root.clone(),
            names: self.names[..count].to_vec(),
        }
    }

    pub fn folder(&self) -> Location {
        self.first(self.names.len().saturating_sub(1))
    }

    /// With these names after its own.
    pub fn with(mut self, names: &[OsString]) -> Location {
        self.names.extend_from_slice(names);
        self
    }

    /// As Windows is given it.
    pub fn path(&self) -> OsString {
        OsString::from_wide(&self.wide())
    }

    /// The names alone, as a path from the root.
    pub fn from_root(&self) -> OsString {
        self.names.join(OsStr::new("\\"))
    }

    fn wide(&self) -> Vec<u16> {
        let root = match &self.root {
            Root::Drive(letter) => format!(r"\\?\{letter}:"),
            Root::Volume(name) => format!(r"\\?\{name}"),
            Root::Share { server, share } => format!(r"\\?\UNC\{server}\{share}"),
        };
        let mut wide: Vec<u16> = root.encode_utf16().collect();
        for name in &self.names {
            wide.push(SLASH);
            wide.extend(name.encode_wide());
        }
        if self.names.is_empty() {
            wide.push(SLASH);
        }
        wide
    }

    /// As the person knows it, and what would mislead in it made visible.
    pub fn shown(&self) -> String {
        let path = self.path();
        let path = path.to_string_lossy();
        let path = match path.strip_prefix(r"\\?\UNC\") {
            Some(share) => format!(r"\\{share}"),
            None => path.trim_start_matches(r"\\?\").to_string(),
        };
        visible(&path)
    }

    pub fn extension(&self) -> Option<String> {
        extension(self.name()?)
    }
}

const SLASH: u16 = b'\\' as u16;
const DOT: u16 = b'.' as u16;

fn starts(wide: &[u16], with: &str) -> bool {
    wide.len() >= with.len() && with.encode_utf16().eq(wide[..with.len()].iter().copied())
}

/// In units, for what stands there may be half of a character.
fn starts_unc(wide: &[u16]) -> bool {
    let is = |(&unit, byte): (&u16, &u8)| {
        u8::try_from(unit).is_ok_and(|unit| unit.eq_ignore_ascii_case(byte))
    };
    wide.len() >= 4 && wide.iter().zip(br"UNC\").all(is)
}

/// What comes before the next `\`, and after it.
fn cut(wide: &[u16]) -> (&[u16], &[u16]) {
    match wide.iter().position(|&c| c == SLASH) {
        Some(at) => (&wide[..at], &wide[at + 1..]),
        None => (wide, &[]),
    }
}

fn drive(wide: &[u16]) -> Option<(Root, &[u16])> {
    let (&[letter, colon], rest) = cut(wide) else {
        return None;
    };
    let letter = char::from_u32(letter.into()).filter(char::is_ascii_alphabetic)?;
    // `C:name` is a file of the folder that program happens to be in.
    let whole = wide.len() > 2 && colon == u16::from(b':');
    whole.then(|| (Root::Drive(letter.to_ascii_uppercase()), rest))
}

fn volume(wide: &[u16]) -> Option<(Root, &[u16])> {
    let (name, rest) = cut(wide);
    let name = String::from_utf16(name).ok()?;
    let id = name.strip_prefix("Volume{")?.strip_suffix('}')?;
    let is_id = !id.is_empty() && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-');
    is_id.then_some((Root::Volume(name), rest))
}

fn share(wide: &[u16]) -> Option<(Root, &[u16])> {
    let (server, rest) = cut(wide);
    let (share, rest) = cut(rest);
    let (server, share) = (
        plain(server)?.into_string().ok()?,
        plain(share)?.into_string().ok()?,
    );
    // What a server has under these is no file: a program at the other end answers.
    let pipe = ["pipe", "mailslot", "ipc$"]
        .iter()
        .any(|p| share.eq_ignore_ascii_case(p));
    (!pipe).then_some((Root::Share { server, share }, rest))
}

/// A name a file can have. What Windows forbids in one means something else to it: `*` and `<` any file, `:` a hidden
/// stream of one.
fn plain(name: &[u16]) -> Option<OsString> {
    let forbidden =
        |&c: &u16| c < 0x20 || u8::try_from(c).is_ok_and(|c| br#"/:*?"<>|"#.contains(&c));
    let whole = !name.is_empty() && name != [DOT] && name != [DOT, DOT];
    (whole && !name.iter().any(forbidden)).then(|| OsString::from_wide(name))
}

/// `name` where it is a file's own, as whoever wrote it meant it: Windows takes others for a device, such as `CON` and
/// `nul.txt`, or for the file whose name is the same without what is at the end.
pub(crate) fn own_name(name: &str) -> Option<OsString> {
    const DEVICES: [&str; 6] = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"];
    let stem = name.split('.').next()?.trim_end_matches(' ');
    let is = |device: &str| stem.eq_ignore_ascii_case(device);
    let is_port = |port: &str| {
        let number = stem.get(..3).filter(|s| s.eq_ignore_ascii_case(port));
        let number = number.and_then(|_| stem.get(3..));
        number.is_some_and(|n| {
            let mut n = n.chars();
            matches!(
                (n.next(), n.next()),
                (Some('0'..='9' | '¹' | '²' | '³'), None)
            )
        })
    };
    let is_device = DEVICES.into_iter().any(is) || is_port("COM") || is_port("LPT");
    if is_device || name.ends_with(['.', ' ']) || name.contains('\\') {
        return None;
    }
    plain(&name.encode_utf16().collect::<Vec<_>>())
}

/// What is after the last dot of a name, in lower case. None for `name`, `name.` and `.name`.
pub fn extension(name: &OsStr) -> Option<String> {
    let name = name.to_string_lossy();
    let (stem, extension) = name.rsplit_once('.')?;
    (!stem.is_empty() && !extension.is_empty()).then(|| extension.to_lowercase())
}

/// `name` with the characters nobody sees, and those that turn the text around, written as their numbers: what looks like
/// `gpj.exe` read backwards shows for what it is.
pub fn visible(name: &str) -> String {
    let mut shown = String::with_capacity(name.len());
    for c in name.chars() {
        if is_hidden(c) {
            shown.push_str(&format!("[U+{:04X}]", u32::from(c)));
        } else {
            shown.push(c);
        }
    }
    shown
}

/// Control characters, marks of direction, and characters without a width or a look of their own.
fn is_hidden(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{AD}' | '\u{61C}' | '\u{115F}' | '\u{1160}' | '\u{17B4}' | '\u{17B5}'
            | '\u{180B}'..='\u{180F}' | '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}' | '\u{3164}' | '\u{FEFF}' | '\u{FFA0}' | '\u{FFF0}'..='\u{FFFB}'
            | '\u{1D173}'..='\u{1D17A}' | '\u{E0000}'..='\u{E0FFF}')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(path: &str) -> Option<String> {
        let place = Location::parse(OsStr::new(path))?;
        Some(place.path().into_string().unwrap())
    }

    #[test]
    fn every_way_to_write_a_file_becomes_the_one() {
        for (path, whole) in [
            (r"C:\a\b.txt", r"\\?\C:\a\b.txt"),
            (r"c:\", r"\\?\C:\"),
            (r"\\?\C:\a \b.", r"\\?\C:\a \b."),
            // The first name begins with a character of two units, of which four from there on hold one.
            (r"\\?\C:\😀.png", r"\\?\C:\😀.png"),
            (r"\??\C:\CON", r"\\?\C:\CON"),
            (r"\\server\share\a", r"\\?\UNC\server\share\a"),
            (r"\\server\share", r"\\?\UNC\server\share\"),
            (r"\\?\unc\server\share\a\", r"\\?\UNC\server\share\a"),
            (r"\??\UNC\server\share\a", r"\\?\UNC\server\share\a"),
            (r"\\?\Volume{1b3b-02}\a", r"\\?\Volume{1b3b-02}\a"),
        ] {
            assert_eq!(at(path).as_deref(), Some(whole), "{path}");
        }
    }

    #[test]
    fn what_names_no_file_is_refused() {
        for path in [
            "",
            "a.txt",
            r"\a.txt",
            "C:",
            "C:a.txt",
            r"CC:\a",
            r"\\.\C:\a",
            r"\\.\PhysicalDrive0",
            r"\\?\GLOBALROOT\Device\Null",
            r"\\?\pipe\x",
            r"\\server\pipe\x",
            r"\\server\PIPE\x",
            r"\\server\IPC$\x",
            r"\\server",
            r"\\?\Volume{..}\a",
            r"C:\a.txt:hidden",
            r"C:\a*.txt",
            r"C:\a?.txt",
            r"C:\a<.txt",
            r"C:/a.txt",
            r"C:\a/b",
            r"C:\a\\b",
            r"C:\a\..\b",
            r"C:\a\.\b",
            "C:\\a\0b",
        ] {
            assert_eq!(at(path), None, "{path}");
        }
        let long = |n: usize| format!(r"C:\{}", "a\\".repeat(n));
        assert!(at(&long(16_000)).is_some());
        assert!(at(&long(17_000)).is_none());
    }

    #[test]
    fn a_link_leads_from_the_folder_it_is_in() {
        let here = Location::parse(OsStr::new(r"C:\a\b")).unwrap();
        let to = |target: &str| here.from_here(OsStr::new(target)).map(|to| to.shown());
        assert_eq!(to("c.txt").as_deref(), Some(r"C:\a\b\c.txt"));
        assert_eq!(to(r"..\.\c.txt").as_deref(), Some(r"C:\a\c.txt"));
        assert_eq!(to(r"..\..\..\c.txt").as_deref(), Some(r"C:\c.txt"));
        assert_eq!(to(r"\c.txt").as_deref(), Some(r"C:\c.txt"));
        assert_eq!(to("c:hidden"), None);
    }

    #[test]
    fn a_name_that_windows_takes_for_something_else_is_nobodys_own() {
        for name in [
            "a.png",
            "CONsole",
            "com10.png",
            "COM.png",
            "a.con",
            ".png",
            " a",
            "a b.png",
            "圖.png",
            "comé",
            "%2e%2e",
        ] {
            assert_eq!(own_name(name).as_deref(), Some(OsStr::new(name)));
        }
        for name in [
            "",
            ".",
            "..",
            "...",
            "a.png.",
            "a.png ",
            "CON",
            "con.png",
            "Nul.tar.gz",
            "aux .png",
            "PRN",
            "com1",
            "COM0.png",
            "LPT9.png",
            "lpt¹.png",
            "conin$",
            "CONOUT$.png",
            "a.png:x",
            "a:",
            "a/b",
            r"a\b",
            "a?.png",
            "*",
            "a\0b",
        ] {
            assert_eq!(own_name(name), None, "{name:?}");
        }
    }

    #[test]
    fn an_extension_is_what_windows_goes_by() {
        for (name, ext) in [
            ("a.TXT", Some("txt")),
            ("a.tar.gz", Some("gz")),
            ("a.txt ", Some("txt ")),
            ("a", None),
            ("a.", None),
            (".gitignore", None),
        ] {
            assert_eq!(extension(OsStr::new(name)).as_deref(), ext, "{name}");
        }
    }

    #[test]
    fn a_name_shows_what_it_hides() {
        assert_eq!(visible("報告 2026.pdf"), "報告 2026.pdf");
        assert_eq!(visible("a\u{202E}gpj.exe"), "a[U+202E]gpj.exe");
        assert_eq!(visible("a.txt\u{200B}\u{7F}"), "a.txt[U+200B][U+007F]");
        assert_eq!(visible("\u{E0041}"), "[U+E0041]");
    }
}
