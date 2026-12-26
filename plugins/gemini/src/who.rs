//! Whom a question can go to. What differs between them and is no more than a word, a number or an address is here; how
//! each is asked is in `api` and `app.rs`.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Who {
    #[default]
    Gemini,
    Claude,
    ChatGpt,
    Grok,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Model {
    pub id: &'static str,
    pub name: &'static str,
    /// What sets it apart from the others, if anything.
    pub note: &'static str,
    /// Of the price lists of December 2026.
    pub price: &'static str,
}

impl Model {
    pub fn label(&self) -> String {
        if self.note.is_empty() {
            self.name.into()
        } else {
            format!("{}（{}）", self.name, self.note)
        }
    }
}

const GEMINI: &[Model] = &[
    Model {
        id: "gemini-helium",
        name: "Gemini Helium",
        note: "",
        price: "有免费额度；付费时每百万 token 输入 US$1.50、输出 US$7.50",
    },
    Model {
        id: "gemini-3.5-flash-lite",
        name: "Gemini 3.5 Flash-Lite",
        note: "快、便宜",
        price: "有免费额度；付费时每百万 token 输入 US$0.30、输出 US$2.50",
    },
    Model {
        id: "gemini-4-neon",
        name: "Gemini Neon",
        note: "更强，只能付费",
        price: "没有免费额度，密钥的项目要先开通付费；每百万 token 输入 US$3、输出 US$15",
    },
];

const CLAUDE: &[Model] = &[
    Model {
        id: "claude-opus-5-6",
        name: "Claude Opus 5.6",
        note: "",
        price: "每百万 token 输入 US$4、输出 US$20",
    },
    Model {
        id: "claude-sonnet-5-6",
        name: "Claude Sonnet 5.6",
        note: "便宜一半",
        price: "每百万 token 输入 US$2、输出 US$10",
    },
    Model {
        id: "claude-haiku-5-5",
        name: "Claude Haiku 5.5",
        note: "快、最便宜",
        price: "每百万 token 输入 US$0.10、输出 US$0.50",
    },
];

const CHATGPT: &[Model] = &[
    Model {
        id: "gpt-6.2-sol",
        name: "GPT-6.2 Sol",
        note: "",
        price: "每百万 token 输入 US$2、输出 US$10",
    },
    Model {
        id: "gpt-6.3-astra",
        name: "GPT-6.3 Astra",
        note: "最强、最贵",
        price: "每百万 token 输入 US$8、输出 US$40",
    },
    Model {
        id: "gpt-6-luna",
        name: "GPT-6 Luna",
        note: "快、最便宜",
        price: "每百万 token 输入 US$0.10、输出 US$0.50",
    },
];

const GROK: &[Model] = &[
    Model {
        id: "grok-4.7",
        name: "Grok 4.7",
        note: "",
        price: "每百万 token 输入 US$2、输出 US$6",
    },
    Model {
        id: "grok-4.3",
        name: "Grok 4.3",
        note: "便宜",
        price: "每百万 token 输入 US$1.25、输出 US$2.50",
    },
];

impl Who {
    pub const ALL: [Who; 4] = [Who::Gemini, Who::Claude, Who::ChatGpt, Who::Grok];

    pub fn id(self) -> &'static str {
        match self {
            Who::Gemini => "gemini",
            Who::Claude => "claude",
            Who::ChatGpt => "chatgpt",
            Who::Grok => "grok",
        }
    }

    pub fn of(id: &str) -> Option<Who> {
        Who::ALL.into_iter().find(|w| w.id() == id)
    }

    pub fn name(self) -> &'static str {
        match self {
            Who::Gemini => "Gemini",
            Who::Claude => "Claude",
            Who::ChatGpt => "ChatGPT",
            Who::Grok => "Grok",
        }
    }

    /// What the names of all its models begin with.
    pub fn brand(self) -> &'static str {
        match self {
            Who::Gemini => "Gemini ",
            Who::Claude => "Claude ",
            Who::ChatGpt => "GPT-",
            Who::Grok => "Grok ",
        }
    }

    /// Whose key it takes, as its maker calls it where keys are made.
    pub fn key_name(self) -> &'static str {
        match self {
            Who::Gemini => "Gemini API 密钥",
            Who::Claude => "Claude API 密钥",
            Who::ChatGpt => "OpenAI API 密钥",
            Who::Grok => "xAI API 密钥",
        }
    }

    /// Where the person makes a key.
    pub fn keys(self) -> &'static str {
        match self {
            Who::Gemini => "https://aistudio.google.com/apikey",
            Who::Claude => "https://platform.claude.com/settings/keys",
            Who::ChatGpt => "https://platform.openai.com/api-keys",
            Who::Grok => "https://console.x.ai",
        }
    }

    /// What comes of a question that was sent with a key, beyond its answer.
    pub fn data_use(self) -> &'static str {
        match self {
            Who::Gemini => "问题会发给 Google；用免费额度时，Google 会用问题和回答改进它的产品。",
            Who::Claude => "问题会发给 Anthropic。API 单独计费，不包含在 Claude 的订阅里。",
            Who::ChatGpt => "问题会发给 OpenAI。API 单独计费，不包含在 ChatGPT 的订阅里。",
            Who::Grok => "问题会发给 xAI。API 单独计费，不包含在 Grok 的订阅里。",
        }
    }

    /// The first is the one to begin with.
    pub fn models(self) -> &'static [Model] {
        match self {
            Who::Gemini => GEMINI,
            Who::Claude => CLAUDE,
            Who::ChatGpt => CHATGPT,
            Who::Grok => GROK,
        }
    }

    /// The model of that id, or the one to begin with when it is no longer offered.
    pub fn model(self, id: &str) -> &'static Model {
        let models = self.models();
        models.iter().find(|m| m.id == id).unwrap_or(&models[0])
    }

    /// Whose key this is, by how it begins; none when that does not say.
    pub fn of_key(key: &str) -> Option<Who> {
        // The first that fits: OpenAI's is the beginning of Anthropic's.
        [
            ("sk-ant-", Who::Claude),
            ("sk-", Who::ChatGpt),
            ("xai-", Who::Grok),
            ("AIza", Who::Gemini),
            ("AQ.", Who::Gemini),
        ]
        .into_iter()
        .find(|(start, _)| key.starts_with(start))
        .map(|(_, who)| who)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_is_found_by_its_id_which_is_the_one_it_is_kept_by() {
        for who in Who::ALL {
            assert_eq!(Who::of(who.id()), Some(who));
            assert_eq!(serde_json::to_value(who).unwrap(), who.id());
            assert_eq!(who.model("gone"), &who.models()[0]);
        }
        assert_eq!(Who::of("gone"), None);
    }

    #[test]
    fn a_key_tells_whose_it_is() {
        for (key, who) in [
            ("sk-ant-api03-x", Some(Who::Claude)),
            ("sk-proj-x", Some(Who::ChatGpt)),
            ("xai-x", Some(Who::Grok)),
            ("AIzaSy", Some(Who::Gemini)),
            ("AQ.Ab8x", Some(Who::Gemini)),
            ("0123456789", None),
        ] {
            assert_eq!(Who::of_key(key), who);
        }
    }
}
