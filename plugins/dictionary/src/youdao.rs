//! Youdao's dictionary: the addresses to ask, and what its answers say.
//!
//! The interface is not a public one, so its form is only what its answers have shown: every part of one may be
//! missing or of another type, and what cannot be read is passed over.
//!
//! One language: what the site answers with, in its own Chinese, and how it is read.

use std::collections::HashMap;

use serde_json::Value;

use crate::japanese::{self, kana};
use crate::kinds::{Accent, Entry, Example, Found, Lang, Sense, Term, Tongue, Voice, Word};
use crate::terms;

/// The answer is not one of Youdao's, or its form has changed.
#[derive(Debug, PartialEq, Eq)]
pub struct Odd;

/// `{"count":5,"dicts":[["ec","ce","ce_new","web_trans","blng_sents_part"]]}`: only what [`read`] reads. Without it
/// the answer for `go` is 717 KB; with it, 8 KB.
const DICTS: &str = "%7B%22count%22%3A5%2C%22dicts%22%3A%5B%5B%22ec%22%2C%22ce%22%2C%22ce_new%22%2C%22web_trans%22%2C\
                     %22blng_sents_part%22%5D%5D%7D";
/// `{"count":7,"dicts":[["newjc","jc","newcj","cj","web_trans","blng_sents_part"]]}`: the same for Japanese.
const JAPANESE: &str =
    "%7B%22count%22%3A7%2C%22dicts%22%3A%5B%5B%22newjc%22%2C%22jc%22%2C%22newcj%22%2C%22cj%22%2C\
                        %22web_trans%22%2C%22blng_sents_part%22%5D%5D%7D";
/// The largest answer read. All of Youdao's dictionaries on a common word are under half of it.
const BODY: usize = 2 << 20;
const EXAMPLES: usize = 3;
const WORDS: usize = 8;
const SENSES: usize = 12;
/// The most entries of one list that are looked at.
const LIST: usize = 50;
/// In characters.
const TERM: usize = 100;
const TEXT: usize = 1000;
const SENTENCE: usize = 300;

/// Where the answer for a word or an expression is.
pub fn url(term: &Term) -> String {
    let q = encoded(term.text.trim());
    match term.tongue {
        Tongue::English | Tongue::Chinese => {
            format!("https://dict.youdao.com/jsonapi?jsonversion=2&q={q}&dicts={DICTS}")
        }
        Tongue::Japanese => {
            format!("https://dict.youdao.com/jsonapi?jsonversion=2&le=ja&q={q}&dicts={JAPANESE}")
        }
    }
}

/// Where the sound of a word is, or of the kana of a Japanese one. Some are MP3 and some WAV, and the server calls both
/// `audio/mpeg`.
pub fn voice(word: &str, voice: Voice) -> String {
    let kind = match voice {
        Voice::English(Accent::Uk) => "type=1",
        Voice::English(Accent::Us) => "type=2",
        Voice::Japanese => "le=jap",
        Voice::Chinese => "le=zh",
    };
    format!(
        "https://dict.youdao.com/dictvoice?audio={}&{kind}",
        encoded(word.trim())
    )
}

/// What an answer to [`url`] says. A word Youdao does not have is an empty [`Found`].
pub fn read(body: &[u8], tongue: Tongue) -> Result<Found, Odd> {
    if body.len() > BODY {
        return Err(Odd);
    }
    let answer: Value = serde_json::from_slice(body).map_err(|_| Odd)?;
    let input = clean(answer["input"].as_str().ok_or(Odd)?, TERM);
    if tongue == Tongue::Japanese {
        return japanese(&answer, &input);
    }
    let examples = examples(&answer["blng_sents_part"]["sentence-pair"]);
    let (entry, words, understood) = if has_chinese(&input) {
        let (words, read) = english(&answer, &input);
        let understood = read || !words.is_empty();
        (None, words, understood)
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
        words,
        examples,
    })
}

