//! The form of the settings on the disk: JSON, `{"format":1,"saved":<milliseconds>,"items":{<key>:<value>}}`. What this
//! version does not know, and a value it cannot use, is kept to the letter (SM-REQ-217, SM-EDGE-202).

use std::fmt;

use serde::de::{MapAccess, Visitor};
use serde::{Deserialize, Deserializer};
use serde_json::value::RawValue;
use serde_json::Value;

use super::{Changes, Item, Values};

pub const FORMAT: u64 = 1;
/// SM-EDGE-204.
pub const MOST: u64 = 1 << 20;

/// An object's members in their order.
#[derive(Clone, Default)]
pub(crate) struct Members(Vec<(String, Box<RawValue>)>);

impl<'de> Deserialize<'de> for Members {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Members, D::Error> {
        struct All;
        impl<'de> Visitor<'de> for All {
            type Value = Members;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("an object")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Members, A::Error> {
                let mut all = Vec::new();
                while let Some(member) = map.next_entry()? {
                    all.push(member);
                }
                Ok(Members(all))
            }
        }
        from.deserialize_map(All)
    }
}

impl fmt::Debug for Members {
    // Its content is not for a log.
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "Members({})", self.0.len())
    }
}

impl Members {
    pub fn get(&self, key: &str) -> Option<&RawValue> {
        // With two of a name the last counts, as everywhere.
        self.0.iter().rev().find(|m| m.0 == key).map(|m| &*m.1)
    }

    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(|m| &*m.0)
    }

    pub fn remove(&mut self, key: &str) {
        self.0.retain(|m| m.0 != key);
    }

    /// Whether this version can read what is around it.
    pub fn check_format(&self) -> Result<(), Unreadable> {
        let format = self.get("format");
        match format.and_then(|f| f.get().parse::<u64>().ok()) {
            Some(FORMAT) => Ok(()),
            Some(later) if later > FORMAT => Err(Unreadable::Newer),
            _ => Err(Unreadable::Broken),
        }
    }

    pub fn text(&self) -> String {
        let mut out = String::new();
        self.write(&mut out);
        out
    }

    pub fn set(&mut self, key: &str, value: Box<RawValue>) {
        let at = self.0.iter().position(|m| m.0 == key);
        self.0.retain(|m| m.0 != key);
        let at = at.unwrap_or(self.0.len()).min(self.0.len());
        self.0.insert(at, (key.into(), value));
    }

    fn write(&self, out: &mut String) {
        out.push('{');
        for (n, (key, value)) in self.0.iter().enumerate() {
            if n > 0 {
                out.push(',');
            }
            out.push_str(&Value::from(key.as_str()).to_string());
            out.push(':');
            out.push_str(value.get());
        }
        out.push('}');
    }
}

pub(crate) fn raw(json: &str) -> Box<RawValue> {
    serde_json::from_str(json).expect("the program's own JSON")
}

/// Settings that could be read.
#[derive(Clone)]
pub struct Document {
    /// Everything but the items.
    around: Members,
    items: Members,
}

impl fmt::Debug for Document {
    // Its content is not for a log.
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "Document({} items)", self.items.0.len())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unreadable {
    Broken,
    /// It says itself that a later version wrote it.
    Newer,
}

impl Document {
    /// One without any item: every setting has its default.
    pub fn empty() -> Document {
        let mut around = Members::default();
        around.set("format", raw(&FORMAT.to_string()));
        Document {
            around,
            items: Members::default(),
        }
    }

    pub fn read(bytes: &[u8]) -> Result<Document, Unreadable> {
        let mut around: Members = serde_json::from_slice(bytes).map_err(|_| Unreadable::Broken)?;
        around.check_format()?;
        let items = around
            .get("items")
            .and_then(|i| serde_json::from_str(i.get()).ok())
            .ok_or(Unreadable::Broken)?;
        around.remove("items");
        Ok(Document { around, items })
    }

    /// When it was saved, in milliseconds since 1970 by the clock of then. For the person to read: nothing depends on it.
    pub fn saved(&self) -> Option<i64> {
        self.around.get("saved")?.get().parse().ok()
    }

    /// Each item's choice, and which of them are the default for want of a value that can be used.
    pub fn values(&self, items: &[Item]) -> (Values, Vec<usize>) {
        let mut invalid = Vec::new();
        let value = |(n, item): (usize, &Item)| {
            let Some(raw) = self.items.get(item.key) else {
                return item.default;
            };
            let parse = |s| serde_json::from_str::<Value>(s).ok();
            let value = parse(raw.get());
            let choice = item
                .choices
                .iter()
                .position(|c| value.is_some() && parse(c.raw) == value);
            choice.unwrap_or_else(|| {
                invalid.push(n);
                item.default
            })
        };
        let values = items.iter().enumerate().map(value).collect();
        (values, invalid)
    }

