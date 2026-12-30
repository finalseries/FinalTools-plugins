//! Youdao's dictionary: the addresses to ask, and what its answers say.
//!
//! The interface is not a public one, so its form is only what its answers have shown: every part of one may be
//! missing or of another type, and what cannot be read is passed over.

use std::collections::HashMap;

use serde_json::Value;

use crate::kinds::{Accent, Entry, Example, Found, Sense, Word};
use crate::terms;

/// The answer is not one of Youdao's, or its form has changed.
#[derive(Debug, PartialEq, Eq)]
pub struct Odd;

/// `{"count":5,"dicts":[["ec","ce","ce_new","web_trans","blng_sents_part"]]}`: only what [`read`] reads. Without it
/// the answer for `go` is 717 KB; with it, 8 KB.
const DICTS: &str = "%7B%22count%22%3A5%2C%22dicts%22%3A%5B%5B%22ec%22%2C%22ce%22%2C%22ce_new%22%2C%22web_trans%22%2C\
                     %22blng_sents_part%22%5D%5D%7D";
/// The largest answer read. All of Youdao's dictionaries on a common word are under half of it.
const BODY: usize = 2 << 20;
const EXAMPLES: usize = 3;
const ENGLISH: usize = 8;
const SENSES: usize = 12;
/// The most entries of one list that are looked at.
const LIST: usize = 50;
/// In characters.
const TERM: usize = 100;
const TEXT: usize = 1000;
const SENTENCE: usize = 300;

/// Where the answer for a word or an expression is.
pub fn url(q: &str) -> String {
    format!(
        "https://dict.youdao.com/jsonapi?jsonversion=2&q={}&dicts={DICTS}",
        encoded(q.trim())
    )
}

/// Where the sound of a word is. Some are MP3 and some WAV, and the server calls both `audio/mpeg`.
pub fn voice(word: &str, accent: Accent) -> String {
    let kind = match accent {
        Accent::Uk => 1,
        Accent::Us => 2,
    };
    format!(
        "https://dict.youdao.com/dictvoice?audio={}&type={kind}",
        encoded(word.trim())
    )
}

/// What an answer says. A word Youdao does not have is an empty [`Found`].
pub fn read(body: &[u8]) -> Result<Found, Odd> {
    if body.len() > BODY {
        return Err(Odd);
    }
    let answer: Value = serde_json::from_slice(body).map_err(|_| Odd)?;
    let input = clean(answer["input"].as_str().ok_or(Odd)?, TERM);
    let examples = examples(&answer["blng_sents_part"]["sentence-pair"]);
    let (entry, english, understood) = if has_chinese(&input) {
        let (english, read) = english(&answer, &input);
        let understood = read || !english.is_empty();
        (None, english, understood)
    } else {
        let entry = entry(&answer["ec"], &input).or_else(|| from_web(&answer["web_trans"], &input));
        let understood = entry.is_some() || answer["ec"].is_null();
        (entry, Vec::new(), understood)
    };
    // It has the word, but not in a form this can read: that is not the same as not having it.
    if !understood && examples.is_empty() {
        return Err(Odd);
    }
    Ok(Found {
        entry,
        english,
        examples,
    })
}

fn entry(ec: &Value, input: &str) -> Option<Entry> {
    let word = list(&ec["word"]).next()?;
    let mut senses = Vec::new();
    let mut names = Vec::new();
    for l in translations(word) {
        let whole = clean(&text(&l["i"]), TEXT);
        let (part, meaning) = split_part(&whole);
        let part = if part.is_empty() {
            clean(l["pos"].as_str().unwrap_or_default(), TERM)
        } else {
            part.to_owned()
        };
        let kept = without_names(meaning);
        let (to, text) = if kept.is_empty() {
            (&mut names, meaning)
        } else {
            (&mut senses, kept)
        };
        let sense = Sense {
            part,
            text: text.to_owned(),
        };
        if !text.is_empty() && !to.contains(&sense) {
            to.push(sense);
        }
    }
    // A name is worth showing only where the word is nothing else.
    let mut senses = if senses.is_empty() { names } else { senses };
    if senses.is_empty() {
        return None;
    }
    senses.truncate(SENSES);
    let head =
        Some(clean(&text(&word["return-phrase"]["l"]["i"]), TERM)).filter(|head| !head.is_empty());
    let head = head.unwrap_or_else(|| input.to_owned());
    let form = (head.to_lowercase() != input.to_lowercase()).then(|| input.to_owned());
    Some(Entry {
        word: head,
        form,
        uk: phone(&word["ukphone"]),
        us: phone(&word["usphone"]),
        senses,
    })
}