/// 角 is a word in both languages, and there is one answer for both: it has the word itself and the words for it.
fn japanese(answer: &Value, input: &str) -> Result<Found, Odd> {
    let web = &answer["web_trans"];
    let entry = japanese_entry(answer, input);
    let entry = entry.or_else(|| {
        // What Youdao has on 学习 in Chinese is no meaning of a Japanese word.
        let entry = from_web(web, input).filter(|_| input.contains(kana))?;
        let tongue = Tongue::Japanese;
        Some(Entry { tongue, ..entry })
    });
    let words = if input.contains(kana) {
        Vec::new()
    } else {
        japanese_words(answer, input)
    };
    let word = entry.as_ref().map_or(input, |e| &e.word);
    let examples = japanese_examples(answer, input, word);
    let none = ["newjc", "jc", "newcj", "cj"]
        .iter()
        .all(|name| answer[name].is_null());
    if !none && entry.is_none() && words.is_empty() && examples.is_empty() {
        return Err(Odd);
    }
    Ok(Found {
        entry,
        words,
        examples,
    })
}

fn japanese_entry(answer: &Value, input: &str) -> Option<Entry> {
    let mut entry = Entry::default();
    let mut add = |part: String, text: String| {
        let text = text.trim_end_matches(['。', '．']).trim();
        // What it says of the form, and where it sends one: `『食べました』是『食べる』的ます过去形。`
        let quotes = ['「', '『', '“', '（', '(', '《', '〈'];
        let remark =
            text.starts_with(['『', '⇒', '→']) || text.contains(kana) && !text.contains(quotes);
        let sense = Sense {
            part,
            text: text.into(),
        };
        if !text.is_empty() && !remark && !entry.senses.contains(&sense) {
            entry.senses.push(sense);
        }
    };
    let mut head = "";
    for word in list(&answer["newjc"]["word"]).take(1) {
        entry.kana = clean(&text(&word["head"]["pjm"]), TERM);
        entry.tone = tone(&text(&word["head"]["tone"]));
        head = word["head"]["hw"].as_str().unwrap_or_default();
        for sense in list(&word["sense"]) {
            let part = japanese_part(sense["cx"].as_str().unwrap_or_default());
            for phrase in list(&sense["phrList"]) {
                add(part.clone(), clean(&text(&phrase["jmsy"]), TEXT));
            }
        }
    }
    if head.is_empty() {
        for word in list(&answer["jc"]["word"]).take(1) {
            for trs in list(&word["trs"]) {
                let part = clean(trs["pos"].as_str().unwrap_or_default(), TERM);
                for tr in list(&trs["tr"]) {
                    add(part.clone(), clean(&text(&tr["l"]["i"]), TEXT));
                }
            }
        }
    }
    if entry.senses.is_empty() {
        return None;
    }
    entry.senses.truncate(SENSES);
    let head = Some(clean(head, TERM)).filter(|head| !head.is_empty());
    entry.word = head.unwrap_or_else(|| input.to_owned());
    let same = entry.word == input || entry.kana == input;
    entry.form = (!same).then(|| input.to_owned());
    // It writes すまほ over スマホ.
    if !entry.word.contains(terms::han) {
        entry.kana.clone_from(&entry.word);
    }
    entry.tongue = Tongue::Japanese;
    Some(entry)
}

/// `⓪` is 0 and `②` is 2. Of more than one the first.
fn tone(mark: &str) -> String {
    let number = mark.chars().find_map(|c| match c {
        '⓪' => Some(0),
        '①'..='⑳' => Some(c as u32 - '①' as u32 + 1),
        _ => c.to_digit(10),
    });
    number.map(|n| n.to_string()).unwrap_or_default()
}

/// `他动词・一段/二类` is `他一`, as the words here have it.
fn japanese_part(name: &str) -> String {
    let name = name.split(['/', ' ', '／']).next().unwrap_or_default();
    if let Some((verb, row)) = name.split_once("动词・") {
        let row = row.chars().next().map(String::from).unwrap_or_default();
        return clean(&format!("{verb}{row}"), 4);
    }
    let short = match name {
        "名词" => "名",
        "形容词" => "形",
        "形容动词" => "形动",
        "副词" => "副",
        "代词" => "代",
        "感叹词" | "叹词" => "感",
        "接续词" => "接续",
        "连体词" => "连体",
        "数词" => "数",
        "量词" => "量",
        "助词" => "助",
        "助动词" => "助动",
        "接头词" => "接头",
        "接尾词" => "接尾",
        "惯用语" | "惯用句" => "惯用",
        _ => name,
    };
    clean(short, 6)
}

