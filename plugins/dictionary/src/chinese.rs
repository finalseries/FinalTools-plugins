//! The Chinese words that come with the plug-in, with their pinyin and what they mean in English, for one who has FinalTools in
//! English. Made by `tools/words/chinese.py` from CC-CEDICT, which has the why of what is kept.
//!
//! `data/chinese.bin` is a file like the one of [`words`]. What is said of a word is one item for each way to read it, divided by
//! `\x1d`: how it is written in traditional characters (`=` where that is the same), its pinyin, and what it means; or, after `>`,
//! the simplified word that it is the traditional form of.
//!
//! One language: the data of Chinese words.

use crate::japanese;
use crate::kinds::{Entry, Lang, Sense, Tongue};
use crate::terms::han;
use crate::words::Pages;

static DATA: &[u8] = include_bytes!("../data/chinese.bin");

/// Characters. A text that is longer is not looked for.
const LONGEST: usize = 24;
/// Of an English word.
const MOST_GIVEN: usize = 16;
/// Of those that are no words themselves, and how long one may be.
const MOST_MADE: usize = 3;
const LONGEST_MADE: usize = 8;
/// What stands between two meanings, or at the end of one.
const BETWEEN: &[char] = &[
    ',', '，', ';', '；', '、', '。', '/', '：', ':', '?', '？', '!', '！',
];

pub fn look(word: &str) -> Option<Entry> {
    Book::default().look(word)
}

/// Whether it is among them.
pub fn has(word: &str) -> bool {
    Book::default().0.said(word).is_some()
}

/// What a text in Chinese characters is: a Chinese word, or a Japanese one, and the other of the two where it is both. 手紙 is
/// first what it is in Japanese: no Chinese is mostly written so.
pub fn either(text: &str) -> Option<(Entry, Option<Entry>)> {
    let japanese = japanese::look(text, Lang::English).into_iter().next();
    let japanese = japanese.filter(|e| e.form.is_none());
    match (look(text), japanese) {
        (chinese @ Some(_), Some(japanese)) if japanese::only(text) => Some((japanese, chinese)),
        (Some(chinese), japanese) => Some((chinese, japanese)),
        (None, japanese) => Some((japanese?, None)),
    }
}

/// Chinese that is no word itself, by the words in it: 谢谢你.
pub fn made(text: &str) -> Option<Entry> {
    Book::default().made(text)
}

/// The Chinese for an English word: of what it means, those that are words themselves, and else what is made of words: 谢谢你.
pub fn given(entry: &Entry) -> Vec<Entry> {
    let book = Book::default();
    let mut all: Vec<Entry> = Vec::new();
    // `leave 的过去式` is no meaning.
    let texts = entry.senses.iter().map(|s| without_brackets(&s.text));
    let texts: Vec<String> = texts.filter(|text| !text.contains(" 的")).collect();
    let pieces = texts.iter().flat_map(|text| text.split(BETWEEN));
    for piece in pieces.map(str::trim) {
        // 美丽的 and 快速地 are no words, and 美丽 and 快速 are. 目的 is one.
        let short = piece.strip_suffix(['的', '地']);
        let found = book
            .look(piece)
            .or_else(|| book.look(short?))
            .filter(|found| found.word.contains(han));
        if let Some(found) = found.filter(|f| all.iter().all(|a| a.word != f.word)) {
            all.push(found);
        }
        if all.len() == MOST_GIVEN {
            break;
        }
    }
    if all.is_empty() {
        let short = |piece: &str| piece.trim().trim_end_matches(['的', '地']).to_owned();
        let pieces = texts.iter().flat_map(|text| text.split(BETWEEN)).map(short);
        all.extend(pieces.filter_map(|piece| book.made(&piece)).take(MOST_MADE));
    }
    all
}

