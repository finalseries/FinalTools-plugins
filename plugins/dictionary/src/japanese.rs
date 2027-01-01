//! The Japanese words that come with the plug-in, made by `tools/words/japanese.py`, which has the why of what is kept.
//!
//! `data/japanese.bin` is a file like the one of [`words`]. What is said of a word is one item for each way to read it, divided by
//! `\x1d`: its kana (`=` where that is how it is written), the mora its voice goes down after, what its forms are made by
//! ([`Kind`]), and its senses in Chinese and after `\x1c` in English; or, after `>`, another word it is one more way to write. After `~` it is that too, but itself what
//! people mostly write. A `!` before all of them says that no Chinese is written so.
//!
//! One language: the data of Japanese words and their forms.

use crate::kinds::{Entry, Lang, Sense, Tongue};
use crate::terms;
use crate::words::Pages;

static DATA: &[u8] = include_bytes!("../data/japanese.bin");

/// Longer than any word there is; a text that is longer is not looked for.
const LONGEST: usize = 24;
/// Endings that are taken off one after another: 食べ-させ-られ-たく-なかっ-た.
const DEEPEST: usize = 6;
/// Of a word with many readings.
const MOST_SENSES: usize = 12;

/// Kana, with the mark for a long sound.
pub fn kana(c: char) -> bool {
    matches!(c, '\u{3041}'..='\u{3096}' | '\u{309d}' | '\u{309e}' | '\u{30a1}'..='\u{30fa}' | '\u{30fc}'..='\u{30fe}')
}

/// The words `text` may be: one, or those that sound alike where it is only the sound. A form of a word gives the word. What they
/// mean is in `lang`, or in Chinese where it is only known so.
pub fn look(text: &str, lang: Lang) -> Vec<Entry> {
    Book::new(lang).look(text)
}

/// The same word as it is explained in `lang`. One that is not from here stays as it is.
pub fn again(entry: Entry, lang: Lang) -> Entry {
    if entry.tongue != Tongue::Japanese {
        return entry;
    }
    // 角 is three words.
    let same = |e: &Entry| (&e.word, &e.kana, &e.tone) == (&entry.word, &entry.kana, &entry.tone);
    match look(&entry.word, lang).into_iter().find(same) {
        Some(again) => Entry {
            form: entry.form,
            ..again
        },
        None => entry,
    }
}

struct Book {
    pages: Pages,
    lang: Lang,
}

impl Book {
    fn new(lang: Lang) -> Book {
        Book {
            pages: Pages::of(DATA),
            lang,
        }
    }

    fn said(&self, word: &str) -> Option<String> {
        self.pages.said(word)
    }

    fn look(&self, text: &str) -> Vec<Entry> {
        let text: String = text.split_whitespace().collect();
        if text.is_empty() || text.chars().count() > LONGEST {
            return Vec::new();
        }
        let found = self.entries(&text);
        if !found.is_empty() {
            return found;
        }
        // ネコ is an animal's name in a book on animals, and ねこ here.
        let plain: String = text.chars().map(hiragana).collect();
        if plain != text {
            let found = self.entries(&plain);
            if !found.is_empty() {
                return found;
            }
        }
        let Some(base) = self.base(&text) else {
            return Vec::new();
        };
        let mut found = self.entries(&base);
        for entry in &mut found {
            entry.form = Some(text.clone());
        }
        found
    }

    fn entries(&self, word: &str) -> Vec<Entry> {
        let mut found: Vec<Entry> = Vec::new();
        let (own, others) = self.items(word);
        found.extend(entry(own, self.lang));
        for (other, same) in others {
            let (mut items, _) = self.items(&other);
            // 角 is かど first, but not where かく was asked for.
            let sound: String = word.chars().map(hiragana).collect();
            let read = |item: &Item| item.kana.chars().map(hiragana).collect::<String>() == sound;
            if let Some(at) = items.iter().position(read) {
                items = vec![items.swap_remove(at)];
            } else if word.chars().all(kana) && other.contains(terms::han) {
                // 描く is えがく as it is explained, and かく just as well.
                items.truncate(1);
                for item in &mut items {
                    (item.kana, item.tone) = (word.into(), String::new());
                }
            }
            let Some(mut entry) = entry(items, self.lang) else {
                continue;
            };
            if same {
                entry.word = word.into();
            }
            found.push(entry);
        }
        found
    }