/// The Japanese for a Chinese expression.
///
/// `cj` is a book and has the best. `newcj` and the web have every word that somebody once put against the expression, so from
/// them comes only what the words here say means the same, unless there is nothing else.
fn japanese_words(answer: &Value, input: &str) -> Vec<Word> {
    let mut all: Vec<(String, i32)> = Vec::new();
    let mut rest = Vec::new();
    let mut add = |text: &str, score: i32, sure: bool| {
        let Some((word, known)) = japanese_term(text) else {
            return;
        };
        let means = |entry: &Entry| entry.senses.iter().any(|s| s.text.contains(input));
        let there = all.iter_mut().find(|(other, _)| *other == word);
        let score = score.max(1);
        if let Some((_, total)) = there {
            *total += score;
        } else if sure || known.as_ref().is_some_and(means) {
            all.push((word, score + if known.is_some() { 5 } else { 0 }));
        } else if !rest.contains(&word) {
            rest.push(word);
        }
    };
    let mut place = 0;
    let book = list(&answer["cj"]["word"]).flat_map(translations);
    for l in book {
        for word in without_brackets(&clean(&text(&l["i"]), TEXT)).split(ENDS) {
            add(word, 10 - place, true);
            place += 1;
        }
    }
    let senses = list(&answer["newcj"]["word"]["sense"]);
    for (at, phrase) in senses.flat_map(|s| list(&s["phrList"])).enumerate() {
        let word = without_brackets(&clean(&text(&phrase["jmsy"]), TEXT));
        // Without a word on it in Chinese it is from a book too.
        let sure = phrase["jmsyT"].is_null();
        add(&word, 8 - 2 * at.min(4) as i32, sure);
    }
    for item in list(&answer["web_trans"]["web-translation"]) {
        if clean(&text(&item["key"]), TERM) == input {
            for (at, value) in list(&item["trans"]).enumerate() {
                let word = without_brackets(&clean(&text(&value["value"]), TEXT));
                add(&word, 5 - at.min(4) as i32, false);
            }
        }
    }
    all.sort_by_key(|(_, score)| -score);
    let mut words: Vec<String> = all.into_iter().map(|(word, _)| word).collect();
    if words.is_empty() {
        words = rest;
    }
    let word = |word| Word {
        word,
        meaning: String::new(),
    };
    words.into_iter().take(WORDS).map(word).collect()
}

const ENDS: [char; 8] = ['。', '；', ';', '，', ',', '、', '．', '/'];

/// A Japanese word as a dictionary has it, with what is here on it: `〈略〉携帯電話．` is 携帯電話, 好きだ is 好き, and がくしゅう 学習.
fn japanese_term(text: &str) -> Option<(String, Option<Entry>)> {
    let bare: String = text
        .chars()
        .filter(|c| !matches!(c, '·' | '・' | '．' | ' '))
        .collect();
    let bare = bare.rsplit('〉').next().unwrap_or_default();
    // Read so by a machine from a book.
    let bare = bare.replace("加滅", "加減").replace("ラツパ", "ラッパ");
    let bare = bare.trim_matches(|c: char| !c.is_alphanumeric());
    // Not off からだ, which is a word, and not off 死んだ, which is no word without it.
    let is_word = |text: &str| {
        japanese::look(text, Lang::Chinese)
            .iter()
            .any(|e| e.form.is_none())
    };
    let bare = (bare.strip_suffix('だ'))
        .filter(|less| !is_word(bare) && is_word(less))
        .unwrap_or(bare);
    let fits = |c: char| kana(c) || terms::han(c) || c.is_ascii_alphanumeric();
    let long = bare.chars().count();
    let japanese = |c: char| kana(c) || terms::han(c);
    if !(1..=15).contains(&long) || !bare.chars().all(fits) || !bare.contains(japanese) {
        return None;
    }
    let mut found = japanese::look(bare, Lang::Chinese);
    // More than one that sounds so: which is not known.
    let known = if found.len() == 1 { found.pop() } else { None };
    let Some(entry) = known else {
        // Longer than words are.
        return (long <= 8).then(|| (bare.into(), None));
    };
    let word = match bare.strip_suffix("する") {
        _ if entry.form.is_none() => entry.word.clone(),
        // ざんぎょうする is 残業する.
        Some(_) => format!("{}する", entry.word),
        None => bare.into(),
    };
    Some((word, Some(entry)))
}

