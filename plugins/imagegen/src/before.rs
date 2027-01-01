//! What the versions before 0.4 left with FinalTools, when the plug-in was a panel: the keys, the sign-in and how a picture
//! was set are taken over once. The list of the last pictures is not: the library has those that are still in the Downloads
//! folder.
//!
//! That record is one JSON object after its length (four bytes, little-endian), then the small pictures of the list.

use serde::Deserialize;

use crate::api::{Lane, Settings, ACCOUNT_MODEL};
use crate::chatgpt::Session;
use crate::wallet::Wallet;

/// The last version there was. The first knew OpenAI alone.
const VERSION: u32 = 2;

#[derive(Deserialize)]
struct Head {
    v: u32,
    /// Left out by those that knew no other way than the key.
    #[serde(default = "key_lane")]
    lane: Lane,
    session: Option<Session>,
    key: String,
    model: String,
    size: String,
    quality: String,
    account_quality: Option<String>,
    #[serde(default)]
    gemini_key: String,
    #[serde(default)]
    gemini_model: String,
    #[serde(default)]
    resolution: String,
}

fn key_lane() -> Lane {
    Lane::Key
}

pub struct Before {
    pub wallet: Wallet,
    pub lane: Lane,
    pub settings: Settings,
}

impl Before {
    /// None for what no version before this one wrote.
    pub fn read(record: &[u8]) -> Option<Before> {
        let (length, rest) = record.split_first_chunk::<4>()?;
        let json = rest.get(..u32::from_le_bytes(*length) as usize)?;
        let head: Head = serde_json::from_slice(json).ok()?;
        if !(1..=VERSION).contains(&head.v) {
            return None;
        }
        let mut settings = Settings::default();
        settings.take(&head.model, &head.size, &head.quality);
        let account = head.account_quality.as_ref().unwrap_or(&head.quality);
        settings.take(ACCOUNT_MODEL, "", account);
        settings.take(&head.gemini_model, "", &head.resolution);
        Some(Before {
            wallet: Wallet {
                session: head.session,
                key: head.key,
                gemini_key: head.gemini_key,
                ..Wallet::default()
            },
            lane: head.lane,
            settings,
        })
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn record(json: &str) -> Vec<u8> {
        let length = (json.len() as u32).to_le_bytes();
        [&length[..], json.as_bytes(), b"small pictures"].concat()
    }

    #[test]
    fn what_the_panel_kept_is_read() {
        let new = r#"{"v":2,"lane":"gemini","session":{"access":"a","refresh":"r","account":"acc","plan":"plus"},"key":"sk-x","model":"gpt-image-2.6-sunburst","size":"21:9","quality":"low","account_quality":"high","gemini_key":"AIza-x","gemini_model":"gemini-3-pro-image","resolution":"2K","entries":[{"prompt":"猫","thumb":14}]}"#;
        let new = Before::read(&record(new)).unwrap();
        assert_eq!(new.lane, Lane::Gemini);
        assert_eq!(new.wallet.session.unwrap().plan.as_deref(), Some("plus"));
        assert_eq!(
            (&*new.wallet.key, &*new.wallet.gemini_key),
            ("sk-x", "AIza-x")
        );
        let params = new.settings.params(Lane::Gemini);
        assert_eq!(
            (&*params.model, &*params.size, &*params.quality),
            ("gemini-3-pro-image", "21:9", "2K")
        );
        assert_eq!(new.settings.params(Lane::Account).quality, "high");

        let old = r#"{"v":1,"key":"sk-x","model":"gone","size":"1024x1536","quality":"low","count":4,"entries":[]}"#;
        let old = Before::read(&record(old)).unwrap();
        assert_eq!((old.lane, old.wallet.session), (Lane::Key, None));
        assert_eq!(
            (&*old.settings.shape, &*old.settings.account_quality),
            ("2:3", "low")
        );
    }

    #[test]
    fn what_is_damaged_or_of_a_later_version_is_left_alone() {
        let later = r#"{"v":3,"key":"","model":"","size":"","quality":""}"#;
        assert!(Before::read(&record(later)).is_none());
        let good = record(&later.replace('3', "2"));
        assert!(Before::read(&good).is_some());
        for cut in 0..good.len() - "small pictures".len() {
            assert!(Before::read(&good[..cut]).is_none());
        }
        assert!(Before::read(&[0xff; 64]).is_none());
    }
}