/// `[经] (使)增加` is 增加.
fn without_brackets(text: &str) -> String {
    let mut deep = 0;
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '(' | '（' | '[' | '【' | '<' | '〈' => deep += 1,
            ')' | '）' | ']' | '】' | '>' | '〉' => deep = (deep - 1).max(0),
            c if deep == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

struct Book(Pages);

impl Default for Book {
    fn default() -> Book {
        Book(Pages::of(DATA))
    }
}

/// A word in one of its readings.
struct Item {
    /// As it is written in the other characters; empty where that is the same.
    other: String,
    pinyin: String,
    senses: Vec<String>,
}

impl Book {
    /// What is made of a few words, with how they are read and what each of them is: the longest there are, from the left.
    fn made(&self, text: &str) -> Option<Entry> {
        let all: Vec<char> = text.chars().collect();
        if !(2..=LONGEST_MADE).contains(&all.len()) || !all.iter().all(|&c| han(c)) {
            return None;
        }
        let (mut at, mut words) = (0, Vec::new());
        while at < all.len() {
            let (to, word) = (at + 1..=all.len()).rev().find_map(|to| {
                let word: String = all[at..to].iter().collect();
                Some((to, self.look(&word)?))
            })?;
            at = to;
            words.push(word);
        }
        let pinyin: Vec<&str> = words.iter().map(|w| w.pinyin.as_str()).collect();
        let first = |w: &Entry| Sense {
            part: w.word.clone(),
            text: w.senses.first().map(|s| s.text.clone()).unwrap_or_default(),
        };
        Some(Entry {
            word: text.into(),
            tongue: Tongue::Chinese,
            pinyin: pinyin.join(" "),
            senses: words.iter().map(first).collect(),
            ..Entry::default()
        })
    }

    fn look(&self, word: &str) -> Option<Entry> {
        if word.chars().count() > LONGEST {
            return None;
        }
        let said = self.0.said(word)?;
        let mut items: Vec<Item> = Vec::new();
        let mut simplified = false;
        for item in said.split('\x1d') {
            let Some(new) = item.strip_prefix('>') else {
                items.extend(read(item).map(|(old, item)| Item {
                    other: if old == "=" { String::new() } else { old },
                    ..item
                }));
                continue;
            };
            simplified = true;
            let there = self.0.said(new).unwrap_or_default();
            let all = || there.split('\x1d').filter_map(read);
            // 发 is 發 and 髮, and only one of them was asked for.
            let same = all().any(|(old, _)| old == word);
            let these = all().filter(|(old, _)| !same || old == word);
            items.extend(these.map(|(_, item)| Item {
                other: new.into(),
                ..item
            }));
        }
        let first = items.first()?;
        let kind = if simplified {
            "Simplified"
        } else {
            "Traditional"
        };
        let mut entry = Entry {
            word: word.into(),
            tongue: Tongue::Chinese,
            pinyin: first.pinyin.clone(),
            ..Entry::default()
        };
        if !first.other.is_empty() {
            entry.also = format!("{kind} {}", first.other);
        }
        for (at, item) in items.iter().enumerate() {
            let before = match (at, &item.other) {
                (0, _) => String::new(),
                (_, other) if other.is_empty() || *other == first.other => {
                    format!("{}: ", item.pinyin)
                }
                (_, other) => format!("{other} {}: ", item.pinyin),
            };
            entry.senses.extend(item.senses.iter().map(|text| Sense {
                part: String::new(),
                text: format!("{before}{text}"),
            }));
        }
        Some(entry)
    }
}

/// How it is written in traditional characters, and the rest. None for one that only leads to another.
fn read(item: &str) -> Option<(String, Item)> {
    if item.starts_with('>') {
        return None;
    }
    let mut parts = item.split('\x1f').map(String::from);
    let (old, pinyin) = (parts.next()?, parts.next()?);
    let item = Item {
        other: String::new(),
        pinyin,
        senses: parts.collect(),
    };
    Some((old, item))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::words;

    fn first(word: &str) -> (String, String, String) {
        let entry = look(word).unwrap_or_else(|| panic!("{word}"));
        (entry.pinyin, entry.also, entry.senses[0].text.clone())
    }

    #[test]
    fn a_word_has_its_pinyin_and_its_meaning_in_either_characters() {
        for (word, pinyin, also, means) in [
            ("爱", "ài", "Traditional 愛", "to love"),
            ("愛", "ài", "Simplified 爱", "to love"),
            ("水", "shuǐ", "", "water"),
            ("女儿", "nǚ'ér", "Traditional 女兒", "daughter"),
            ("北京", "Běijīng", "", "Beijing"),
            (
                "无处不在",
                "wú chù bù zài",
                "Traditional 無處不在",
                "to be everywhere",
            ),
            ("卡拉OK", "kǎlā OK", "", "karaoke"),
            ("头发", "tóufa", "Traditional 頭髮", "hair"),
            ("髮", "fà", "Simplified 发", "hair"),
            ("发", "fā", "Traditional 發", "to send out"),
            ("行", "xíng", "", "(bound form) to walk"),
            ("都", "dōu", "", "all"),
            ("长", "cháng", "Traditional 長", "long"),
            ("绿", "lǜ", "Traditional 綠", "green"),
        ] {
            let (p, a, m) = first(word);
            assert_eq!((p.as_str(), a.as_str()), (pinyin, also), "{word}");
            assert!(m.starts_with(means), "{word}: {m}");
        }
    }

    #[test]
    fn another_way_to_read_it_or_to_write_it_is_said_so() {
        let all = |word: &str| -> Vec<String> {
            look(word)
                .unwrap()
                .senses
                .into_iter()
                .map(|s| s.text)
                .collect()
        };
        assert!(all("行").iter().any(|s| s.starts_with("háng: ")));
        assert!(all("发").contains(&"髮 fà: hair".to_string()));
        assert!(all("髮").iter().all(|s| !s.contains("to send out")));
        assert!(all("乾")
            .iter()
            .any(|s| s.starts_with("qián: ") || s.contains("Trigrams")));
    }

    #[test]
    fn what_is_none_is_none() {
        for text in [
            "",
            "love",
            "食べる",
            "苹果苹果苹果",
            "手書きの",
            &"爱".repeat(30),
        ] {
            assert!(look(text).is_none(), "{text}");
        }
        assert!(has("爱") && has("愛") && !has("爱爱爱爱"));
    }

    #[test]
    fn a_word_of_both_languages_is_both() {
        let tongues =
            |text: &str| either(text).map(|(first, other)| (first.tongue, other.map(|o| o.tongue)));
        let (chinese, japanese) = (Tongue::Chinese, Tongue::Japanese);
        assert_eq!(tongues("爱"), Some((chinese, None)));
        assert_eq!(tongues("学校"), Some((chinese, Some(japanese))));
        assert_eq!(tongues("手紙"), Some((japanese, Some(chinese))));
        assert_eq!(tongues("駅"), Some((japanese, None)));
        assert_eq!(tongues("苹果苹果"), None);
    }

    #[test]
    fn an_english_word_gives_the_chinese_for_it() {
        let words = |word: &str| -> Vec<String> {
            let given = given(&words::look(word).unwrap());
            given.into_iter().map(|e| e.word).collect()
        };
        for (english, chinese) in [
            ("love", "爱"),
            ("apple", "苹果"),
            ("beautiful", "美丽"),
            ("quickly", "很快"),
            ("thank you", "谢谢你"),
            ("how are you", "你好吗"),
            ("ubiquitous", "无所不在"),
            ("computer", "计算机"),
        ] {
            let given = words(english);
            assert!(
                given.iter().any(|w| w.contains(chinese)),
                "{english}: {given:?}"
            );
        }
    }

    #[test]
    fn what_is_made_of_words_is_read_as_they_are() {
        let thanks = &given(&words::look("thank you").unwrap())[0];
        assert_eq!(
            (thanks.pinyin.as_str(), thanks.senses.len()),
            ("xièxie nǐ", 2)
        );
        // A word itself comes before it.
        let love = given(&words::look("love").unwrap());
        assert!(love.iter().all(|w| has(&w.word)));
    }

    /// Every record is read, and nothing of how the source writes things is left in it.
    #[test]
    fn the_file_is_whole() {
        let all = words::all(DATA);
        assert!(all.len() > 190_000, "{}", all.len());
        let book = Book::default();
        for (word, said) in all.iter().step_by(37) {
            for part in said.split(['\x1d', '\x1f']) {
                assert!(
                    !part.is_empty() && !part.contains("u:") && !part.contains("CL:"),
                    "{word}: {part}"
                );
            }
            if word.chars().count() <= LONGEST {
                let entry = book.look(word).unwrap_or_else(|| panic!("{word}"));
                assert!(
                    !entry.pinyin.is_empty() && !entry.senses.is_empty(),
                    "{word}"
                );
            }
        }
    }
}