/// A new word is often on the web before it is in the dictionary.
fn from_web(web: &Value, input: &str) -> Option<Entry> {
    let mut meanings: Vec<String> = Vec::new();
    for item in list(&web["web-translation"]) {
        if clean(&text(&item["key"]), TERM).to_lowercase() != input.to_lowercase() {
            continue;
        }
        for meaning in list(&item["trans"]).map(|t| clean(&text(&t["value"]), TERM)) {
            if has_chinese(&meaning) && meanings.len() < 4 && !meanings.contains(&meaning) {
                meanings.push(meaning);
            }
        }
    }
    let senses = vec![Sense {
        part: String::new(),
        text: meanings.join("；"),
    }];
    (!meanings.is_empty()).then(|| Entry {
        word: input.to_owned(),
        senses,
        ..Entry::default()
    })
}

/// The English for a Chinese expression, and whether the dictionaries that have it could be read.
///
/// A word scores with each source that gives it, more the nearer it is to the top: what they agree on comes first.
fn english(answer: &Value, input: &str) -> (Vec<Word>, bool) {
    let mut ranked = Ranked::default();
    let mut understood = answer["ce"].is_null() && answer["ce_new"].is_null();
    for (dictionary, best) in [("ce", 10), ("ce_new", 8)] {
        let mut place = 0;
        for l in list(&answer[dictionary]["word"]).flat_map(translations) {
            let text = clean(&text(&l["i"]), TEXT);
            understood |= !text.is_empty();
            // `（姓氏） a surname`
            if text.contains("姓氏") {
                continue;
            }
            for word in without_brackets(&text).split([';', '；']) {
                place += i32::from(ranked.add(word, best - place));
            }
        }
    }
    // The web writes `Ubiquitous` for `ubiquitous`; it is a name only where the dictionaries have one.
    let common = !ranked.words.is_empty()
        && !ranked
            .words
            .iter()
            .any(|(word, _)| word.contains(char::is_uppercase));
    let (mut same, mut near) = (0, 0);
    for item in list(&answer["web_trans"]["web-translation"]) {
        let key = clean(&text(&item["key"]), TERM);
        let (place, best) = if key == input {
            (&mut same, 9)
        } else if stem(&key) == stem(input) {
            (&mut near, 5)
        } else {
            continue;
        };
        for value in list(&item["trans"]).map(|t| clean(&text(&t["value"]), TEXT)) {
            for word in without_brackets(&value).split([';', '；']) {
                *place += i32::from(ranked.add(&as_written(word, common), best - *place));
            }
        }
    }
    (ranked.best(), understood)
}

/// `Love Affair` is `love affair` where the expression is not a name; `TV` stays.
fn as_written(term: &str, common: bool) -> String {
    let titled = |word: &str| !word.chars().skip(1).any(char::is_uppercase);
    let word = |word: &str| {
        if common && titled(word) {
            word.to_lowercase()
        } else {
            word.to_owned()
        }
    };
    term.split(' ').map(word).collect::<Vec<_>>().join(" ")
}

#[derive(Default)]
struct Ranked {
    words: Vec<(String, i32)>,
    at: HashMap<String, usize>,
}

impl Ranked {
    /// Whether it was a word to give.
    fn add(&mut self, word: &str, score: i32) -> bool {
        let word =
            word.trim_matches(|c: char| c.is_whitespace() || matches!(c, ':' | ',' | '：' | '，'));
        if !is_term(word) {
            return false;
        }
        let score = score.max(1);
        let at = *self
            .at
            .entry(word.to_lowercase())
            .or_insert(self.words.len());
        match self.words.get_mut(at) {
            Some((kept, total)) => {
                *total += score;
                // The web writes `Everywhere` for `everywhere`.
                if word.chars().filter(|c| c.is_uppercase()).count()
                    < kept.chars().filter(|c| c.is_uppercase()).count()
                {
                    *kept = word.to_owned();
                }
            }
            None => self.words.push((word.to_owned(), score)),
        }
        true
    }