    fn items(&self, word: &str) -> Items {
        items(word, &self.said(word).unwrap_or_default(), self.lang)
    }

    /// The word that `text` is a form of: 食べました, 走って, 高くない, 静かな, 勉強している.
    fn base(&self, text: &str) -> Option<String> {
        let mut tried = vec![(text.to_owned(), None)];
        let mut from = 0;
        for _ in 0..DEEPEST {
            let to = tried.len();
            for at in from..to {
                let (form, kind) = tried[at].clone();
                for (base, made) in undone(&form, kind) {
                    if tried.iter().any(|(t, k)| *t == base && *k == Some(made)) {
                        continue;
                    }
                    if let Some(found) = self.is_word(&base, made) {
                        return Some(found);
                    }
                    tried.push((base, Some(made)));
                }
            }
            from = to;
        }
        None
    }

    /// Whether `word` is there, and has its forms made in this way. する is taken off what it makes a verb of.
    fn is_word(&self, word: &str, kind: Kind) -> Option<String> {
        let fits = |word: &str| {
            let (mut own, others) = self.items(word);
            for (other, _) in others {
                own.extend(self.items(&other).0);
            }
            own.iter().any(|item| match item.kind {
                Some(is) => is == kind,
                // Not known, so its end has to do.
                None => match kind {
                    Kind::Other => true,
                    Kind::One | Kind::Five | Kind::Adjective => item.senses.iter().any(|s| {
                        s.part.contains(if kind == Kind::Adjective {
                            '形'
                        } else {
                            '动'
                        }) && !s.part.contains("形动")
                    }),
                    Kind::Suru | Kind::Kuru => false,
                },
            })
        };
        if fits(word) {
            return Some(word.into());
        }
        let noun = word.strip_suffix("する").filter(|_| kind == Kind::Suru)?;
        fits(noun).then(|| noun.into())
    }
}

/// Whether `text` is a Japanese word, and no Chinese as it is written: 駅, 切手, or 手紙, which in Chinese is something else.
pub fn only(text: &str) -> bool {
    Pages::of(DATA)
        .said(text)
        .is_some_and(|said| said.starts_with('!'))
}

fn hiragana(c: char) -> char {
    match c {
        'ァ'..='ヶ' => char::from_u32(c as u32 - 0x60).unwrap_or(c),
        _ => c,
    }
}

/// What a word's forms are made by. One letter in the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// 食べる.
    One,
    /// 書く.
    Five,
    /// する, and what takes it.
    Suru,
    Kuru,
    /// 高い.
    Adjective,
    /// Everything else: 静か.
    Other,
}

struct Item {
    word: String,
    kana: String,
    tone: String,
    kind: Option<Kind>,
    senses: Vec<Sense>,
}

/// One word, with what it means when it is read in another way after the first.
fn entry(items: Vec<Item>, lang: Lang) -> Option<Entry> {
    let mut items = items.into_iter();
    let first = items.next()?;
    let mut entry = Entry {
        word: first.word,
        tongue: Tongue::Japanese,
        kana: first.kana,
        tone: first.tone,
        senses: first.senses,
        ..Entry::default()
    };
    for item in items {
        entry.senses.extend(item.senses.into_iter().map(|s| Sense {
            part: s.part,
            text: format!("{}{}{}", item.kana, lang.say("：", ": "), s.text),
        }));
    }
    entry.senses.truncate(MOST_SENSES);
    Some(entry)
}

/// What the file says of a word itself, and the words it is another way to write, with whether it is the usual one.
type Items = (Vec<Item>, Vec<(String, bool)>);

fn items(word: &str, said: &str, lang: Lang) -> Items {
    let (mut own, mut others) = (Vec::new(), Vec::new());
    for item in said.trim_start_matches('!').split('\x1d') {
        if let Some(other) = item.strip_prefix('>') {
            others.push((other.into(), false));
        } else if let Some(other) = item.strip_prefix('~') {
            others.push((other.into(), true));
        } else if !item.is_empty() {
            own.push(read(word, item, lang));
        }
    }
    (own, others)
}

