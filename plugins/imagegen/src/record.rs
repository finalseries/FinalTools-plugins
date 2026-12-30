//! What the host keeps for this plug-in between two openings: the keys, the sign-in, the settings, and the last pictures
//! with a small JPEG of each (the pictures themselves are files in the Downloads folder). The host encrypts it for the
//! person's Windows account.
//!
//! The record is one JSON object after its length (four bytes, little-endian), then the small JPEGs one after another
//! in the entries' order, each as long as its entry says.

use std::sync::Arc;

use ft_plugin_guest::core::protocol::MAX_RECORD;
use serde::{Deserialize, Serialize};

use crate::api::{Lane, Settings, ACCOUNT_MODEL};
use crate::chatgpt::Session;
use crate::picture::Origin;
use crate::ImageGen;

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
    pub thumb: Option<Arc<[u8]>>,
}

#[derive(Serialize, Deserialize)]
struct Head<E = HeadEntry> {
    v: u32,
    /// Left out by the versions that knew no other way than the key.
    #[serde(default = "key_lane")]
    lane: Lane,
    #[serde(skip_serializing_if = "Option::is_none")]
    session: Option<Session>,
    key: String,
    model: String,
    size: String,
    quality: String,
    /// These four from version 2 on; before, the subscription had the key's quality.
    account_quality: Option<String>,
    #[serde(default)]
    gemini_key: String,
    #[serde(default)]
    gemini_model: String,
    #[serde(default)]
    resolution: String,
    entries: Vec<E>,
}

/// Version 1 knew OpenAI alone. It leaves a record of version 2 as it is, so going back to it loses no key.
const VERSION: u32 = 2;

fn key_lane() -> Lane {
    Lane::Key
}

#[derive(Serialize, Deserialize)]
struct HeadEntry<O = Origin, F = String> {
    #[serde(flatten)]
    origin: O,
    #[serde(skip_serializing_if = "Option::is_none")]
    file: Option<F>,
    thumb: usize,
}

impl<E: Serialize> Head<E> {
    fn write(&self, out: &mut Vec<u8>) {
        out.clear();
        out.extend_from_slice(&[0; 4]);
        serde_json::to_writer(&mut *out, self).expect("record fields serialize to JSON");
        let len = (out.len() - 4) as u32;
        out[..4].copy_from_slice(&len.to_le_bytes());
    }
}

impl ImageGen {
    /// Borrow the gallery until the host's bytes are ready, newest first.
    pub(super) fn record(&self) -> Vec<u8> {
        let entries = &self.entries[..self.entries.len().min(MAX_ENTRIES)];
        let mut head = Head {
            v: VERSION,
            lane: self.lane,
            session: self.session.clone(),
            key: self.openai.key.clone(),
            model: self.settings.model.clone(),
            size: self.settings.shape.clone(),
            quality: self.settings.quality.clone(),
            account_quality: Some(self.settings.account_quality.clone()),
            gemini_key: self.gemini.key.clone(),
            gemini_model: self.settings.gemini_model.clone(),
            resolution: self.settings.resolution.clone(),
            entries: entries
                .iter()
                .map(|e| HeadEntry {
                    origin: &e.origin,
                    file: e.file.as_deref(),
                    thumb: e.thumb.as_deref().map_or(0, <[u8]>::len),
                })
                .collect(),
        };
        // Leave room for the rest of the JSON. Only the actual byte count decides what fits.
        let estimate = head
            .entries
            .iter()
            .map(|e| e.origin.prompt.len() + e.thumb + 256)
            .sum::<usize>()
            + 512;
        let mut out = Vec::with_capacity(estimate.min(MAX_RECORD));
        head.write(&mut out);
        let mut total = out.len() + head.entries.iter().map(|e| e.thumb).sum::<usize>();
        if total > MAX_RECORD {
            // Removing an item from a compact JSON array removes its bytes and one comma
            // unless it was alone. Measure only the discarded items, then rewrite the head once.
            while total > MAX_RECORD {
                let Some(oldest) = head.entries.pop() else {
                    break;
                };
                out.clear();
                serde_json::to_writer(&mut out, &oldest).expect("entry fields serialize to JSON");
                total -= out.len() + oldest.thumb + usize::from(!head.entries.is_empty());
            }
            head.write(&mut out);
        }
        for entry in &entries[..head.entries.len()] {
            if let Some(thumb) = &entry.thumb {
                out.extend_from_slice(thumb);
            }
        }
        out
    }
}

impl Record {
    #[cfg(test)]
    pub fn encode(&self) -> Vec<u8> {
        let mut panel = ImageGen::default();
        panel.restore(self.clone(), &mut ft_plugin_guest::Host::default());
        panel.record()
    }

    /// None for bytes [`ImageGen::record`] did not write.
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
                thumb: (!thumb.is_empty()).then(|| Arc::from(thumb)),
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
            thumb: (thumb > 0).then(|| vec![i as u8; thumb].into()),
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
    fn borrowed_entries_write_the_same_json_and_thumbnail_bytes() {
        let mut r = record(vec![entry(3, 2), entry(2, 0), entry(1, 1)]);
        r.entries[0].origin.prompt = "雪🌄\n\"entries\":[]}\0\\".into();
        r.entries[1].file = Some("猫\"\\\t.png".into());
        r.entries[1].origin.created = None;
        let bytes = r.encode();
        let (length, rest) = bytes.split_first_chunk::<4>().unwrap();
        let (json, thumbs) = rest.split_at(u32::from_le_bytes(*length) as usize);
        let owned: Head = serde_json::from_slice(json).unwrap();
        assert_eq!(serde_json::to_vec(&owned).unwrap(), json);
        assert_eq!(thumbs, [3, 3, 1]);
        assert_eq!(Record::decode(&bytes), Some(r.clone()));
        r.entries[1].thumb = Some(Arc::default());
        assert_eq!(r.encode(), bytes);
    }

    #[test]
    fn the_longest_prefix_that_fits_is_kept_even_at_the_last_byte() {
        let mut r = record(vec![entry(1, 8_000_000), entry(2, 0)]);
        r.entries[1].origin.prompt = "雪🌄\n\"\\\0".into();
        // The thumbnail length stays seven decimal digits throughout.
        let exact = 8_000_000 + MAX_RECORD - r.encode().len();
        for size in [exact - 1, exact, exact + 1] {
            r.entries[0].thumb = Some(vec![1; size].into());
            let bytes = r.encode();
            if size <= exact {
                assert_eq!(bytes.len(), MAX_RECORD + size - exact);
                assert_eq!(Record::decode(&bytes).unwrap(), r);
            } else {
                assert_eq!(Record::decode(&bytes).unwrap().entries, r.entries[..1]);
            }
            let mut longer = r.clone();
            longer.entries.extend([entry(3, 1), entry(4, 1000)]);
            assert!(longer.encode() == bytes);
        }
        r.entries[0].thumb = Some(vec![1; MAX_RECORD].into());
        assert_eq!(r.encode(), record(vec![]).encode());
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
