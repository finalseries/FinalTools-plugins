//! What the host keeps between two openings; it encrypts it for the person's Windows account.

use lang::Text;
use serde::{Deserialize, Serialize};

use ai_line::api::Turn;
use ai_line::cli::Offer;
use ai_line::shot::Asked;
use ai_line::who::Who;
use lang::Spoken;

const VERSION: u32 = 3;
/// How many talks are kept, and bytes of all their words: the host takes no more than 8 MB.
const TALKS: usize = 100;
const WORDS: usize = 1 << 20;

const NONE: Text = Text::new("这个问题没有回答。", "There’s no answer to this question.");

/// Where one of them answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Way {
    /// In its own app, or on its page.
    App,
    /// In the panel, by its maker's program that is signed in on this computer.
    Program,
    /// In the panel, with a key.
    #[serde(rename = "api")]
    Here,
}

/// What is kept for one of them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Own {
    /// None until the person chose: what is there is taken then.
    pub way: Option<Way>,
    pub key: String,
    /// Which answers with the key.
    pub model: String,
    /// Which answers in the program, or in the app: empty for whichever is on there.
    pub pick: String,
    /// The program's is to think for longer.
    pub deep: bool,
    /// What the program offered when it was last asked, so that it can be shown at once.
    pub offers: Vec<Offer>,
    /// The plan the person has with it: empty for none, and nothing while that is not known.
    pub plan: Option<String>,
    /// When it was last asked for, in Unix seconds.
    pub planned: u64,
}

impl Own {
    pub fn paid(&self) -> bool {
        self.plan.as_ref().is_some_and(|plan| !plan.is_empty())
    }
}

/// A talk that can be gone on with.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Past {
    /// Its own for as long as it is kept.
    pub id: u64,
    pub who: Who,
    /// When something was last said, in Unix seconds.
    pub at: u64,
    /// The oldest first; none only where the first question is still open.
    pub turns: Vec<Turn>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open: Option<Open>,
}

/// The last question of a talk, when nothing came of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Open {
    pub question: String,
    /// Why there is no answer, in Chinese: it was in that alone before.
    why: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    why_en: String,
    /// It was about something on the screen.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pictured: bool,
}

impl Open {
    pub fn new(asked: Asked, why: Spoken) -> Open {
        let Spoken { zh, en } = why;
        Open {
            question: asked.text,
            pictured: asked.pictured,
            why: zh,
            why_en: en,
        }
    }

    /// The question, and why there is no answer. Of what an earlier version kept, English has only that there is none.
    pub fn read(self) -> (Asked, Spoken) {
        let known = [super::LEFT, super::STOPPED];
        let en = if !self.why_en.is_empty() {
            self.why_en
        } else if let Some(known) = known.iter().find(|k| k.both()[0] == self.why) {
            known.both()[1].into()
        } else if lang::has_chinese(&self.why) {
            NONE.both()[1].into()
        } else {
            self.why.clone()
        };
        let asked = Asked {
            text: self.question,
            shot: None,
            pictured: self.pictured,
        };
        (asked, Spoken { zh: self.why, en })
    }
}

fn turn_size(turn: &Turn) -> usize {
    turn.question.len() + turn.answer.len()
}

impl Past {
    fn size(&self) -> usize {
        let open = |o: &Open| o.question.len() + o.why.len() + o.why_en.len();
        let open = self.open.as_ref().map_or(0, open);
        self.turns.iter().map(turn_size).sum::<usize>() + open
    }

    /// What it began with.
    pub fn first(&self) -> &str {
        let turn = self.turns.first().map(|t| &t.question);
        turn.or(self.open.as_ref().map(|o| &o.question))
            .map_or("", |q| q)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Kept {
    v: u32,
    pub who: Who,
    /// Who is chosen whenever the panel opens; none for one the person has a plan with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first: Option<Who>,
    /// Whose model is, by its id, whenever they are the first; none for the one that suits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_model: Option<(Who, String)>,
    /// It opens as it was left instead.
    #[serde(default)]
    pub last: bool,
    /// What the panel is opened with is asked at once.
    #[serde(default)]
    pub at_once: bool,
    /// No talk is kept.
    #[serde(default)]
    pub forgets: bool,
    /// The latest first.
    #[serde(default)]
    pub talks: Vec<Past>,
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
            first_model: None,
            last: false,
            at_once: false,
            forgets: false,
            talks: Vec::new(),
            gemini: own(Who::Gemini),
            claude: own(Who::Claude),
            chatgpt: own(Who::ChatGpt),
            grok: own(Who::Grok),
        }
    }