    fn best(mut self) -> Vec<Word> {
        self.words.sort_by_key(|(_, score)| -score);
        self.words
            .into_iter()
            .take(ENGLISH)
            .map(|(word, _)| Word {
                word,
                meaning: String::new(),
            })
            .collect()
    }
}

/// Whether this is an English word or a short phrase, and not a sentence or a note.
fn is_term(word: &str) -> bool {
    const SUBJECTS: [&str; 10] = [
        "i", "you", "he", "she", "it", "we", "they", "there", "this", "that",
    ];
    const VERBS: [&str; 5] = ["is", "are", "am", "was", "were"];
    let usual = |c: char| {
        (c.is_alphabetic() && c < '\u{250}') || c.is_ascii_digit() || " -'’.&/+".contains(c)
    };
    if !(2..=40).contains(&word.chars().count())
        || !word.chars().all(usual)
        || !word.contains(|c: char| c.is_alphabetic())
        // `ubiquitous a. appearing or existing everywhere`
        || (word.contains('.') && word.contains(' '))
    {
        return false;
    }
    let lower = word.to_lowercase();
    let words: Vec<&str> = lower.split(' ').collect();
    let subject = words[0].split(['\'', '’']).next().unwrap_or_default();
    words.len() <= 5
        && (words.len() == 1 || !SUBJECTS.contains(&subject))
        && !words.iter().skip(1).any(|word| VERBS.contains(word))
}

fn examples(pairs: &Value) -> Vec<Example> {
    let mut found: Vec<Example> = Vec::new();
    for pair in list(pairs) {
        let said = ["sentence", "sentence-eng"].map(|key| clean(&text(&pair[key]), TEXT));
        let said = said
            .into_iter()
            .find(|said| !said.is_empty())
            .unwrap_or_default();
        let translated = clean(&text(&pair["sentence-translation"]), TEXT);
        // `sentence` is in the language that was asked in.
        let (english, chinese) = if has_chinese(&said) {
            (translated, said)
        } else {
            (said, translated)
        };
        let fits = |text: &str| !text.is_empty() && text.chars().count() <= SENTENCE;
        if fits(&english)
            && fits(&chinese)
            && has_chinese(&chinese)
            && !has_chinese(&english)
            && !found
                .iter()
                .any(|other| other.english.eq_ignore_ascii_case(&english))
        {
            found.push(Example { english, chinese });
        }
    }
    found.sort_by_key(|example| (!is_whole(&example.english), example.english.chars().count()));
    found.truncate(EXAMPLES);
    found
}

/// Whether a sentence has its beginning and its end.
fn is_whole(sentence: &str) -> bool {
    let quotes = ['"', '\'', '“', '”', '‘', '’', ')', '('];
    let bare = sentence.trim_matches(quotes);
    bare.starts_with(|c: char| c.is_uppercase() || c.is_numeric())
        && bare.ends_with(['.', '!', '?'])
}

/// The `l` of each translation: `trs[].tr[].l`.
fn translations(word: &Value) -> impl Iterator<Item = &Value> {
    list(&word["trs"])
        .flat_map(|trs| list(&trs["tr"]))
        .map(|tr| &tr["l"])
}

/// The entries of a list; what is not a list is one entry.
fn list(value: &Value) -> impl Iterator<Item = &Value> {
    let entries = match value {
        Value::Null => &[],
        Value::Array(entries) => entries.as_slice(),
        one => std::slice::from_ref(one),
    };
    entries.iter().take(LIST)
}

/// The text of a value: a string, a link's `#text`, or a list of these, whose spaces are entries of their own.
fn text(value: &Value) -> String {
    let piece = |value: &Value| {
        value
            .as_str()
            .or_else(|| value["#text"].as_str())
            .unwrap_or_default()
            .to_owned()
    };
    list(value).map(piece).collect()
}

