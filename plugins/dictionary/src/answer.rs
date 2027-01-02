//! What the result list says of a text while no panel is open. It comes from the words that are here: nothing is sent for it.

use ft_plugin_guest::core::process::AskFrom;
use ft_plugin_guest::core::protocol::Answer;

use crate::kinds::{Accent, Asked, Entry, Lang, Tongue};
use crate::panel::gist;
use crate::translate::{By, Into};
use crate::{chinese, japanese, terms, view};

/// What Enter does on the row of a word that is here.
fn look(lang: Lang) -> String {
    lang.say("看释义", "Details").into()
}

/// Of the words that sound alike.
const MOST: usize = 4;
/// Of the Chinese for an English word.
const MOST_GIVEN: usize = 6;

/// `whole` is what `asked` was read from.
pub fn answer(
    asked: Asked,
    whole: &str,
    from: AskFrom,
    accent: Accent,
    lang: Lang,
) -> Option<Answer> {
    match asked {
        // 1日 in a text that was copied is a date, and most likely a Chinese one.
        Asked::Known(_) if from != AskFrom::Keyword && terms::dated(whole) => None,
        Asked::Known(entry) => {
            let form = entry.form.as_ref().filter(|form| **form != entry.word);
            let form = form.map(|form| base_of(form, lang));
            given(&entry, form.clone(), lang).or_else(|| meaning(&entry, form, accent, lang))
        }
        Asked::Parts(entries) => match &entries[..] {
            [entry] => meaning(entry, Some(taken_from(whole.trim(), lang)), accent, lang),
            entries => several(entries, lang),
        },
        Asked::Chinese(word) if lang == Lang::English => {
            meaning(&chinese::either(&word)?.0, None, accent, lang)
        }
        // 手紙 is no Chinese as it is written. Where it was typed, or is behind the keyword, English may be wanted for it.
        Asked::Chinese(word) if from == AskFrom::Attached && japanese::only(&word) => {
            meaning(japanese::look(&word, lang).first()?, None, accent, lang)
        }
        // A name or a slip of the finger is no reason for a row: only what was copied, or is behind the keyword, is meant.
        Asked::Unknown(word) if from != AskFrom::Typed && terms::at_once(&word) => Some(Answer {
            title: word,
            text: lang
                .say(
                    "本机词库没有，按 Enter 联网查",
                    "Not in the dictionary on this PC. Press Enter to look it up online",
                )
                .into(),
            enter: lang.say("联网查", "Look Up").into(),
            offer: true,
            ..Answer::default()
        }),
        _ => None,
    }
}

/// The row of a passage: what it is put into, and by whom if there is anybody.
pub fn passage(to: Into, by: Option<By>, lang: Lang) -> Answer {
    let name = to.name(lang);
    let (text, enter) = match by.map(|by| by.who().name()) {
        Some(who) => (
            lang.say(
                format!("按 Enter 交给 {who} 翻译"),
                format!("Press Enter to translate with {who}"),
            ),
            lang.say("翻译", "Translate"),
        ),
        None => (
            lang.say(
                "还没有能翻译句子的 AI，按 Enter 看怎么设置",
                "No AI to translate sentences yet. Press Enter to see how to set one up",
            )
            .into(),
            lang.say("怎么设置", "Set Up"),
        ),
    };
    Answer {
        title: lang.say(format!("翻译成{name}"), format!("Translate into {name}")),
        text,
        enter: enter.into(),
        offer: true,
        ..Answer::default()
    }
}

pub(crate) fn base_of(form: &str, lang: Lang) -> String {
    lang.say(format!("{form} 的原形"), format!("base form of {form}"))
}

pub(crate) fn taken_from(name: &str, lang: Lang) -> String {
    lang.say(format!("取自 {name}"), format!("from {name}"))
}