/// The shortest that are whole, those of the exams and of the books among them.
///
/// Those with the word in them come before those that only have the same meaning.
fn japanese_examples(answer: &Value, input: &str, word: &str) -> Vec<Example> {
    let mut found: Vec<Example> = Vec::new();
    let mut add = |one: &Value, other: &Value| {
        let (one, other) = (clean(&text(one), TEXT), clean(&text(other), TEXT));
        let (text, chinese) = if one.contains(kana) {
            (one, other)
        } else {
            (other, one)
        };
        let fits = |text: &str| !text.is_empty() && text.chars().count() <= SENTENCE;
        let sides = text.contains(kana) && has_chinese(&chinese) && !chinese.contains(kana);
        if fits(&text) && fits(&chinese) && sides && found.iter().all(|other| other.text != text) {
            found.push(Example { text, chinese });
        }
    };
    for name in ["newjc", "newcj"] {
        for said in list(&answer[name]["ja_exam_sents"]["sents"]) {
            add(&said["sent"], &said["sentTrans"]);
        }
    }
    for pair in list(&answer["blng_sents_part"]["sentence-pair"]) {
        add(&pair["sentence"], &pair["sentence-translation"]);
    }
    let whole = |text: &str| {
        text.trim_end_matches(['」', '』', '）'])
            .ends_with(['。', '！', '？', '!', '?'])
    };
    // 食べ is in every form of 食べる.
    let stem = match word.char_indices().next_back() {
        Some((end, last)) if end > 0 && kana(last) => &word[..end],
        _ => word,
    };
    let has = |e: &Example| e.text.contains(stem) || e.chinese.contains(input);
    found.sort_by_key(|e| (!has(e), !whole(&e.text), e.text.chars().count()));
    found.truncate(EXAMPLES);
    found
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
        ..Entry::default()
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
            .take(WORDS)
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
        let (text, chinese) = if has_chinese(&said) {
            (translated, said)
        } else {
            (said, translated)
        };
        let fits = |text: &str| !text.is_empty() && text.chars().count() <= SENTENCE;
        if fits(&text)
            && fits(&chinese)
            && has_chinese(&chinese)
            && !has_chinese(&text)
            && !found
                .iter()
                .any(|other| other.text.eq_ignore_ascii_case(&text))
        {
            found.push(Example { text, chinese });
        }
    }
    found.sort_by_key(|example| (!is_whole(&example.text), example.text.chars().count()));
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
    const JA_LETTER: &[u8] = include_bytes!("../testdata/youdao/ja-letter.json");
    const JA_ATE: &[u8] = include_bytes!("../testdata/youdao/ja-ate.json");
    const JA_CORNER: &[u8] = include_bytes!("../testdata/youdao/ja-corner.json");
    const JA_NOTHING: &[u8] = include_bytes!("../testdata/youdao/ja-nothing.json");
    const ZH_LIKE: &[u8] = include_bytes!("../testdata/youdao/zh-ja-like.json");
    const ZH_STUDY: &[u8] = include_bytes!("../testdata/youdao/zh-ja-study.json");
    const ZH_OVERTIME: &[u8] = include_bytes!("../testdata/youdao/zh-ja-overtime.json");
    const ZH_PHONE: &[u8] = include_bytes!("../testdata/youdao/zh-ja-phone.json");
    const NOTHING: &[u8] = include_bytes!("../testdata/youdao/nothing.json");

    fn said(body: &[u8]) -> Result<Found, Odd> {
        read(body, Tongue::English)
    }

    fn of(value: Value) -> Result<Found, Odd> {
        said(value.to_string().as_bytes())
    }

    fn sense(part: &str, text: &str) -> Sense {
        Sense {
            part: part.into(),
            text: text.into(),
        }
    }

    fn english_of(body: &[u8]) -> Vec<String> {
        let found = said(body).unwrap();
        assert_eq!(found.entry, None);
        assert!(found.words.iter().all(|word| word.meaning.is_empty()));
        found.words.into_iter().map(|word| word.word).collect()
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
        let found = said(UBIQUITOUS).unwrap();
        let entry = found.entry.unwrap();
        assert_eq!((entry.word.as_str(), entry.form), ("ubiquitous", None));
        assert_eq!(
            (entry.uk.as_str(), entry.us.as_str()),
            ("juːˈbɪkwɪtəs", "juːˈbɪkwɪtəs")
        );
        assert_eq!(entry.senses, [sense("adj.", "普遍存在的，无所不在的")]);
        assert!(found.words.is_empty());
        assert_eq!(found.examples.len(), 3);
        assert_eq!(
            found.examples[0],
            Example {
                text: "The ubiquitous nature of E-mail makes it a simple and useful means of feedback.".into(),
                chinese: "电子邮件非常普遍，这让它成为了一种简单实用的反馈手段。".into(),
            }
        );
    }

    #[test]
    fn people_of_that_name_are_left_out() {
        let entry = said(WENT).unwrap().entry.unwrap();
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
        let found = said(GIVE_UP).unwrap();
        let entry = found.entry.unwrap();
        assert_eq!(
            (entry.word.as_str(), entry.uk.as_str(), entry.us.as_str()),
            ("give up", "", "ɡɪv ʌp")
        );
        assert_eq!(entry.senses[0].part, "v.");
        assert_eq!(found.examples[0].text, "This time I won't give up!");
    }

    #[test]
    fn a_new_word_is_read_from_the_web() {
        let entry = said(DEEPFAKE).unwrap().entry.unwrap();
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
        assert_eq!(love.len(), WORDS);
        assert_eq!(love[..4], ["love", "affection", "like", "be fond of"]);
        assert!(!love.contains(&"a surname".into()));
        assert!(said(EVERYWHERE)
            .unwrap()
            .examples
            .iter()
            .all(|e| !has_chinese(&e.text) && has_chinese(&e.chinese)));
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
        assert_eq!(said(NOTHING), Ok(Found::default()));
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
            assert_eq!(said(body.as_bytes()), Err(Odd), "{body}");
        }
        assert_eq!(said(b"{\"input\":\"\xff\"}"), Err(Odd));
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
            assert_eq!(said(deep(depth).as_bytes()), Err(Odd));
        }
        assert_eq!(said(&vec![b' '; BODY + 1]), Err(Odd));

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
            assert_eq!(found.words[0].word, "vibe coding", "{input}");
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
        let english: Vec<&str> = found.examples.iter().map(|e| e.text.as_str()).collect();
        assert_eq!(
            english,
            ["Let's go!", "\"Go!\" he said.", "They will go to the sea."]
        );
    }

    #[test]
    fn addresses_are_encoded() {
        let asked = url(&Term::new(" 爱 & go?q=1#/+ ", Tongue::English));
        assert!(asked.starts_with(
            "https://dict.youdao.com/jsonapi?jsonversion=2&q=%E7%88%B1%20%26%20go%3Fq%3D1%23%2F%2B&dicts=%7B%22"
        ));
        assert!(asked.ends_with("%22%5D%5D%7D"));
        assert!(!asked.contains(' '));
        assert_eq!(
            voice("give up", Voice::English(Accent::Uk)),
            "https://dict.youdao.com/dictvoice?audio=give%20up&type=1"
        );
        assert_eq!(
            url(&Term::new("猫", Tongue::Japanese))
                .split("&dicts")
                .next(),
            Some("https://dict.youdao.com/jsonapi?jsonversion=2&le=ja&q=%E7%8C%AB")
        );
        assert_eq!(
            voice("ねこ", Voice::Japanese),
            "https://dict.youdao.com/dictvoice?audio=%E3%81%AD%E3%81%93&le=jap"
        );
        assert_eq!(
            voice("don't", Voice::English(Accent::Us)),
            "https://dict.youdao.com/dictvoice?audio=don%27t&type=2"
        );
    }

    fn given(body: &[u8]) -> Vec<String> {
        let found = read(body, Tongue::Japanese).unwrap();
        found.words.into_iter().map(|word| word.word).collect()
    }

    #[test]
    fn a_japanese_word_has_its_kana_and_its_tone() {
        let entry = read(JA_LETTER, Tongue::Japanese).unwrap().entry.unwrap();
        assert_eq!(
            (
                entry.word.as_str(),
                entry.kana.as_str(),
                entry.tone.as_str()
            ),
            ("手紙", "てがみ", "0")
        );
        assert_eq!((entry.tongue, entry.form), (Tongue::Japanese, None));
        assert_eq!(entry.senses, [sense("名", "信，书信")]);

        // A form, and what it says of that is no meaning.
        let found = read(JA_ATE, Tongue::Japanese).unwrap();
        let entry = found.entry.unwrap();
        assert_eq!(
            (entry.word.as_str(), entry.form.as_deref()),
            ("食べる", Some("食べました"))
        );
        assert_eq!(entry.senses, [sense("他一", "吃"), sense("他一", "生活")]);
        assert_eq!(
            found.examples[0],
            Example {
                text: "日本での昼食は何を食べましたか。".into(),
                chinese: "在日本午餐吃了什么？".into(),
            }
        );
        assert_eq!(read(JA_NOTHING, Tongue::Japanese), Ok(Found::default()));
    }

    #[test]
    fn japanese_for_chinese_is_what_the_book_has_and_what_means_the_same() {
        assert_eq!(
            given(ZH_LIKE),
            ["好き", "好む", "喜ぶ", "愉快", "嬉しい", "楽しい"]
        );
        assert_eq!(given(ZH_STUDY)[..2], ["学習する", "勉強する"]);
        assert_eq!(given(ZH_OVERTIME), ["残業する", "残業", "超過勤務"]);
        assert_eq!(given(ZH_PHONE), ["携帯電話"]);
        for body in [ZH_LIKE, ZH_STUDY, ZH_OVERTIME, ZH_PHONE] {
            let examples = read(body, Tongue::Japanese).unwrap().examples;
            assert!(!examples.is_empty());
            assert!(examples
                .iter()
                .all(|e| e.text.contains(kana) && !e.chinese.contains(kana)));
        }
        // One answer for the word and for the words for it.
        let found = read(JA_CORNER, Tongue::Japanese).unwrap();
        assert_eq!(found.entry.unwrap().kana, "かど");
        assert!(found.words.iter().any(|word| word.word == "役者"));
    }

    #[test]
    fn a_term_is_written_as_dictionaries_do() {
        for (text, word) in [
            ("〈略〉携帯電話．", Some("携帯電話")),
            ("好きだ", Some("好き")),
            ("奇麗だ", Some("綺麗")),
            ("からだ", Some("体")),
            ("なみだ", Some("涙")),
            ("あいだ", Some("間")),
            ("死んだ", Some("死んだ")),
            ("がくしゅう", Some("学習")),
            ("ざんぎょうする", Some("残業する")),
            ("みなら·う", Some("見習う")),
            ("いい加滅に", Some("いい加減に")),
            ("love", None),
            ("", None),
            ("清潔ですがすがしいことだよ", None),
        ] {
            let term = japanese_term(text).map(|(word, _)| word);
            assert_eq!(term.as_deref(), word, "{text}");
        }
        for (name, part) in [
            ("他动词・一段/二类", "他一"),
            ("自动词・サ变/三类", "自サ"),
            ("形容词/イ形容词", "形"),
            ("名词 惯用句", "名"),
            ("", ""),
        ] {
            assert_eq!(japanese_part(name), part);
        }
        assert_eq!(
            ["⓪", "②", "⑩", "③⓪", ""].map(tone),
            ["0", "2", "10", "3", ""]
        );
    }

    #[test]
    fn nothing_in_a_japanese_answer_stops_it() {
        let japanese = |value: Value| read(value.to_string().as_bytes(), Tongue::Japanese);
        let odd = json!({"input": "犬", "newjc": {"entries": []}});
        assert_eq!(japanese(odd), Err(Odd));
        let others = [
            json!(null),
            json!(7),
            json!("。；<b"),
            json!([[], {}]),
            json!({}),
        ];
        for body in [JA_ATE, ZH_PHONE] {
            let answer: Value = serde_json::from_slice(body).unwrap();
            let mut paths = Vec::new();
            every_path(&answer, String::new(), &mut paths);
            for path in paths {
                for other in &others {
                    let mut changed = answer.clone();
                    *changed.pointer_mut(&path).unwrap() = other.clone();
                    let _ = japanese(changed);
                }
            }
        }
        for piece in ["。", "食べ", "だ", "〉", "（"] {
            let long = piece.repeat(200_000);
            let tr = json!([{"tr": [{"l": {"i": [long]}}]}]);
            let _ = japanese(json!({"input": "爱", "cj": {"word": [{"trs": tr}]}}));
        }
    }
}
