//! What this program has switched off, and how to tell that it is still so (SM-REQ-731 to 736). It is neither a setting nor
//! goes with them. On the disk: JSON, `{"format":1,"entries":[…]}`; what this version does not know is kept to the letter.
//!
//! An entry has the name of what it is about, and of its command, path and content nothing but a seal (SM-REQ-732).

use std::io::ErrorKind;

use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

use super::switch::{Saved, Switch, LONG};
use super::{digest, Key, Origin, What};
use crate::disk::{Content, Folder};
use crate::originals::{Failure, Originals};
use crate::settings::file::{raw, Members, Unreadable, FORMAT};

pub const FILE: &str = "startup.json";
/// Far more than there is for a thousand with long names.
const MOST: u64 = 16 << 20;

/// One that was switched off here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub key: Key,
    /// In milliseconds since 1970. Only to be shown.
    pub at: i64,
    /// What was written: as long as that is there, it was this program that switched it off.
    pub wrote: Saved,
    /// What was there before.
    pub before: Saved,
    salt: [u8; 16],
    seal: [u8; 32],
}

impl Entry {
    /// None when it cannot be told later whether it is the same.
    pub fn new(key: Key, at: i64, wrote: Saved, before: Saved, what: &What) -> Option<Entry> {
        let salt = digest::salt()?;
        Some(Entry {
            key,
            at,
            wrote,
            before,
            salt,
            seal: digest::seal(&salt, what)?,
        })
    }

    /// Whether what it starts is the same as when it was switched off. None when that is not known.
    pub fn is_same(&self, what: &What) -> Option<bool> {
        Some(digest::seal(&self.salt, what)? == self.seal)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Name {
    Text(String),
    /// One that is no text, such as with half of a character.
    Units(Vec<u16>),
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    source: String,
    name: Name,
    disabled: i64,
    wrote: String,
    /// None when nothing was saved.
    before: Option<String>,
    salt: String,
    seal: String,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex<const N: usize>(text: &str) -> Option<[u8; N]> {
    let digits = text.as_bytes();
    if digits.len() != N * 2 || !digits.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    let mut out = [0; N];
    for (n, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[n * 2..n * 2 + 2], 16).ok()?;
    }
    Some(out)
}

impl Written {
    fn of(entry: &Entry) -> Written {
        let text = |saved: &Saved| match saved {
            Saved::None => None,
            Saved::Value(_, bytes) => Some(hex(bytes)),
        };
        Written {
            source: entry.key.origin.key().into(),
            name: match String::from_utf16(&entry.key.name) {
                Ok(name) => Name::Text(name),
                Err(_) => Name::Units(entry.key.name.to_vec()),
            },
            disabled: entry.at,
            wrote: text(&entry.wrote).unwrap_or_default(),
            before: text(&entry.before),
            salt: hex(&entry.salt),
            seal: hex(&entry.seal),
        }
    }

    /// None when it is nothing this version writes.
    fn entry(self) -> Option<Entry> {
        let mut own = Origin::OWN.into_iter();
        let origin = own.find(|o| o.key() == self.source)?;
        let name = match self.name {
            Name::Text(name) => name.encode_utf16().collect(),
            Name::Units(units) => units,
        };
        let saved = |text: &str| Some(Saved::of(&unhex::<LONG>(text)?));
        let wrote = saved(&self.wrote)?;
        let before = match &self.before {
            Some(text) => saved(text)?,
            None => Saved::None,
        };
        // It is only ever something that was on which is switched off.
        let is_sound = wrote.switch() == Switch::Off && before.switch() == Switch::On;
        (is_sound && !name.is_empty()).then_some(Entry {
            key: Key::new(origin, &name),
            at: self.disabled,
            wrote,
            before,
            salt: unhex(&self.salt)?,
            seal: unhex(&self.seal)?,
        })
    }
}

#[derive(Clone, Debug)]
struct Line {
    raw: Box<RawValue>,
    of: Option<Entry>,
}

/// All of them.
#[derive(Clone, Debug, Default)]
pub struct Book {
    around: Members,
    lines: Vec<Line>,
}

impl PartialEq for Book {
    fn eq(&self, other: &Book) -> bool {
        self.bytes() == other.bytes()
    }
}

impl Book {
    fn read(bytes: &[u8]) -> Result<Book, Unreadable> {
        let mut around: Members = serde_json::from_slice(bytes).map_err(|_| Unreadable::Broken)?;
        around.check_format()?;
        let lines: Vec<Box<RawValue>> = around
            .get("entries")
            .and_then(|e| serde_json::from_str(e.get()).ok())
            .ok_or(Unreadable::Broken)?;
        around.remove("entries");
        let line = |raw: Box<RawValue>| {
            let of = serde_json::from_str::<Written>(raw.get()).ok();
            Line {
                of: of.and_then(Written::entry),
                raw,
            }
        };
        Ok(Book {
            around,
            lines: lines.into_iter().map(line).collect(),
        })
    }

    fn bytes(&self) -> Vec<u8> {
        let mut all = self.around.clone();
        if all.get("format").is_none() {
            all.set("format", raw(&FORMAT.to_string()));
        }
        let lines: Vec<&str> = self.lines.iter().map(|l| l.raw.get()).collect();
        all.set("entries", raw(&format!("[{}]", lines.join(",\n"))));
        let mut out = all.text();
        out.push('\n');
        out.into_bytes()
    }

    /// There is something in it that this version does not know (SM-EDGE-714).
    pub fn has_unknown(&self) -> bool {
        let is_known = |key: &str| key == "format";
        !self.around.keys().all(is_known) || self.lines.iter().any(|l| l.of.is_none())
    }

    pub fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.lines.iter().filter_map(|l| l.of.as_ref())
    }

    /// By the name as Windows compares two. With two of a name the last counts.
    pub fn find(&self, key: &Key) -> Option<&Entry> {
        let mut all = self.lines.iter().rev().filter_map(|l| l.of.as_ref());
        all.find(|e| e.key.is(key))
    }

    /// The one that says it was this program that switched it off, if it still says so (SM-REQ-733).
    pub fn by_us(&self, key: &Key, saved: &Saved) -> Option<&Entry> {
        self.find(key).filter(|e| e.wrote == *saved)
    }

    /// In the place of any other of its name.
    pub fn with(&self, entry: Entry) -> Book {
        let mut new = self.without(&entry.key);
        let written = serde_json::to_string(&Written::of(&entry)).expect("texts and a number");
        new.lines.push(Line {
            raw: raw(&written),
            of: Some(entry),
        });
        new
    }

    pub fn without(&self, key: &Key) -> Book {
        let mut new = self.clone();
        let is_it = |l: &Line| l.of.as_ref().is_some_and(|e| e.key.is(key));
        new.lines.retain(|l| !is_it(l));
        new
    }

    pub fn save(&self, folder: &Folder) -> Result<(), Failure> {
        let bytes = self.bytes();
        if bytes.len() as u64 > MOST {
            return Err(Failure::TooBig);
        }
        Ok(folder.write_for_good(FILE, &bytes)?)
    }
}

/// What there is of them.
#[derive(Clone, Debug, PartialEq)]
pub enum Records {
    Known(Book),
    /// They cannot be read for now.
    Busy,
    /// They are there, and nobody here can tell what they say. The name of the original that goes when the person begins
    /// anew, if one does.
    Broken(Unreadable, Option<String>),
}

impl Records {
    pub fn read(folder: &Folder) -> Records {
        let broken = |why| {
            let originals = originals(folder);
            let kept = originals.all().unwrap_or_default();
            Records::Broken(why, originals.will_drop(&kept, false))
        };
        match folder.read(FILE, MOST) {
            Ok(Content::Bytes(bytes)) => Book::read(&bytes).map_or_else(broken, Records::Known),
            Ok(Content::TooBig) => broken(Unreadable::Broken),
            Err(e) if e.kind() == ErrorKind::NotFound => Records::Known(Book::default()),
            Err(_) => Records::Busy,
        }
    }