/// `adj. 普遍存在的` is `adj.` and `普遍存在的`; `vt. & vi. 去` is `vt. & vi.` and `去`.
fn split_part(text: &str) -> (&str, &str) {
    const PARTS: [&str; 27] = [
        "n", "v", "vt", "vi", "adj", "adv", "a", "ad", "prep", "conj", "pron", "int", "interj",
        "num", "art", "abbr", "aux", "det", "pl", "na", "modal", "phr", "pref", "suf", "comb",
        "link", "excl",
    ];
    let mut end = 0;
    loop {
        let rest = text[end..].trim_start_matches([' ', '&', '/', ',']);
        let Some((name, after)) = rest.split_once('.') else {
            break;
        };
        if !PARTS.contains(&name) {
            break;
        }
        end = text.len() - after.len();
    }
    (&text[..end], text[end..].trim())
}

/// A meaning up to where it goes over to the people of that name: `（Went）人名，又译（德、匈、荷）文特、（英）温特`.
fn without_names(text: &str) -> &str {
    let starts = std::iter::once(0).chain(
        text.match_indices(['；', ';'])
            .map(|(at, mark)| at + mark.len()),
    );
    for start in starts {
        let clause = &text[start..];
        let clause = clause.split(['；', ';']).next().unwrap_or_default().trim();
        let named = clause
            .strip_prefix(['（', '('])
            .and_then(|rest| rest.split(['）', ')']).next())
            .is_some_and(|inside| {
                inside == "人名"
                    || (inside.starts_with(char::is_uppercase) && clause.contains("人名"))
            });
        if named || clause.starts_with("【名】") {
            return text[..start].trim_end_matches([' ', '；', ';']);
        }
    }
    text
}

/// The first way to say it. There may be several: `juːˈbɪkwɪtəs; juːˈbɪkwətəs`.
fn phone(value: &Value) -> String {
    let all = clean(value.as_str().unwrap_or_default(), TERM);
    let first = all.split([';', '；']).next().unwrap_or_default();
    first
        .trim_matches(|c: char| c.is_whitespace() || matches!(c, '/' | '[' | ']'))
        .to_owned()
}

/// `无处不在的` is asked for as `无处不在`.
fn stem(key: &str) -> &str {
    key.strip_suffix(['的', '地', '性'])
        .filter(|stem| stem.chars().nth(1).is_some())
        .unwrap_or(key)
}

fn has_chinese(text: &str) -> bool {
    text.contains(terms::han)
}

/// `（喜欢； 爱好） like; be fond of` is `like; be fond of`, `{数} idempotent` is `idempotent`.
fn without_brackets(text: &str) -> String {
    let mut depth = 0usize;
    let outside = text.chars().filter(|c| match c {
        '(' | '[' | '{' | '（' | '［' | '【' | '〔' => {
            depth += 1;
            false
        }
        ')' | ']' | '}' | '）' | '］' | '】' | '〕' => {
            depth = depth.saturating_sub(1);
            false
        }
        _ => depth == 0,
    });
    let outside: String = outside.collect();
    outside.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// One line of plain text of at most `most` characters: no tags, no entities, nothing that cannot be seen.
fn clean(raw: &str, most: usize) -> String {
    let raw = &raw[..raw.floor_char_boundary(most * 8)];
    let plain = without_entities(&without_tags(raw));
    let seen = |c: &char| !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}');
    let plain: String = plain
        .chars()
        .filter(seen)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let line = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(most) {
        Some((end, _)) => line[..end].to_owned(),
        None => line,
    }
}

/// Only the tags there are: `<非正式>` is part of a meaning, `List<String>` of a sentence on code.
fn without_tags(text: &str) -> String {
    const TAGS: [&str; 14] = [
        "b", "i", "u", "em", "strong", "span", "a", "p", "br", "sub", "sup", "font", "self", "div",
    ];
    let mut plain = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('<') {
        plain.push_str(&rest[..at]);
        rest = &rest[at..];
        let inside = rest[1..].trim_start_matches('/');
        let name = inside
            .split(|c: char| !c.is_ascii_alphanumeric())
            .next()
            .unwrap_or_default();
        let ends = inside[name.len()..].starts_with(['>', ' ', '/']);
        let close = rest.bytes().take(300).position(|byte| byte == b'>');
        match close {
            Some(close) if ends && TAGS.iter().any(|tag| tag.eq_ignore_ascii_case(name)) => {
                if name.eq_ignore_ascii_case("br") {
                    plain.push(' ');
                }
                rest = &rest[close + 1..];
            }
            _ => {
                plain.push('<');
                rest = &rest[1..];
            }
        }
    }
    plain + rest
}