    /// None for what a newer version kept, or nobody.
    pub fn read(record: &[u8]) -> Option<Kept> {
        let mut value: serde_json::Value = serde_json::from_slice(record).ok()?;
        // It had another name for a while, and before that it was a text, which did not say
        // whose model it is.
        if let Some(value) = value.as_object_mut() {
            let named = value.remove("model_of_first");
            if !value.get("first_model").is_some_and(|m| m.is_array()) {
                value.insert("first_model".into(), named.unwrap_or_default());
            }
        }
        let version = value["v"].as_u64()?;
        let mut kept = match version {
            1 => {
                let first: First = serde_json::from_value(value).ok()?;
                let mut kept = Kept::new(Who::Gemini);
                kept.gemini = Own {
                    way: Some(first.to),
                    key: first.key,
                    model: first.model,
                    ..Own::default()
                };
                kept
            }
            2 | 3 => serde_json::from_value(value).ok()?,
            _ => return None,
        };
        kept.v = VERSION;
        for who in Who::ALL {
            let own = kept.of_mut(who);
            own.model = who.model(&own.model).id.into();
            // Before there were three ways, the app was what nobody had to choose.
            if version < 3 && (own.way == Some(Way::App) || own.key.is_empty()) {
                own.way = None;
            }
        }
        Some(kept)
    }

    pub fn record(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }

    /// Puts a talk before all others, in the place of what was kept of it.
    pub fn remember(&mut self, mut past: Past) {
        // One alone is not to take the place of all. The open question is the last thing said in it.
        let last = usize::from(past.open.is_none());
        let mut size = past.size();
        let mut skip = 0;
        while size > WORDS / 2 && past.turns.len() - skip > last {
            size -= turn_size(&past.turns[skip]);
            skip += 1;
        }
        // Nor one question and its answer.
        if size > WORDS {
            return;
        }
        past.turns.drain(..skip);

        self.talks.retain(|t| t.id != past.id);
        let mut left = WORDS - size;
        let mut fits = 0;
        for talk in self.talks.iter().take(TALKS - 1) {
            let size = talk.size();
            if size > left {
                break;
            }
            left -= size;
            fits += 1;
        }
        self.talks.truncate(fits);
        self.talks.insert(0, past);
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

    /// By a program: the same in both.
    fn said(why: &str) -> Spoken {
        Spoken::of(|| why.into())
    }

    /// FinalTools keeps 8 MiB of a plug-in at most.
    #[test]
    fn why_there_was_no_answer_takes_room_too() {
        let mut kept = Kept::new(Who::Claude);
        for id in 1..=100 {
            kept.remember(Past {
                id,
                who: Who::Claude,
                at: id,
                turns: Vec::new(),
                open: Some(Open::new(
                    String::from("a").into(),
                    said(&"x".repeat(45 << 10)),
                )),
            });
        }
        let size = kept.record().len();
        assert!(size > 1 << 19 && size < 8 << 20, "{size}");
    }

    #[test]
    fn what_the_first_version_kept_is_geminis() {
        let first = br#"{"v":1,"to":"api","key":"AIza-abcdefgh","model":"gemini-4-neon"}"#;
        let kept = Kept::read(first).unwrap();
        assert_eq!(kept.who, Who::Gemini);
        let own = kept.of(Who::Gemini);
        assert_eq!(
            (own.way, own.key.as_str()),
            (Some(Way::Here), "AIza-abcdefgh")
        );
        assert_eq!(own.model, "gemini-4-neon");
        assert_eq!(kept.of(Who::Claude), Kept::new(Who::Gemini).of(Who::Claude));
        assert_eq!(Kept::read(&kept.record()), Some(kept));
    }

    #[test]
    fn a_key_the_second_version_answered_with_still_does_and_nothing_else_was_chosen() {
        let second = br#"{"v":2,"who":"claude","first":"grok",
            "gemini":{"way":"app","key":"","model":"gemini-helium"},
            "claude":{"way":"api","key":"sk-ant-abcdefgh","model":"claude-haiku-5-5"},
            "chatgpt":{"way":"api","key":"","model":"gpt-6-luna"},
            "grok":{"way":"app","key":"xai-abcdefgh","model":"grok-4.7"}}"#;
        let kept = Kept::read(second).unwrap();
        assert_eq!((kept.who, kept.first), (Who::Claude, Some(Who::Grok)));
        let ways = Who::ALL.map(|who| kept.of(who).way);
        assert_eq!(ways, [None, Some(Way::Here), None, None]);
        assert_eq!(kept.of(Who::Claude).model, "claude-haiku-5-5");
        assert_eq!(kept.of(Who::Grok).key, "xai-abcdefgh");
        assert_eq!(Kept::read(&kept.record()), Some(kept));
    }

