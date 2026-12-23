//! What the host keeps for this plug-in between two openings: the keys, the sign-in, the settings, and the last pictures
//! with a small JPEG of each (the pictures themselves are files in the Downloads folder). The host encrypts it for the
//! person's Windows account.
//!
//! The record is one JSON object after its length (four bytes, little-endian), then the small JPEGs one after another
//! in the entries' order, each as long as its entry says.

use ft_plugin_guest::core::protocol::MAX_RECORD;
use serde::{Deserialize, Serialize};

use crate::api::{Lane, Settings, ACCOUNT_MODEL};
use crate::chatgpt::Session;
use crate::picture::Origin;

pub const MAX_ENTRIES: usize = 50;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Record {
    pub lane: Lane,
    pub session: Option<Session>,
    pub key: String,
    pub gemini_key: String,
    pub settings: Settings,
    /// Newest first.
    pub entries: Vec<Entry>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub origin: Origin,
    /// The name the host gave the file, once it is written.
    pub file: Option<String>,
    pub thumb: Option<Vec<u8>>,
}

#[derive(Serialize, Deserialize)]
struct Head {
    v: u32,
    /// Left out by the versions that knew no other way than the key.
    #[serde(default = "key_lane")]
    lane: Lane,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    session: Option<Session>,
    key: String,
    model: String,
    size: String,
    quality: String,
    /// These four from version 2 on; before, the subscription had the key's quality.
    #[serde(default)]
    account_quality: Option<String>,
    #[serde(default)]
    gemini_key: String,
    #[serde(default)]
    gemini_model: String,
    #[serde(default)]
    resolution: String,
    entries: Vec<HeadEntry>,
}

/// Version 1 knew OpenAI alone. It leaves a record of version 2 as it is, so going back to it loses no key.
const VERSION: u32 = 2;

fn key_lane() -> Lane {
    Lane::Key
}

#[derive(Serialize, Deserialize)]
struct HeadEntry {
    #[serde(flatten)]
    origin: Origin,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    file: Option<String>,
    thumb: usize,
}

impl Record {
    /// The bytes the host keeps; the oldest entries are left out when they would not fit.
    pub fn encode(&self) -> Vec<u8> {
        let mut entries = &self.entries[..self.entries.len().min(MAX_ENTRIES)];
        loop {
            let bytes = self.encode_with(entries);
            if bytes.len() <= MAX_RECORD || entries.is_empty() {
                return bytes;
            }
            entries = &entries[..entries.len() - 1];
        }
    }

    fn encode_with(&self, entries: &[Entry]) -> Vec<u8> {
        let head = Head {
            v: VERSION,
            lane: self.lane,
            session: self.session.clone(),
            key: self.key.clone(),
            model: self.settings.model.clone(),
            size: self.settings.shape.clone(),
            quality: self.settings.quality.clone(),
            account_quality: Some(self.settings.account_quality.clone()),
            gemini_key: self.gemini_key.clone(),
            gemini_model: self.settings.gemini_model.clone(),
            resolution: self.settings.resolution.clone(),
            entries: entries
                .iter()
                .map(|e| HeadEntry {
                    origin: e.origin.clone(),
                    file: e.file.clone(),
                    thumb: e.thumb.as_ref().map_or(0, Vec::len),
                })
                .collect(),
        };
        let json = serde_json::to_vec(&head).unwrap_or_default();
        let mut out = (json.len() as u32).to_le_bytes().to_vec();
        out.extend_from_slice(&json);
        for thumb in entries.iter().filter_map(|e| e.thumb.as_ref()) {
            out.extend_from_slice(thumb);
        }
        out
    }