fn without_entities(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        plain.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        let end = rest.bytes().take(10).position(|byte| byte == b';');
        match end.and_then(|end| Some((end, entity(&rest[..end])?))) {
            Some((end, c)) => {
                plain.push(c);
                rest = &rest[end + 1..];
            }
            None => plain.push('&'),
        }
    }
    plain + rest
}

fn entity(name: &str) -> Option<char> {
    if let Some(number) = name.strip_prefix('#') {
        let code = match number.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16),
            None => number.parse(),
        };
        return char::from_u32(code.ok()?);
    }
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => ' ',
        "hellip" => '…',
        "mdash" => '—',
        "ndash" => '–',
        "lsquo" => '‘',
        "rsquo" => '’',
        "ldquo" => '“',
        "rdquo" => '”',
        _ => return None,
    })
}

/// `text` as it stands in an address.
pub(crate) fn encoded(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const UBIQUITOUS: &[u8] = include_bytes!("../testdata/youdao/ubiquitous.json");
    const WENT: &[u8] = include_bytes!("../testdata/youdao/went.json");
    const DEEPFAKE: &[u8] = include_bytes!("../testdata/youdao/deepfake.json");
    const GIVE_UP: &[u8] = include_bytes!("../testdata/youdao/give-up.json");
    const EVERYWHERE: &[u8] = include_bytes!("../testdata/youdao/zh-everywhere.json");
    const IDEMPOTENT: &[u8] = include_bytes!("../testdata/youdao/zh-idempotent.json");
    const LOVE: &[u8] = include_bytes!("../testdata/youdao/zh-love.json");
    const NOTHING: &[u8] = include_bytes!("../testdata/youdao/nothing.json");

    fn of(value: Value) -> Result<Found, Odd> {
        read(value.to_string().as_bytes())
    }

    fn sense(part: &str, text: &str) -> Sense {
        Sense {
            part: part.into(),
            text: text.into(),
        }
    }

    fn english_of(body: &[u8]) -> Vec<String> {
        let found = read(body).unwrap();
        assert_eq!(found.entry, None);
        assert!(found.english.iter().all(|word| word.meaning.is_empty()));
        found.english.into_iter().map(|word| word.word).collect()
    }

    /// The senses `ec` gives for these lines.
    fn senses(lines: &[&str]) -> Vec<Sense> {
        let trs: Vec<Value> = lines
            .iter()
            .map(|line| json!({"tr": [{"l": {"i": [line]}}]}))
            .collect();
        of(json!({"input": "x", "ec": {"word": [{"trs": trs}]}}))
            .unwrap()
            .entry
            .unwrap()
            .senses
    }

    #[test]
    fn a_word_has_its_sound_its_meanings_and_examples() {
        let found = read(UBIQUITOUS).unwrap();
        let entry = found.entry.unwrap();
        assert_eq!((entry.word.as_str(), entry.form), ("ubiquitous", None));
        assert_eq!(
            (entry.uk.as_str(), entry.us.as_str()),
            ("juːˈbɪkwɪtəs", "juːˈbɪkwɪtəs")
        );
        assert_eq!(entry.senses, [sense("adj.", "普遍存在的，无所不在的")]);
        assert!(found.english.is_empty());
        assert_eq!(found.examples.len(), 3);
        assert_eq!(
            found.examples[0],
            Example {
                english: "The ubiquitous nature of E-mail makes it a simple and useful means of feedback.".into(),
                chinese: "电子邮件非常普遍，这让它成为了一种简单实用的反馈手段。".into(),
            }
        );
    }

    #[test]
    fn people_of_that_name_are_left_out() {
        let entry = read(WENT).unwrap().entry.unwrap();
        assert_eq!(entry.senses.len(), 1);
        assert!(entry.senses[0].text.starts_with("去，过去（go 的过去式）"));

        assert_eq!(
            senses(&["n. 云杉；（Spruce）人名；（英）斯普鲁斯"]),
            [sense("n.", "云杉")]
        );
        assert_eq!(
            senses(&["n. 玫瑰", "【名】 （Rose）（英）罗斯（人名）"]),
            [sense("n.", "玫瑰")]
        );
        // The word for a name is not a name.
        assert_eq!(
            senses(&["n. （姓之外的）人名，教名"]),
            [sense("n.", "（姓之外的）人名，教名")]
        );
        // Nothing else is known of it.
        assert_eq!(
            senses(&["n. （Kowalski）人名；（波）科瓦尔斯基"]),
            [sense("n.", "（Kowalski）人名；（波）科瓦尔斯基")]
        );
    }

    #[test]
    fn a_phrase_may_have_only_one_sound() {
        let found = read(GIVE_UP).unwrap();
        let entry = found.entry.unwrap();
        assert_eq!(
            (entry.word.as_str(), entry.uk.as_str(), entry.us.as_str()),
            ("give up", "", "ɡɪv ʌp")
        );
        assert_eq!(entry.senses[0].part, "v.");
        assert_eq!(found.examples[0].english, "This time I won't give up!");
    }

    #[test]
    fn a_new_word_is_read_from_the_web() {
        let entry = read(DEEPFAKE).unwrap().entry.unwrap();
        assert_eq!(
            entry.senses,
            [sense("v.", "深度伪造"), sense("n.", "深度伪造")]
        );

        // As it is before the dictionary has it.
        let mut answer: Value = serde_json::from_slice(DEEPFAKE).unwrap();
        answer.as_object_mut().unwrap().remove("ec");
        let entry = of(answer).unwrap().entry.unwrap();
        assert_eq!(entry.word, "deepfake");
        assert_eq!(entry.senses, [sense("", "深度伪造；深度虚假")]);

        // What the web has on other expressions is not about this one.
        let web = json!({"web-translation": [{"key": "Never give up", "trans": [{"value": "永不言弃"}]}]});
        assert_eq!(
            of(json!({"input": "give", "web_trans": web})),
            Ok(Found::default())
        );
    }

    #[test]
    fn english_is_ranked_by_how_many_give_it() {
        assert_eq!(
            english_of(EVERYWHERE),
            [
                "everywhere",
                "ubiquitous",
                "ubiquity",
                "anywhere",
                "pervasiveness",
                "omnipresent",
                "pervasive"
            ]
        );
        assert_eq!(english_of(IDEMPOTENT), ["idempotent", "idempotence"]);
        let love = english_of(LOVE);
        assert_eq!(love.len(), ENGLISH);
        assert_eq!(love[..4], ["love", "affection", "like", "be fond of"]);
        assert!(!love.contains(&"a surname".into()));
        assert!(read(EVERYWHERE)
            .unwrap()
            .examples
            .iter()
            .all(|e| !has_chinese(&e.english) && has_chinese(&e.chinese)));
    }

    #[test]
    fn a_name_keeps_its_capitals() {
        let web = |key: &str, values: &[&str]| {
            let trans: Vec<Value> = values.iter().map(|value| json!({"value": value})).collect();
            json!({"web-translation": [{"key": key, "trans": trans}]})
        };
        let ce = |word: &str| json!({"word": [{"trs": [{"tr": [{"l": {"i": ["", {"#text": word}]}}]}]}]});
        let words = |answer: Value| english_of(answer.to_string().as_bytes());
        let edinburgh = json!({"input": "爱丁堡", "web_trans": web("爱丁堡", &["Edinburgh"])});
        assert_eq!(words(edinburgh), ["Edinburgh"]);
        let china = json!({"input": "中国", "ce": ce("China"), "web_trans": web("中国", &["China", "PRC"])});
        assert_eq!(words(china), ["China", "PRC"]);
        let television = json!({"input": "电视", "ce": ce("television"), "web_trans": web("电视", &["TV", "Television Set"])});
        assert_eq!(words(television), ["television", "TV", "television set"]);
    }

    #[test]
    fn a_sentence_is_not_a_word_for_it() {
        for word in [
            "take good care of",
            "be in the habit of",
            "state-of-the-art",
            "naïve",
            "U.S.",
            "it",
            "R&D",
        ] {
            assert!(is_term(word), "{word}");
        }
        for word in [
            "",
            "x",
            "123",
            "love 爱",
            "I'm still there everywhere",
            "i am every where",
            "Love is everywhere",
            "Iron rusts easily.",
            "ubiquitous a. appearing or existing everywhere",
            "one two three four five six",
            "What?",
            "love, affection",
        ] {
            assert!(!is_term(word), "{word}");
        }
    }

    #[test]
    fn a_word_it_does_not_have_is_no_error() {
        assert_eq!(read(NOTHING), Ok(Found::default()));
        assert_eq!(
            of(json!({"input": "没有这个", "meta": {}})),
            Ok(Found::default())
        );
    }

    #[test]
    fn what_is_not_an_answer_is_odd() {
        for body in [
            "",
            "<html>sign in</html>",
            "null",
            "[]",
            "3",
            "{}",
            r#"{"input":5}"#,
            r#"{"input":"go""#,
        ] {
            assert_eq!(read(body.as_bytes()), Err(Odd), "{body}");
        }
        assert_eq!(read(b"{\"input\":\"\xff\"}"), Err(Odd));
        // The word is there in a form that has changed.
        assert_eq!(
            of(json!({"input": "go", "ec": {"entries": ["去"]}})),
            Err(Odd)
        );
        assert_eq!(
            of(json!({"input": "爱", "ce": {"entries": ["love"]}})),
            Err(Odd)
        );
    }

    #[test]
    fn nothing_in_an_answer_stops_it() {
        let deep = |depth: usize| {
            format!(
                r#"{{"input":"go","ec":{}{}}}"#,
                "[".repeat(depth),
                "]".repeat(depth)
            )
        };
        for depth in [100, 100_000] {
            assert_eq!(read(deep(depth).as_bytes()), Err(Odd));
        }
        assert_eq!(read(&vec![b' '; BODY + 1]), Err(Odd));

        // Every value of real answers in turn, as every other type.
        let others = [
            json!(null),
            json!(true),
            json!(-1.5),
            json!(""),
            json!("；.&<b"),
            json!([]),
            json!([[], {}]),
            json!({}),
        ];
        for body in [
            UBIQUITOUS, WENT, DEEPFAKE, GIVE_UP, EVERYWHERE, IDEMPOTENT, LOVE,
        ] {
            let answer: Value = serde_json::from_slice(body).unwrap();
            let mut paths = Vec::new();
            every_path(&answer, String::new(), &mut paths);
            for path in paths {
                for other in &others {
                    let mut changed = answer.clone();
                    *changed.pointer_mut(&path).unwrap() = other.clone();
                    let _ = of(changed);
                }
            }
        }

        // The slow ways to be long.
        for piece in ["<b ", "&amp", "；（", "爱<", "n.", "((", "e\u{301}"] {
            let long = piece.repeat(200_000);
            let ec = json!({"word": [{"usphone": long, "trs": [{"tr": [{"l": {"i": [long]}}]}]}]});
            if let Ok(found) = of(json!({"input": "go", "ec": ec})) {
                assert!(found.entry.unwrap().senses[0].text.chars().count() <= TEXT);
            }
            let _ = of(json!({"input": "爱", "ce": ec}));
        }
        let many = vec![json!({"tr": [{"l": {"i": ["n. 一"]}}]}); 20_000];
        assert_eq!(
            of(json!({"input": "x", "ec": {"word": [{"trs": many}]}}))
                .unwrap()
                .entry
                .unwrap()
                .senses
                .len(),
            1
        );
    }

    fn every_path(value: &Value, at: String, paths: &mut Vec<String>) {
        match value {
            Value::Array(list) => list
                .iter()
                .enumerate()
                .for_each(|(i, v)| every_path(v, format!("{at}/{i}"), paths)),
            Value::Object(map) => map
                .iter()
                .for_each(|(key, v)| every_path(v, format!("{at}/{key}"), paths)),
            _ => {}
        }
        paths.push(at);
    }

    #[test]
    fn a_form_goes_with_its_word() {
        let ec = |head: &str| json!({"word": {"return-phrase": {"l": {"i": head}}, "trs": {"tr": {"l": {"i": "v. 去"}}}}});
        let entry = of(json!({"input": "goes", "ec": ec("go")}))
            .unwrap()
            .entry
            .unwrap();
        assert_eq!(
            (entry.word.as_str(), entry.form.as_deref()),
            ("go", Some("goes"))
        );
        let entry = of(json!({"input": "china", "ec": ec("China")}))
            .unwrap()
            .entry
            .unwrap();
        assert_eq!((entry.word.as_str(), entry.form), ("China", None));
    }

    #[test]
    fn the_part_of_speech_is_its_own() {
        assert_eq!(split_part("adj. 普遍的"), ("adj.", "普遍的"));
        assert_eq!(split_part("vt. & vi. 去"), ("vt. & vi.", "去"));
        assert_eq!(split_part("n.去"), ("n.", "去"));
        assert_eq!(split_part("etc. 等等"), ("", "etc. 等等"));
        assert_eq!(split_part("去"), ("", "去"));
    }

    #[test]
    fn what_only_the_web_has_is_read_though_the_dictionary_has_nothing() {
        for input in ["氛围编程", "〇", "々"] {
            let web =
                json!({"web-translation": [{"key": input, "trans": [{"value": "vibe coding"}]}]});
            let found = of(json!({"input": input, "ce": {"word": []}, "web_trans": web})).unwrap();
            assert_eq!(found.english[0].word, "vibe coding", "{input}");
        }
    }

    #[test]
    fn text_is_plain() {
        assert_eq!(
            clean(
                "It&#39;s <b>so</b> &quot;R&amp;D&quot;\r\n&lt;b&gt; &#x4e2d;",
                99
            ),
            "It's so \"R&D\" <b> 中"
        );
        assert_eq!(
            clean("<非正式>说 List<String> a < b & c &nope; &#xD800;", 99),
            "<非正式>说 List<String> a < b & c &nope; &#xD800;"
        );
        assert_eq!(
            clean("a\u{202e}b\u{0}c<br/>d<span class=\"x\">e", 99),
            "ab c de"
        );
        assert_eq!(clean("爱爱爱", 2), "爱爱");
    }

    #[test]
    fn examples_are_whole_short_and_once() {
        let pair = |english: &str, chinese: &str| json!({"sentence": english, "sentence-translation": chinese});
        let pairs = json!([
            pair("going, going", "走了"),
            pair("They will go to the sea.", "他们要去海边。"),
            pair("they will go to the sea.", "他们会去海边。"),
            {"sentence-eng": "Let&#39;s <b>go</b>!", "sentence-translation": "走吧！"},
            pair("Go on.", "Go on."),
            pair("\"Go!\" he said.", "“走！”他说。"),
            pair("Go away.", ""),
        ]);
        let found =
            of(json!({"input": "go", "blng_sents_part": {"sentence-pair": pairs}})).unwrap();
        let english: Vec<&str> = found.examples.iter().map(|e| e.english.as_str()).collect();
        assert_eq!(
            english,
            ["Let's go!", "\"Go!\" he said.", "They will go to the sea."]
        );
    }

    #[test]
    fn addresses_are_encoded() {
        let asked = url(" 爱 & go?q=1#/+ ");
        assert!(asked.starts_with(
            "https://dict.youdao.com/jsonapi?jsonversion=2&q=%E7%88%B1%20%26%20go%3Fq%3D1%23%2F%2B&dicts=%7B%22"
        ));
        assert!(asked.ends_with("%22%5D%5D%7D"));
        assert!(!asked.contains(' '));
        assert_eq!(
            voice("give up", Accent::Uk),
            "https://dict.youdao.com/dictvoice?audio=give%20up&type=1"
        );
        assert_eq!(
            voice("don't", Accent::Us),
            "https://dict.youdao.com/dictvoice?audio=don%27t&type=2"
        );
    }
}