/// An English word is one to say in Chinese, for one who has FinalTools in English.
fn given(entry: &Entry, about: Option<String>, lang: Lang) -> Option<Answer> {
    if lang != Lang::English || entry.tongue != Tongue::English {
        return None;
    }
    let words = chinese::given(entry);
    let words = words.iter().take(MOST_GIVEN);
    let words: Vec<String> = words.map(|w| format!("{} {}", w.word, w.pinyin)).collect();
    (!words.is_empty()).then(|| Answer {
        title: entry.word.clone(),
        note: about.unwrap_or_default(),
        text: view::line(&words.join("; "), view::MOST_GIST),
        enter: look(lang),
        offer: false,
    })
}

fn meaning(entry: &Entry, about: Option<String>, accent: Accent, lang: Lang) -> Option<Answer> {
    let text = gist(entry, lang);
    let sound = view::sound(entry, accent, lang);
    let also = Some(entry.also.clone()).filter(|also| !also.is_empty());
    let note: Vec<String> = sound.into_iter().chain(also).chain(about).collect();
    (!text.is_empty()).then(|| Answer {
        title: entry.word.clone(),
        note: note.join("  ·  "),
        text,
        enter: look(lang),
        offer: false,
    })
}

fn several(entries: &[Entry], lang: Lang) -> Option<Answer> {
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
        text: view::line(&texts.join(lang.say("；", "; ")), 200),
        enter: look(lang),
        ..Answer::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(text: &str, from: AskFrom) -> Option<Answer> {
        said_in(text, from, Lang::Chinese)
    }

    fn said_in(text: &str, from: AskFrom, lang: Lang) -> Option<Answer> {
        answer(terms::read(text, lang), text, from, Accent::Us, lang)
    }

    #[test]
    fn in_english_a_chinese_word_has_its_pinyin_and_an_english_one_its_chinese() {
        for from in ALL {
            let said = |text: &str| said_in(text, from, Lang::English);
            let love = said("爱").unwrap();
            assert_eq!(
                (love.title.as_str(), love.note.as_str(), love.enter.as_str()),
                ("爱", "ài  ·  Traditional 愛", "Details")
            );
            assert!(love.text.starts_with("to love"), "{}", love.text);
            let there = said("love").unwrap();
            assert!(there.text.contains("爱 ài"), "{}", there.text);
            let went = said("went").unwrap();
            assert_eq!(
                (went.title.as_str(), went.note.as_str()),
                ("go", "base form of went")
            );
            let ate = said("食べました").unwrap();
            assert_eq!(ate.note, "たべる ②  ·  base form of 食べました");
            assert!(ate.text.starts_with("v.t. ichidan to eat"), "{}", ate.text);
            assert!(said("手紙").unwrap().text.contains("letter"));
            assert_eq!(said("明天下午三点开会"), None);
            assert_eq!(said("苹果苹果"), None);
        }
        let new = said_in("doomscrolling", AskFrom::Keyword, Lang::English).unwrap();
        assert!(new.offer && new.enter == "Look Up");
        // FinalTools takes no more than these of an answer.
        for word in ["set", "run", "爱", "行", "発", "take", "する", "かける"] {
            let said = said_in(word, AskFrom::Keyword, Lang::English).unwrap();
            let long = |text: &str| text.chars().count();
            assert!(
                long(&said.note) <= 80 && long(&said.text) <= 200 && long(&said.enter) <= 12,
                "{said:?}"
            );
        }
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
        for day in ["1日", "１日", "1\u{200b}日", "（1日）。", " 1日\r\n"] {
            assert_eq!(said(day, AskFrom::Attached), None, "{day:?}");
        }
        let day = said("１日", AskFrom::Keyword).unwrap();
        assert!(day.text.contains("一天"), "{day:?}");
        let age = said("20歳", AskFrom::Attached).unwrap();
        assert!(age.text.contains("二十岁"), "{age:?}");
        let shirt = said("Ｔシャツ", AskFrom::Attached).unwrap();
        assert_eq!(
            (shirt.title.as_str(), shirt.note.as_str()),
            ("Tシャツ", "ティーシャツ")
        );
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