    /// None for bytes [`Record::encode`] did not write.
    pub fn decode(bytes: &[u8]) -> Option<Record> {
        let (length, rest) = bytes.split_first_chunk::<4>()?;
        let (json, mut thumbs) = rest.split_at_checked(u32::from_le_bytes(*length) as usize)?;
        let head: Head = serde_json::from_slice(json).ok()?;
        if !(1..=VERSION).contains(&head.v) || head.entries.len() > MAX_ENTRIES {
            return None;
        }
        let mut entries = Vec::with_capacity(head.entries.len());
        for e in head.entries {
            let (thumb, after) = thumbs.split_at_checked(e.thumb)?;
            thumbs = after;
            entries.push(Entry {
                origin: e.origin,
                file: e.file,
                thumb: (!thumb.is_empty()).then(|| thumb.to_vec()),
            });
        }
        // What is no longer offered, and what version 1 did not have, is as at the beginning.
        let mut settings = Settings::default();
        settings.take(&head.model, &head.size, &head.quality);
        let account = head.account_quality.as_ref().unwrap_or(&head.quality);
        settings.take(ACCOUNT_MODEL, "", account);
        settings.take(&head.gemini_model, "", &head.resolution);
        thumbs.is_empty().then_some(Record {
            lane: head.lane,
            session: head.session,
            key: head.key,
            gemini_key: head.gemini_key,
            settings,
            entries,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(i: usize, thumb: usize) -> Entry {
        let origin = Origin {
            prompt: format!("猫 {i}"),
            model: "m".into(),
            size: "auto".into(),
            quality: "low".into(),
            created: Some(i as u64),
        };
        Entry {
            origin,
            file: i.is_multiple_of(2).then(|| format!("{i}.png")),
            thumb: (thumb > 0).then(|| vec![i as u8; thumb]),
        }
    }

    fn record(entries: Vec<Entry>) -> Record {
        Record {
            lane: Lane::Key,
            session: Some(Session {
                access: "a".into(),
                refresh: "r".into(),
                account: "acc".into(),
                plan: None,
            }),
            key: "sk-x".into(),
            gemini_key: "AIza-x".into(),
            settings: Settings {
                shape: "21:9".into(),
                quality: "low".into(),
                account_quality: "high".into(),
                resolution: "2K".into(),
                ..Settings::default()
            },
            entries,
        }
    }

    #[test]
    fn a_record_round_trips() {
        for r in [
            Record::default(),
            record(vec![]),
            record((0..MAX_ENTRIES).map(|i| entry(i, i * 10)).collect()),
        ] {
            assert_eq!(Record::decode(&r.encode()), Some(r));
        }
    }

    #[test]
    fn a_record_from_before_the_subscription_and_gemini_is_read() {
        let json = br#"{"v":1,"key":"sk-x","model":"gone","size":"1024x1536","quality":"low","count":4,"entries":[]}"#;
        let bytes = [&(json.len() as u32).to_le_bytes()[..], json].concat();
        let expected = Record {
            session: None,
            gemini_key: String::new(),
            settings: Settings {
                shape: "2:3".into(),
                quality: "low".into(),
                account_quality: "low".into(),
                ..Settings::default()
            },
            ..record(vec![])
        };
        assert_eq!(Record::decode(&bytes), Some(expected));
    }

    #[test]
    fn a_damaged_record_is_none() {
        let good = record(vec![entry(1, 5), entry(2, 0)]).encode();
        for cut in 0..good.len() {
            assert_eq!(Record::decode(&good[..cut]), None);
        }
        assert_eq!(Record::decode(&[good.clone(), vec![0]].concat()), None);
        assert_eq!(Record::decode(&[0xff; 64]), None);
        let newer = [
            &good[..4],
            &String::from_utf8_lossy(&good[4..])
                .replacen("\"v\":2", "\"v\":3", 1)
                .into_bytes(),
        ]
        .concat();
        assert_eq!(Record::decode(&newer), None);
    }

    #[test]
    fn the_oldest_entries_go_when_the_record_is_full() {
        let r = record((0..12).map(|i| entry(i, 1 << 20)).collect());
        let bytes = r.encode();
        assert!(bytes.len() <= MAX_RECORD);
        assert_eq!(Record::decode(&bytes).unwrap().entries, r.entries[..7]);
        let many = record((0..MAX_ENTRIES + 5).map(|i| entry(i, 1)).collect());
        assert_eq!(
            Record::decode(&many.encode()).unwrap().entries.len(),
            MAX_ENTRIES
        );
    }
}
