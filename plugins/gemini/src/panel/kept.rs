//! What the host keeps between two openings; it encrypts it for the person's Windows account.

use serde::{Deserialize, Serialize};

use crate::who::Who;

const VERSION: u32 = 2;

/// Where one of them answers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Way {
    #[default]
    App,
    /// In the panel, with a key.
    #[serde(rename = "api")]
    Here,
}

/// What is kept for one of them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Own {
    pub way: Way,
    pub key: String,
    pub model: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kept {
    v: u32,
    pub who: Who,
    /// Who is chosen whenever the panel opens; none for the one it was left at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first: Option<Who>,
    gemini: Own,
    claude: Own,
    chatgpt: Own,
    grok: Own,
}

/// As 0.1.0 kept it, which knew Gemini alone.
#[derive(Deserialize)]
struct First {
    to: Way,
    key: String,
    model: String,
}

impl Kept {
    pub fn new(who: Who) -> Kept {
        let own = |who: Who| Own {
            model: who.models()[0].id.into(),
            ..Own::default()
        };
        Kept {
            v: VERSION,
            who,
            first: None,
            gemini: own(Who::Gemini),
            claude: own(Who::Claude),
            chatgpt: own(Who::ChatGpt),
            grok: own(Who::Grok),
        }
    }

    /// None for what a newer version kept, or nobody.
    pub fn read(record: &[u8]) -> Option<Kept> {
        let value: serde_json::Value = serde_json::from_slice(record).ok()?;
        let mut kept = match value["v"].as_u64() {
            Some(1) => {
                let first: First = serde_json::from_value(value).ok()?;
                let mut kept = Kept::new(Who::Gemini);
                kept.gemini = Own {
                    way: first.to,
                    key: first.key,
                    model: first.model,
                };
                kept
            }
            Some(v) if v == u64::from(VERSION) => serde_json::from_value(value).ok()?,
            _ => return None,
        };
        for who in Who::ALL {
            let own = kept.of_mut(who);
            own.model = who.model(&own.model).id.into();
        }
        Some(kept)
    }

    pub fn record(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }

    pub fn of(&self, who: Who) -> &Own {
        match who {
            Who::Gemini => &self.gemini,
            Who::Claude => &self.claude,
            Who::ChatGpt => &self.chatgpt,
            Who::Grok => &self.grok,
        }
    }

    pub fn of_mut(&mut self, who: Who) -> &mut Own {
        match who {
            Who::Gemini => &mut self.gemini,
            Who::Claude => &mut self.claude,
            Who::ChatGpt => &mut self.chatgpt,
            Who::Grok => &mut self.grok,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_first_version_kept_is_geminis() {
        let first = br#"{"v":1,"to":"api","key":"AIza-abcdefgh","model":"gemini-4-neon"}"#;
        let kept = Kept::read(first).unwrap();
        assert_eq!(kept.who, Who::Gemini);
        let own = kept.of(Who::Gemini);
        assert_eq!((own.way, own.key.as_str()), (Way::Here, "AIza-abcdefgh"));
        assert_eq!(own.model, "gemini-4-neon");
        assert_eq!(kept.of(Who::Claude), Kept::new(Who::Gemini).of(Who::Claude));
        assert_eq!(Kept::read(&kept.record()), Some(kept));
    }

    #[test]
    fn a_newer_ones_is_not_read_and_a_model_that_went_is_replaced() {
        assert_eq!(Kept::read(br#"{"v":3}"#), None);
        assert_eq!(Kept::read(b"?"), None);
        let mut kept = Kept::new(Who::Grok);
        kept.of_mut(Who::Grok).model = "gone".into();
        assert_eq!(Kept::read(&kept.record()), Some(Kept::new(Who::Grok)));
    }
}