fn read(word: &str, item: &str, lang: Lang) -> Item {
    let mut parts = item.splitn(4, '\x1f');
    let mut next = || parts.next().unwrap_or_default();
    let (kana, tone, kind, said) = (next(), next(), next(), next());
    let (chinese, english) = said.split_once('\x1c').unwrap_or((said, ""));
    // Some 3,800 words are only explained in Chinese.
    let said = match lang {
        Lang::English if !english.is_empty() => english,
        _ => chinese,
    };
    Item {
        word: word.into(),
        kana: if kana == "=" { word } else { kana }.into(),
        tone: tone.into(),
        kind: match kind {
            "1" => Some(Kind::One),
            "5" => Some(Kind::Five),
            "s" => Some(Kind::Suru),
            "k" => Some(Kind::Kuru),
            "i" => Some(Kind::Adjective),
            _ => None,
        },
        senses: said
            .split('\x1f')
            .filter_map(|s| s.split_once('\t'))
            .map(|(part, text)| Sense {
                part: part.into(),
                text: text.into(),
            })
            .collect(),
    }
}

/// The rows of the kana table that the last sound of 書く goes through: 書か-ない, 書き-ます, 書く, 書け-ば, 書こ-う.
const ROWS: [[&str; 5]; 9] = [
    ["わ", "い", "う", "え", "お"],
    ["か", "き", "く", "け", "こ"],
    ["が", "ぎ", "ぐ", "げ", "ご"],
    ["さ", "し", "す", "せ", "そ"],
    ["た", "ち", "つ", "て", "と"],
    ["な", "に", "ぬ", "ね", "の"],
    ["ば", "び", "ぶ", "べ", "ぼ"],
    ["ま", "み", "む", "め", "も"],
    ["ら", "り", "る", "れ", "ろ"],
];

/// Behind 書き and 食べ. What each makes is a word of the kind that follows, or the end of one.
const AFTER_I: [(&str, Option<Kind>); 15] = [
    ("ます", None),
    ("ました", None),
    ("ません", None),
    ("ませんでした", None),
    ("ましょう", None),
    ("ますか", None),
    ("なさい", None),
    ("ながら", None),
    ("そう", Some(Kind::Other)),
    ("たい", Some(Kind::Adjective)),
    ("やすい", Some(Kind::Adjective)),
    ("にくい", Some(Kind::Adjective)),
    ("すぎる", Some(Kind::One)),
    ("過ぎる", Some(Kind::One)),
    ("始める", Some(Kind::One)),
];
/// Behind 書か and 食べ.
const AFTER_A: [(&str, Option<Kind>); 4] = [
    ("ない", Some(Kind::Adjective)),
    ("ず", None),
    ("ずに", None),
    ("ぬ", None),
];
/// た and て, and what begins with them. After ん and い of 飲んだ and 泳いだ it is だ and で.
const AFTER_TE: [(&str, &str); 5] = [
    ("て", "で"),
    ("た", "だ"),
    ("たら", "だら"),
    ("たり", "だり"),
    ("ても", "でも"),
];
/// What stands behind て for more: 食べて-いる.
const AFTER_WHOLE_TE: [(&str, Kind); 15] = [
    ("いる", Kind::One),
    ("る", Kind::One),
    ("います", Kind::Other),
    ("ます", Kind::Other),
    ("いました", Kind::Other),
    ("ました", Kind::Other),
    ("おく", Kind::Five),
    ("しまう", Kind::Five),
    ("ある", Kind::Five),
    ("いく", Kind::Five),
    ("くる", Kind::Kuru),
    ("みる", Kind::One),
    ("くれる", Kind::One),
    ("もらう", Kind::Five),
    ("ください", Kind::Other),
];
const AFTER_ADJECTIVE: [(&str, Option<Kind>); 10] = [
    ("く", None),
    ("くて", None),
    ("かった", None),
    ("かったら", None),
    ("ければ", None),
    ("くない", Some(Kind::Adjective)),
    ("くありません", None),
    ("さ", Some(Kind::Other)),
    ("そう", Some(Kind::Other)),
    ("すぎる", Some(Kind::One)),
];
const AFTER_OTHER: [&str; 9] = [
    "な",
    "に",
    "だ",
    "です",
    "だった",
    "でした",
    "で",
    "では",
    "の",
];

