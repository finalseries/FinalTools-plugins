//! What the result list says of a text while no panel is open. It comes from the words that are here: nothing is sent for it.

use ft_plugin_guest::core::process::AskFrom;
use ft_plugin_guest::core::protocol::Answer;

use crate::kinds::{Accent, Asked, Entry};
use crate::panel::gist;
use crate::{japanese, terms, view};

/// What Enter does on the row of a word that is here.
const LOOK: &str = "看释义";
/// Of the words that sound alike.
const MOST: usize = 4;

/// `whole` is what `asked` was read from.
pub fn answer(asked: Asked, whole: &str, from: AskFrom, accent: Accent) -> Option<Answer> {
    match asked {
        // 1日 in a text that was copied is a date, and most likely a Chinese one.
        Asked::Known(_) if from != AskFrom::Keyword && dated(whole) => None,
        Asked::Known(entry) => {
            let form = entry.form.as_ref().filter(|form| **form != entry.word);
            let form = form.map(|form| format!("{form} 的原形"));
            meaning(&entry, form, accent)
        }
        Asked::Parts(entries) => match &entries[..] {
            [entry] => meaning(entry, Some(format!("取自 {}", whole.trim())), accent),
            entries => several(entries),
        },
        // 手紙 is no Chinese as it is written. Where it was typed, or is behind the keyword, English may be wanted for it.
        Asked::Chinese(word) if from == AskFrom::Attached && japanese::only(&word) => {
            meaning(japanese::look(&word).first()?, None, accent)
        }
        // A name or a slip of the finger is no reason for a row: only what was copied, or is behind the keyword, is meant.
        Asked::Unknown(word) if from != AskFrom::Typed && terms::at_once(&word) => Some(Answer {
            title: word,
            text: "本机词库没有，按 Enter 联网查".into(),
            enter: "联网查".into(),
            offer: true,
            ..Answer::default()
        }),
        _ => None,
    }
}

/// `1日`, `２０日`, but not `20歳`, which no Chinese is written with.
fn dated(whole: &str) -> bool {
    let sign = whole.trim().trim_start_matches(char::is_numeric);
    sign.len() < whole.trim().len()
        && !sign.is_empty()
        && sign.chars().all(terms::han)
        && !japanese::only(sign)
}

fn meaning(entry: &Entry, about: Option<String>, accent: Accent) -> Option<Answer> {
    let text = gist(entry);
    let sound = view::sound(entry, accent);
    let note: Vec<String> = sound.into_iter().chain(about).collect();
    (!text.is_empty()).then(|| Answer {
        title: entry.word.clone(),
        note: note.join("  ·  "),
        text,
        enter: LOOK.into(),
        offer: false,
    })
}

fn several(entries: &[Entry]) -> Option<Answer> {
    let mut words: Vec<&str> = Vec::new();
    let mut texts = Vec::new();
    for entry in entries.iter().take(MOST) {
        if !words.contains(&entry.word.as_str()) {
            // The first thing it means: there is one line for all of them.
            let first = entry.senses.first().map_or("", |s| &s.text);
            texts.push(format!("{} {first}", entry.word));
            words.push(&entry.word);
        }
    }
    (!words.is_empty()).then(|| Answer {
        title: words.join(" · "),
        text: texts.join("；"),
        enter: LOOK.into(),
        ..Answer::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(text: &str, from: AskFrom) -> Option<Answer> {
        answer(terms::read(text), text, from, Accent::Us)
    }

    const ALL: [AskFrom; 3] = [AskFrom::Attached, AskFrom::Keyword, AskFrom::Typed];

    #[test]
    fn a_word_that_is_here_is_explained_wherever_it_comes_from() {
        for from in ALL {
            let love = said(" Love, ", from).unwrap();
            assert_eq!(love.title, "love");
            assert!(
                love.note.starts_with("美 /") || love.note.starts_with("英 /"),
                "{}",
                love.note
            );
            assert!(love.text.contains('爱') && !love.offer, "{}", love.text);
            assert_eq!(love.enter, "看释义");
        }
        let went = said("went", AskFrom::Attached).unwrap();
        assert_eq!(went.title, "go");
        assert!(went.note.ends_with("went 的原形"), "{}", went.note);
    }

    #[test]
    fn a_name_in_code_says_what_is_in_it() {
        let one = said("isIdempotent", AskFrom::Attached).unwrap();
        assert_eq!(one.title, "idempotent");
        assert!(one.note.ends_with("取自 isIdempotent"), "{}", one.note);
        let more = said("user_quota_exceeded", AskFrom::Attached).unwrap();
        assert!(
            more.title.contains(" · ") && more.text.contains('；'),
            "{more:?}"
        );
    }

    #[test]
    fn a_word_that_is_not_here_is_offered_where_it_is_meant() {
        for (from, offered) in [
            (AskFrom::Attached, true),
            (AskFrom::Keyword, true),
            (AskFrom::Typed, false),
        ] {
            let said = said("doomscrolling", from);
            assert_eq!(
                said.is_some_and(|a| a.offer && a.enter == "联网查"),
                offered,
                "{from:?}"
            );
        }
    }

    #[test]
    fn japanese_is_explained_where_it_cannot_be_chinese() {
        for from in ALL {
            let said = said("食べました", from).unwrap();
            assert_eq!(
                (said.title.as_str(), said.note.as_str()),
                ("食べる", "たべる ②  ·  食べました 的原形")
            );
            assert!(
                said.text.starts_with("他一 吃") && !said.offer,
                "{}",
                said.text
            );
        }
        let alike = said("はし", AskFrom::Attached).unwrap();
        assert!(
            alike.title.starts_with("橋 · 箸") && alike.text.contains("箸 筷子"),
            "{alike:?}"
        );
        let letter = said("手紙", AskFrom::Attached).unwrap();
        assert_eq!(
            (letter.title.as_str(), letter.note.as_str()),
            ("手紙", "てがみ ⓪")
        );
        assert_eq!(
            said("手紙", AskFrom::Keyword),
            None,
            "English may be wanted"
        );
        for chinese in ["猫", "東京", "学校", "電話"] {
            assert_eq!(said(chinese, AskFrom::Attached), None, "{chinese}");
        }
        // A date is most likely Chinese, unless it was looked for.
        assert_eq!(said("1日", AskFrom::Attached), None);
        let day = said("１日", AskFrom::Keyword).unwrap();
        assert!(day.text.contains("一天"), "{day:?}");
        let age = said("20歳", AskFrom::Attached).unwrap();
        assert!(age.text.contains("二十岁"), "{age:?}");
        let new = said("ぽこ節", AskFrom::Attached).unwrap();
        assert!(new.offer && new.enter == "联网查");
    }

    #[test]
    fn a_sentence_chinese_and_a_secret_are_left_alone() {
        #[rustfmt::skip]
        let none = [
            "", "It is safe to retry failed requests.", "blorp zzyzx", "无处不在", "明天下午三点开会", "Tr0ub4dor&3",
            "https://example.com/love", "2048",
        ];
        for text in none {
            for from in ALL {
                assert_eq!(said(text, from), None, "{text:?}");
            }
        }
    }
}