    pub fn book(&self) -> Option<&Book> {
        match self {
            Records::Known(book) => Some(book),
            _ => None,
        }
    }
}

pub fn originals(folder: &Folder) -> Originals<'_> {
    Originals::new(folder, FILE, "startup-")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotBegun {
    /// What there was could not be kept, so it is still there.
    NotKept(Failure),
    NotSaved(Failure),
}

impl NotBegun {
    pub fn code(self) -> i32 {
        let (NotBegun::NotKept(failure) | NotBegun::NotSaved(failure)) = self;
        failure.code()
    }
}

/// Keeps what cannot be read elsewhere, and begins with nothing (SM-REQ-736). The path of what was kept, if there was
/// something: by now it may be readable, and then it stays.
pub fn begin_anew(folder: &Folder) -> Result<Option<String>, NotBegun> {
    match Records::read(folder) {
        Records::Known(_) => return Ok(None),
        Records::Busy => return Err(NotBegun::NotKept(Failure::InUse)),
        Records::Broken(..) => {}
    }
    let originals = originals(folder);
    let kept = originals.keep().map_err(NotBegun::NotKept)?;
    Book::default().save(folder).map_err(NotBegun::NotSaved)?;
    originals.drop_oldest();
    Ok(Some(format!(r"{}\{kept}", crate::originals::KEPT)))
}

#[cfg(test)]
pub mod tests {
    use super::super::switch::{off, ON};
    use super::*;
    use crate::disk::tests::Temp;
    use crate::originals::KEPT;

    pub fn key(name: &str) -> Key {
        Key::new(Origin::UserRun, &name.encode_utf16().collect::<Vec<_>>())
    }

    pub fn what(command: &str) -> What {
        What::Value(1, command.as_bytes().into())
    }

    pub fn entry(name: &str, at: u64) -> Entry {
        let (wrote, before) = (Saved::of(&off(at)), Saved::of(&ON));
        Entry::new(key(name), 5, wrote, before, &what("command")).unwrap()
    }