/// What `form` may be made of, one step back, the likelier first. `kind` is what `form` has to be, where it is not what was asked for.
fn undone(form: &str, kind: Option<Kind>) -> Vec<(String, Kind)> {
    let mut all = Vec::new();
    // What was asked for may be any form; what is under an ending has to be the kind that takes it.
    let is = |made: Option<Kind>| kind.is_none() || made.is_some() && made == kind;
    let mut add = |stem: &str, end: &str, made: Kind| {
        let whole = matches!(made, Kind::Suru | Kind::Kuru) && !end.is_empty();
        if !stem.is_empty() || whole {
            all.push((format!("{stem}{end}"), made));
        }
    };

    // て and た.
    for (hard, soft) in AFTER_TE {
        if !is(None) {
            break;
        }
        if let Some(stem) = form.strip_suffix(hard) {
            te(stem, false, &mut add);
        }
        if let Some(stem) = form.strip_suffix(soft) {
            te(stem, true, &mut add);
        }
    }
    for (end, made) in AFTER_WHOLE_TE {
        if !is(Some(made)) {
            continue;
        }
        let Some(stem) = form.strip_suffix(end) else {
            continue;
        };
        if let Some(stem) = stem.strip_suffix('て') {
            te(stem, false, &mut add);
        }
        if let Some(stem) = stem.strip_suffix('で') {
            te(stem, true, &mut add);
        }
    }
    for (short, soft) in [
        ("ちゃう", false),
        ("ちゃった", false),
        ("じゃう", true),
        ("じゃった", true),
    ] {
        if let Some(stem) = form.strip_suffix(short).filter(|_| kind.is_none()) {
            te(stem, soft, &mut add);
        }
    }

    for (end, made) in AFTER_I {
        if let Some(stem) = form.strip_suffix(end).filter(|_| is(made)) {
            verb(stem, 1, &mut add);
        }
    }
    for (end, made) in AFTER_A {
        if let Some(stem) = form.strip_suffix(end).filter(|_| is(made)) {
            verb(stem, 0, &mut add);
        }
    }

    if is(Some(Kind::One)) {
        // 食べられる and 書かれる, 食べさせる and 書かせる.
        for (long, short) in [("られる", "れる"), ("させる", "せる")] {
            if let Some(stem) = form.strip_suffix(long) {
                add(stem, "る", Kind::One);
                if stem.ends_with(['来', 'こ']) {
                    verb(stem, 0, &mut add);
                }
            }
            if let Some(stem) = form.strip_suffix(short) {
                five(stem, 0, &mut add);
                if let Some(stem) = stem.strip_suffix('さ') {
                    add(stem, "する", Kind::Suru);
                }
            }
        }
        // 書ける: it can be written.
        if let Some(stem) = form.strip_suffix('る') {
            five(stem, 3, &mut add);
        }
    }

    if is(None) {
        if let Some(stem) = form.strip_suffix('ば') {
            five(stem, 3, &mut add);
            if let Some(stem) = stem.strip_suffix('れ') {
                add(stem, "る", Kind::One);
                if let Some(stem) = stem.strip_suffix('す') {
                    add(stem, "する", Kind::Suru);
                }
                if stem.ends_with(['来', 'く']) {
                    add(stem, "る", Kind::Kuru);
                }
            }
        }
        if let Some(stem) = form.strip_suffix("よう") {
            add(stem, "る", Kind::One);
            if let Some(stem) = stem.strip_suffix('し') {
                add(stem, "する", Kind::Suru);
            }
            if let Some(stem) = stem.strip_suffix('こ') {
                add(stem, "くる", Kind::Kuru);
            }
        }
        if let Some(stem) = form.strip_suffix('う') {
            five(stem, 4, &mut add);
        }
        for end in ['ろ', 'よ'] {
            if let Some(stem) = form.strip_suffix(end) {
                add(stem, "る", Kind::One);
                if let Some(stem) = stem.strip_suffix('し') {
                    add(stem, "する", Kind::Suru);
                }
            }
        }
        five(form, 3, &mut add);
        // 食べ, 書き: as in a list, or before another verb.
        five(form, 1, &mut add);
        add(form, "る", Kind::One);
    }

    for (end, made) in AFTER_ADJECTIVE {
        if let Some(stem) = form.strip_suffix(end).filter(|_| is(made)) {
            add(stem, "い", Kind::Adjective);
        }
    }
    if is(None) {
        for end in AFTER_OTHER {
            if let Some(stem) = form.strip_suffix(end) {
                add(stem, "", Kind::Other);
            }
        }
        if let Some(stem) = form.strip_suffix("です") {
            // 高いです.
            if stem.ends_with('い') {
                add(stem, "", Kind::Adjective);
            }
        }
        if form.ends_with("する") {
            add(form, "", Kind::Suru);
        }
    }
    all
}