    /// Those of `items` that nothing was ever said of.
    pub fn absent(&self, items: &[Item]) -> Vec<usize> {
        let is_absent = |n: &usize| self.items.get(items[*n].key).is_none();
        (0..items.len()).filter(is_absent).collect()
    }

    /// This one with `changes`, saved `now`. All else stays as it is.
    pub fn with(&self, items: &[Item], changes: &Changes, now: i64) -> Document {
        let mut new = self.clone();
        for (item, choice) in changes {
            let item = &items[*item];
            new.items.set(item.key, raw(item.choices[*choice].raw));
        }
        new.around.set("saved", raw(&now.to_string()));
        new
    }

    pub fn bytes(&self) -> Vec<u8> {
        let mut all = self.around.clone();
        all.set("items", raw(&self.items.text()));
        let mut out = all.text();
        out.push('\n');
        out.into_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::super::{defaults, APPEARANCE, INTERVAL, ITEMS};
    use super::*;

    fn read(text: &str) -> Result<Document, Unreadable> {
        Document::read(text.as_bytes())
    }

    #[test]
    fn what_is_written_is_read_again() {
        let changes = Changes::from([(APPEARANCE, 2), (INTERVAL, 1)]);
        let new = Document::empty().with(&ITEMS, &changes, -5);
        let again = Document::read(&new.bytes()).unwrap();
        assert_eq!(again.values(&ITEMS[..2]), (vec![2, 1], vec![]));
        assert_eq!(again.saved(), Some(-5));
        assert_eq!(again.bytes(), new.bytes());
        let text = String::from_utf8(new.bytes()).unwrap();
        let expected =
            "{\"format\":1,\"saved\":-5,\"items\":{\"appearance\":\"dark\",\"interval\":2}}\n";
        assert_eq!(text, expected);
    }

    #[test]
    fn unknown_and_unusable_things_are_kept_to_the_letter() {
        let text = r#"{ "format": 1, "later": [1.50, 1e999], "items": {"new thing": {"a" : 1.0}, "interval": "never", "appearance":"light"} }"#;
        let old = read(text).unwrap();
        assert_eq!(old.values(&ITEMS[..2]), (vec![1, 0], vec![INTERVAL]));
        let new = old.with(&ITEMS, &Changes::from([(APPEARANCE, 0)]), 9);
        let out = String::from_utf8(new.bytes()).unwrap();
        for kept in [
            r#""later":[1.50, 1e999]"#,
            r#""new thing":{"a" : 1.0}"#,
            r#""interval":"never""#,
        ] {
            assert!(out.contains(kept), "{out}");
        }
        assert_eq!(new.values(&ITEMS[..2]), (vec![0, 0], vec![INTERVAL]));
        let mended = new.with(&ITEMS, &Changes::from([(INTERVAL, 0)]), 9);
        assert_eq!(mended.values(&ITEMS[..2]), (vec![0, 0], vec![]));
    }

    #[test]
    fn a_missing_item_is_its_default_and_no_mistake() {
        let document = read(r#"{"format":1,"items":{}}"#).unwrap();
        assert_eq!(document.values(&ITEMS), (defaults(&ITEMS), vec![]));
        assert_eq!(document.saved(), None);
    }

    #[test]
    fn anything_else_is_told_apart_from_a_later_version() {
        let whole = String::from_utf8(
            Document::empty()
                .with(&ITEMS, &Changes::from([(0, 1)]), 1)
                .bytes(),
        )
        .unwrap();
        let half = &whole[..whole.len() / 2];
        let deep = "[".repeat(100_000);
        let zeros = "\0".repeat(100);
        for text in [
            "",
            half,
            &zeros,
            &deep,
            "null",
            "[]",
            "{}",
            r#"{"format":0,"items":{}}"#,
            r#"{"format":1}"#,
            r#"{"format":1,"items":[]}"#,
            r#"{"format":"1","items":{}}"#,
            r#"{"format":1,"items":{}} x"#,
        ] {
            assert_eq!(read(text).unwrap_err(), Unreadable::Broken, "{:.40}", text);
        }
        assert_eq!(
            Document::read(&[0xff, 0xfe, 0]).unwrap_err(),
            Unreadable::Broken
        );
        assert_eq!(
            read(r#"{"format":2,"what":"ever"}"#).unwrap_err(),
            Unreadable::Newer
        );
    }

    #[test]
    fn of_two_with_one_name_the_last_counts_and_one_is_left() {
        let old = read(r#"{"format":1,"items":{"interval":2,"interval":5}}"#).unwrap();
        assert_eq!(old.values(&ITEMS).0[INTERVAL], 2);
        let new = old.with(&ITEMS, &Changes::from([(INTERVAL, 1)]), 1);
        assert_eq!(
            String::from_utf8(new.bytes())
                .unwrap()
                .matches("interval")
                .count(),
            1
        );
    }
}