    fn known(folder: &Folder) -> Book {
        match Records::read(folder) {
            Records::Known(book) => book,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn what_is_saved_is_there_again_and_has_nothing_of_the_command() {
        let temp = Temp::new();
        let folder = Folder::new(&temp.0);
        assert_eq!(known(&folder), Book::default());
        let mut half = entry("x", 3);
        half.key = Key::new(Origin::UserFolder, &[0xd800, 0x61]);
        half.before = Saved::None;
        let book = Book::default()
            .with(entry("\u{540d}\u{202e}\u{5b57}\0", 1))
            .with(half.clone())
            .with(entry("gone", 2));
        book.without(&key("gone")).save(&folder).unwrap();
        let again = known(&folder);
        assert_eq!(again.entries().count(), 2);
        assert_eq!(again.find(&half.key), Some(&half));
        assert!(!again.has_unknown());
        let one = again.find(&key("\u{540d}\u{202e}\u{5b57}\0")).unwrap();
        assert_eq!(one.is_same(&what("command")), Some(true));
        assert_eq!(one.is_same(&what("other")), Some(false));
        assert_eq!(again.by_us(&one.key, &one.wrote), Some(one));
        assert_eq!(again.by_us(&one.key, &Saved::of(&off(9))), None);
        let text = std::fs::read_to_string(temp.0.join(FILE)).unwrap();
        assert!(!text.contains("command"), "{text}");
    }

    #[test]
    fn what_a_later_version_wrote_is_kept_to_the_letter() {
        let temp = Temp::new();
        let folder = Folder::new(&temp.0);
        Book::default().with(entry("own", 1)).save(&folder).unwrap();
        let text = std::fs::read_to_string(temp.0.join(FILE)).unwrap();
        let strange = r#"{"source":"machine-run" , "name":"X","more":[1.50]}"#;
        let later = text.replace(
            "\"entries\":[",
            &format!("\"new\":1e999,\"entries\":[{strange},"),
        );
        std::fs::write(temp.0.join(FILE), later).unwrap();
        let book = known(&folder);
        assert!(book.has_unknown());
        assert!(book.find(&key("own")).is_some());
        book.without(&key("own"))
            .with(entry("b", 2))
            .save(&folder)
            .unwrap();
        let text = std::fs::read_to_string(temp.0.join(FILE)).unwrap();
        assert!(text.contains(strange) && text.contains("1e999"), "{text}");
        assert_eq!(known(&folder).entries().count(), 1);
    }

    #[test]
    fn what_cannot_be_an_entry_is_none() {
        let sound = serde_json::to_string(&Written::of(&entry("a", 1))).unwrap();
        let of = |text: &str| serde_json::from_str::<Written>(text).ok()?.entry();
        assert!(of(&sound).is_some());
        for (from, to) in [
            ("user-run", "machine-run"),
            ("\"a\"", "\"\""),
            ("03000000", "02000000"),
            ("\"before\":\"02", "\"before\":\"03"),
            ("\"before\":\"02", "\"before\":\""),
            ("\"disabled\":5", "\"disabled\":\"5\""),
        ] {
            assert!(sound.contains(from), "{from}");
            assert_eq!(of(&sound.replace(from, to)), None, "{from}");
        }
    }

    #[test]
    fn what_cannot_be_read_is_kept_before_anything_is_begun() {
        let temp = Temp::new();
        let folder = Folder::new(&temp.0);
        let write = |text: &str| std::fs::write(temp.0.join(FILE), text).unwrap();
        write(r#"{"format":2}"#);
        let newer = Records::Broken(Unreadable::Newer, None);
        assert_eq!(Records::read(&folder), newer);
        for n in 1..=4 {
            let half = format!(r#"{{"format":1,"entries":[{n}"#);
            write(&half);
            let Records::Broken(Unreadable::Broken, will_drop) = Records::read(&folder) else {
                panic!()
            };
            let oldest = (n == 4).then(|| "startup-000001.json".to_owned());
            assert_eq!(will_drop, oldest);
            let kept = begin_anew(&folder).unwrap().unwrap();
            assert_eq!(kept, format!(r"{KEPT}\startup-{n:06}.json"));
            assert_eq!(std::fs::read_to_string(temp.0.join(kept)).unwrap(), half);
            assert_eq!(known(&folder), Book::default());
        }
        assert_eq!(originals(&folder).all().unwrap().len(), 3);
        assert_eq!(begin_anew(&folder), Ok(None));

        // It cannot be kept: then nothing is begun, and it is all still there.
        write("broken");
        let full = Folder::with_fault(&temp.0, |step, name| {
            let is_it = step == crate::disk::Step::Write && name.starts_with("startup-");
            is_it.then(|| std::io::Error::from_raw_os_error(112))
        });
        assert_eq!(begin_anew(&full), Err(NotBegun::NotKept(Failure::Full)));
        assert_eq!(std::fs::read(temp.0.join(FILE)).unwrap(), b"broken");
    }
}