/// A verb by the stem that ends in row `at`, without what was behind it.
fn verb(stem: &str, at: usize, add: &mut dyn FnMut(&str, &str, Kind)) {
    if let Some(noun) = stem.strip_suffix(if at == 0 {
        ['し', 'せ']
    } else {
        ['し', 'し']
    }) {
        add(noun, "する", Kind::Suru);
    }
    match (stem, at) {
        ("来", _) => add("来", "る", Kind::Kuru),
        ("こ", 0) | ("き", 1) => add("", "くる", Kind::Kuru),
        _ => {}
    }
    five(stem, at, add);
    add(stem, "る", Kind::One);
}

fn five(stem: &str, at: usize, add: &mut dyn FnMut(&str, &str, Kind)) {
    for row in ROWS {
        if let Some(stem) = stem.strip_suffix(row[at]) {
            add(stem, row[2], Kind::Five);
        }
    }
}

/// A verb by what stands before て, or before で where it is `soft`.
fn te(stem: &str, soft: bool, add: &mut dyn FnMut(&str, &str, Kind)) {
    if soft {
        if let Some(stem) = stem.strip_suffix('ん') {
            for end in ["む", "ぶ", "ぬ"] {
                add(stem, end, Kind::Five);
            }
        }
        if let Some(stem) = stem.strip_suffix('い') {
            add(stem, "ぐ", Kind::Five);
        }
        return;
    }
    if let Some(stem) = stem.strip_suffix('っ') {
        // 行く is the only one of its row that does this.
        if stem.ends_with(['行', '逝']) || stem == "い" {
            add(stem, "く", Kind::Five);
        }
        for end in ["う", "る", "つ"] {
            add(stem, end, Kind::Five);
        }
    }
    if let Some(stem) = stem.strip_suffix('い') {
        add(stem, "く", Kind::Five);
    }
    if let Some(stem) = stem.strip_suffix('し') {
        add(stem, "する", Kind::Suru);
        add(stem, "す", Kind::Five);
    }
    match stem {
        "来" => add("来", "る", Kind::Kuru),
        "き" => add("", "くる", Kind::Kuru),
        _ => {}
    }
    add(stem, "る", Kind::One);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::words;

    fn look(text: &str) -> Vec<Entry> {
        super::look(text, Lang::Chinese)
    }

    #[test]
    fn a_word_is_explained_in_the_language_of_the_interface() {
        for (word, means) in [
            ("食べました", "v.t. ichidan to eat"),
            ("手紙", "n. letter"),
            ("これ", "pron. this; this one"),
            ("ます", "aux. expresses politeness"),
            ("勉強", "n./suru study"),
        ] {
            let entry = &super::look(word, Lang::English)[0];
            let first = &entry.senses[0];
            let said = format!("{} {}", first.part, first.text);
            assert!(said.starts_with(means), "{word}: {said}");
            assert!(!entry.senses.iter().any(|s| s.text.contains('\x1c')));
        }
        assert_eq!(look("手紙")[0].senses[0].text, "信，信件");
    }

    fn words(text: &str) -> Vec<String> {
        look(text).into_iter().map(|e| e.word).collect()
    }

    fn one(text: &str) -> Entry {
        look(text)
            .into_iter()
            .next()
            .unwrap_or_else(|| panic!("{text} is not found"))
    }

    fn said(entry: &Entry) -> String {
        entry
            .senses
            .iter()
            .map(|s| format!("{} {} | ", s.part, s.text))
            .collect()
    }

    #[test]
    fn a_word_has_its_sound_and_its_senses() {
        let e = one("食べる");
        assert_eq!(
            (e.word.as_str(), e.kana.as_str(), e.tone.as_str()),
            ("食べる", "たべる", "2")
        );
        assert_eq!((e.form, e.tongue), (None, Tongue::Japanese));
        assert_eq!(
            e.senses[0],
            Sense {
                part: "他一".into(),
                text: "吃".into()
            }
        );
        assert_eq!(one("今日").kana, "きょう");
        assert!(said(&one("手紙")).contains("信"));
        assert!(said(&one("大丈夫")).contains("没关系"));
        assert_eq!(one("スマホ").kana, "スマホ");
    }

    #[test]
    fn the_sound_alone_gives_every_word_that_has_it() {
        assert_eq!(words("ねこ"), ["猫"]);
        assert_eq!(words("ネコ"), ["猫"]);
        assert_eq!(words("はし")[..2], ["橋", "箸"]);
        assert_eq!(words("かわいい"), ["かわいい"], "nobody writes 可愛い");
        let corner = look("かく").into_iter().find(|e| e.word == "描く");
        assert_eq!(corner.unwrap().kana, "かく");
        // Read in more than one way: each says which.
        let corner = one("角");
        assert_eq!(corner.kana, "かど");
        assert!(
            said(&corner).contains("つの：（动物的）角"),
            "{}",
            said(&corner)
        );
    }

    #[test]
    fn a_form_gives_its_word() {
        #[rustfmt::skip]
        let forms = [
            ("食べました", "食べる"), ("食べて", "食べる"), ("食べている", "食べる"), ("食べてる", "食べる"), ("食べられる", "食べる"),
            ("食べたくなかった", "食べる"), ("食べさせられた", "食べる"), ("食べれば", "食べる"), ("食べよう", "食べる"), ("食べません", "食べる"),
            ("走った", "走る"), ("書いた", "書く"), ("書かない", "書く"), ("書けない", "書く"), ("書こう", "書く"), ("書きます", "書く"),
            ("泳いで", "泳ぐ"), ("飲んだ", "飲む"), ("飲みたい", "飲む"), ("死んだ", "死ぬ"), ("遊んでいる", "遊ぶ"), ("話して", "話す"),
            ("待って", "待つ"), ("買った", "買う"), ("買わない", "買う"), ("行った", "行く"), ("行きました", "行く"), ("帰って", "帰る"),
            ("勉強した", "勉強"), ("勉強しています", "勉強"), ("勉強する", "勉強"), ("来た", "来る"), ("来ない", "来る"), ("しました", "する"),
            ("高くない", "高い"), ("高かった", "高い"), ("高く", "高い"), ("高いです", "高い"), ("美味しそう", "美味しい"),
            ("静かな", "静か"), ("有名な", "有名"), ("綺麗です", "綺麗"), ("読んでください", "読む"), ("忘れちゃった", "忘れる"),
        ];
        let mut wrong = Vec::new();
        for (form, word) in forms {
            let found = look(form);
            let right = found
                .first()
                .is_some_and(|e| e.word == word && e.form.as_deref() == Some(form));
            if !right {
                wrong.push((form, word, found.first().map(|e| e.word.clone())));
            }
        }
        assert!(wrong.is_empty(), "{wrong:?}");
    }

    #[test]
    fn what_is_no_word_is_not_found() {
        for text in [
            "",
            " ",
            "ぽんぽこりん",
            "明日は学校に行きます",
            "abc",
            "喜欢",
            &"あ".repeat(40),
        ] {
            assert_eq!(words(text), [""; 0], "{text}");
        }
    }

    #[test]
    fn what_no_chinese_is_written_as_is_told() {
        for text in ["駅", "切手", "手紙", "勉強", "気", "割引", "新聞"] {
            assert!(only(text), "{text}");
        }
        for text in [
            "猫",
            "東京",
            "学校",
            "問題",
            "電話",
            "大丈夫",
            "食べる",
            "无处不在",
            "明天",
        ] {
            assert!(!only(text), "{text}");
        }
    }

    /// Every item can be read, and every word one leads to is there.
    #[test]
    fn the_file_is_whole() {
        let all: std::collections::HashMap<_, _> = words::all(DATA).into_iter().collect();
        let count = all.len();
        for (key, said) in &all {
            let (own, others) = items(key, said, Lang::Chinese);
            assert!(own.len() + others.len() > 0, "{key}");
            for item in own {
                let sound = !item.kana.contains(terms::han);
                assert!(!item.senses.is_empty() && sound, "{key} {said}");
            }
            for (other, _) in others {
                let whole = !items(&other, &all[&other], Lang::Chinese).0.is_empty();
                assert!(whole, "{key} {other}");
            }
        }
        assert!(count > 70_000, "{count}");
    }

    /// ねんとう is the beginning of the year, and としがしら who is the oldest.
    #[test]
    fn what_one_reading_alone_means_is_not_said_of_another() {
        let all = super::look("年頭", Lang::English);
        let year = all.iter().find(|e| e.kana == "ねんとう").unwrap();
        let said = |what: &str| year.senses.iter().any(|s| s.text.contains(what));
        assert!(said("beginning of the year") && !said("oldest"));
    }
}
