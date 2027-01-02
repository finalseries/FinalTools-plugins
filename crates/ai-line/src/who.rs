//! Whom a question can go to. What differs between them and is no more than a word, a number or an address is here; how
//! each is asked is in `api` and `app.rs`.

use lang::{tr, trf, Text};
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
    pub note: Text,
    /// Of the price lists of December 2026.
    pub price: Text,
}

impl Model {
    pub fn label(&self) -> String {
        if self.note.is_empty() {
            self.name.into()
        } else {
            trf!("{}（{}）", "{} ({})", self.name, self.note)
        }
    }
}

const GEMINI: &[Model] = &[
    Model {
        id: "gemini-helium",
        name: "Gemini Helium",
        note: Text::same(""),
        price: Text::new(
            "有免费额度；付费时每百万 token 输入 US$1.50、输出 US$7.50",
            "Free within limits, then US$1.50 in and US$7.50 out per million tokens"
        ),
    },
    Model {
        id: "gemini-3.5-flash-lite",
        name: "Gemini 3.5 Flash-Lite",
        note: Text::new("快、便宜", "fast, low cost"),
        price: Text::new(
            "有免费额度；付费时每百万 token 输入 US$0.30、输出 US$2.50",
            "Free within limits, then US$0.30 in and US$2.50 out per million tokens"
        ),
    },
    Model {
        id: "gemini-4-neon",
        name: "Gemini Neon",
        note: Text::new("更强，只能付费", "more capable, paid only"),
        price: Text::new(
            "没有免费额度，密钥的项目要先开通付费；每百万 token 输入 US$3、输出 US$15",
            "Not free, and your key’s project needs billing set up. US$3 in and US$15 out per million tokens"
        ),
    },
];

const CLAUDE: &[Model] = &[
    Model {
        id: "claude-opus-5-6",
        name: "Claude Opus 5.6",
        note: Text::same(""),
        price: Text::new(
            "每百万 token 输入 US$4、输出 US$20",
            "US$4 in and US$20 out per million tokens",
        ),
    },
    Model {
        id: "claude-sonnet-5-6",
        name: "Claude Sonnet 5.6",
        note: Text::new("便宜一半", "half the price"),
        price: Text::new(
            "每百万 token 输入 US$2、输出 US$10",
            "US$2 in and US$10 out per million tokens",
        ),
    },
    Model {
        id: "claude-haiku-5-5",
        name: "Claude Haiku 5.5",
        note: Text::new("快、最便宜", "fast, lowest cost"),
        price: Text::new(
            "每百万 token 输入 US$0.10、输出 US$0.50",
            "US$0.10 in and US$0.50 out per million tokens",
        ),
    },
];

const CHATGPT: &[Model] = &[
    Model {
        id: "gpt-6.2-sol",
        name: "GPT-6.2 Sol",
        note: Text::same(""),
        price: Text::new(
            "每百万 token 输入 US$2、输出 US$10",
            "US$2 in and US$10 out per million tokens",
        ),
    },
    Model {
        id: "gpt-6.3-astra",
        name: "GPT-6.3 Astra",
        note: Text::new("最强、最贵", "most capable, highest cost"),
        price: Text::new(
            "每百万 token 输入 US$8、输出 US$40",
            "US$8 in and US$40 out per million tokens",
        ),
    },
    Model {
        id: "gpt-6-luna",
        name: "GPT-6 Luna",
        note: Text::new("快、最便宜", "fast, lowest cost"),
        price: Text::new(
            "每百万 token 输入 US$0.10、输出 US$0.50",
            "US$0.10 in and US$0.50 out per million tokens",
        ),
    },
];

const GROK: &[Model] = &[
    Model {
        id: "grok-4.7",
        name: "Grok 4.7",
        note: Text::same(""),
        price: Text::new(
            "每百万 token 输入 US$2、输出 US$6",
            "US$2 in and US$6 out per million tokens",
        ),
    },
    Model {
        id: "grok-4.3",
        name: "Grok 4.3",
        note: Text::new("便宜", "lower cost"),
        price: Text::new(
            "每百万 token 输入 US$1.25、输出 US$2.50",
            "US$1.25 in and US$2.50 out per million tokens",
        ),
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
            Who::Gemini => tr!("Gemini API 密钥", "Gemini API key"),
            Who::Claude => tr!("Claude API 密钥", "Claude API key"),
            Who::ChatGpt => tr!("OpenAI API 密钥", "OpenAI API key"),
            Who::Grok => tr!("xAI API 密钥", "xAI API key"),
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
            Who::Gemini => tr!(
                "问题会发给 Google；用免费额度时，Google 会用问题和回答改进它的产品。",
                "Your questions are sent to Google. On the free tier, Google uses your questions and its answers to improve its products."
            ),
            Who::Claude => tr!(
                "问题会发给 Anthropic。API 单独计费，不包含在 Claude 的订阅里。",
                "Your questions are sent to Anthropic. The API is billed separately and isn’t included in a Claude subscription."
            ),
            Who::ChatGpt => tr!(
                "问题会发给 OpenAI。API 单独计费，不包含在 ChatGPT 的订阅里。",
                "Your questions are sent to OpenAI. The API is billed separately and isn’t included in a ChatGPT subscription."
            ),
            Who::Grok => tr!(
                "问题会发给 xAI。API 单独计费，不包含在 Grok 的订阅里。",
                "Your questions are sent to xAI. The API is billed separately and isn’t included in a Grok subscription."
            ),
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