    #[test]
    fn a_newer_ones_is_not_read_and_a_model_that_went_is_replaced() {
        assert_eq!(Kept::read(br#"{"v":4}"#), None);
        assert_eq!(Kept::read(b"?"), None);
        let mut kept = Kept::new(Who::Grok);
        kept.of_mut(Who::Grok).model = "gone".into();
        assert_eq!(Kept::read(&kept.record()), Some(Kept::new(Who::Grok)));
    }

    #[test]
    fn a_first_model_that_is_nobodys_does_not_lose_the_rest() {
        let mut kept = Kept::new(Who::Grok);
        kept.first_model = Some((Who::Claude, "haiku".into()));
        kept.of_mut(Who::Grok).key = "xai-abcdefgh".into();
        let mut record: serde_json::Value = serde_json::from_slice(&kept.record()).unwrap();
        record["first_model"] = "".into();
        let read = Kept::read(&serde_json::to_vec(&record).unwrap());
        assert_eq!(Kept::read(&kept.record()), Some(kept.clone()));
        // Under the name it had for a while, with nothing or a text under this one.
        for before in [None, Some("")] {
            let mut record: serde_json::Value = serde_json::from_slice(&kept.record()).unwrap();
            let fields = record.as_object_mut().unwrap();
            let model = fields.remove("first_model").unwrap();
            fields.insert("model_of_first".into(), model);
            if let Some(text) = before {
                fields.insert("first_model".into(), text.into());
            }
            let read = Kept::read(&serde_json::to_vec(&record).unwrap());
            assert_eq!(read, Some(kept.clone()));
        }
        kept.first_model = None;
        assert_eq!(read, Some(kept));
    }

    #[test]
    fn trimming_keeps_the_latest_turns_in_order_up_to_the_byte_limit() {
        let mut kept = Kept::new(Who::Claude);
        let mut past = Past {
            id: 1,
            who: Who::Claude,
            at: 1,
            turns: vec![
                Turn::plain("old".into(), "answer".into(), String::new()),
                Turn::plain("a".into(), String::new(), String::new()),
                Turn::plain("問".into(), "答".into(), String::new()),
                Turn::plain("b".into(), "x".repeat(WORDS / 2 - 7), String::new()),
            ],
            open: None,
        };
        kept.remember(past.clone());
        assert_eq!(kept.talks[0].turns, past.turns[2..]);

        // Two such talks fit exactly, even though both had to be trimmed.
        past.id = 2;
        kept.remember(past.clone());
        assert_eq!(kept.talks.len(), 2);
        assert_eq!(kept.talks[1].id, 1);

        past.open = Some(Open::new(String::from("c").into(), said("no")));
        kept.remember(past.clone());
        assert_eq!(kept.talks.len(), 2);
        assert_eq!(kept.talks[0].turns, past.turns[3..]);
        assert_eq!(kept.talks[0].open, past.open);
    }

    #[test]
    fn the_latest_talks_are_kept_as_far_as_there_is_room() {
        let past = |id: u64, long: usize| Past {
            id,
            who: Who::Claude,
            at: id,
            turns: vec![Turn::plain("a".into(), "b".repeat(long), String::new())],
            open: None,
        };
        let ids = |kept: &Kept| kept.talks.iter().map(|t| t.id).collect::<Vec<_>>();
        let mut kept = Kept::new(Who::Claude);
        for id in 0..TALKS as u64 + 5 {
            kept.remember(past(id, 9));
        }
        assert_eq!(kept.talks.len(), TALKS);
        kept.remember(past(100, 9));
        assert_eq!((ids(&kept)[0], ids(&kept)[1]), (100, 104));
        assert_eq!(kept.talks.len(), TALKS);
        kept.remember(past(130, WORDS - 25));
        assert_eq!(ids(&kept), [130, 100, 104]);
        // One that has no room takes nothing away, not even what was kept of it.
        kept.remember(past(104, WORDS + 1));
        assert_eq!(ids(&kept), [130, 100, 104]);
        let mut long = past(131, WORDS / 2 - 1);
        long.turns = vec![long.turns[0].clone(); 3];
        kept.remember(long);
        assert_eq!((kept.talks[0].id, kept.talks[0].turns.len()), (131, 1));
        // A question is kept, however long the answer before it was.
        let mut asked = past(132, WORDS - 1);
        kept.remember(asked.clone());
        assert_eq!(kept.talks[0].turns.len(), 1);
        asked.open = Some(Open::new(String::from("c").into(), said("")));
        kept.remember(asked);
        assert_eq!((kept.talks[0].id, kept.talks[0].first()), (132, "c"));
        assert_eq!(Kept::read(&kept.record()), Some(kept));
    }
}
