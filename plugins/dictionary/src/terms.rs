//! What a text is, before anything is looked up on the net: a word, a name from code, Chinese, or none of the dictionary's business.
//!
//! What is among the words is no secret. Of the rest, only [`Asked::Unknown`] and [`Asked::Chinese`] may be sent. A key, a password
//! or an address that was copied must not be one of those, so whatever is in doubt is [`Asked::Other`]. No rule tells every short
//! sentence from an expression: one that could be either is sent only when the person says so ([`at_once`]).
//!
//! One language: the letters and words a text is told apart by, in the languages that are looked up.

use crate::chinese;
use crate::japanese::{self, kana};
use crate::kinds::{Asked, Entry, Lang, Tongue};
use crate::words;

/// Longer than any phrase among the words, and than any name worth taking apart.
const LONGEST: usize = 120;
/// How many words of a name are shown.
const PARTS: usize = 3;
/// Chinese longer than this is a sentence.
const EXPRESSION: usize = 12;
/// Chinese up to this is hardly ever one.
const SHORT: usize = 4;

pub fn read(text: &str, lang: Lang) -> Asked {
    read_with(text, &remember(words::look), lang)
}

/// Each look opens a compressed block. The same word can come up again without
/// its marks, in small letters, or as part of a name. Only keep it for this read.
fn remember(look: impl Fn(&str) -> Option<Entry>) -> impl Fn(&str) -> Option<Entry> {
    let seen = std::cell::RefCell::new(Vec::<(String, Option<Entry>)>::new());
    move |word| {
        let mut seen = seen.borrow_mut();
        // words::look folds case, but a hit's form can contain the original spelling.
        if let Some((_, entry)) = seen.iter().find(|(key, entry)| {
            key == word || entry.is_none() && key.is_ascii() && key.eq_ignore_ascii_case(word)
        }) {
            return entry.clone();
        }
        let entry = look(word);
        // A hit on the first try ends the read. Avoid allocating or copying it.
        if entry.is_none() || !seen.is_empty() {
            seen.push((word.to_owned(), entry.clone()));
        }
        entry
    }
}

/// Whether what [`Asked::Unknown`] or [`Asked::Chinese`] has may be sent without being told to. A phrase or a longer Chinese
/// expression may be a sentence after all, and so may Japanese, but for a word that came from abroad: `スマートフォン`.
pub fn at_once(query: &str) -> bool {
    if query.contains(han) || query.contains(kana) && query.contains(|c| !abroad(c)) {
        query.chars().count() <= SHORT
    } else {
        !query.contains(' ')
    }
}

/// What a word that is not Chinese is in.
pub fn tongue(word: &str) -> Tongue {
    if word.contains(kana) {
        Tongue::Japanese
    } else {
        Tongue::English
    }
}

/// Whether `word` is written as one of this language is.
pub fn in_tongue(word: &str, tongue: Tongue) -> bool {
    let close = |c: char| han(c) || kana(c);
    match tongue {
        Tongue::English => word.contains(char::is_alphabetic) && !word.contains(close),
        Tongue::Japanese => word.contains(close),
        Tongue::Chinese => word.contains(han) && !word.contains(kana),
    }
}

/// `text` without what is not seen, and with plain letters and digits.
fn plainly(text: &str) -> String {
    text.chars().filter(|&c| !unseen(c)).map(plain).collect()
}

/// Without the marks around it.
fn bared(text: &str) -> &str {
    text.trim_matches(|c: char| !c.is_alphanumeric())
}

/// `1日`, `２０日。`, but not `20歳`, which no Chinese is written with.
pub fn dated(text: &str) -> bool {
    let text = plainly(text);
    let day = bared(&text);
    let sign = day.trim_start_matches(|c: char| c.is_ascii_digit());
    sign.len() < day.len() && !sign.is_empty() && sign.chars().all(han) && !japanese::only(sign)
}

fn read_with(text: &str, look: &dyn Fn(&str) -> Option<Entry>, lang: Lang) -> Asked {
    let text = plainly(text);
    let whole = text.trim();
    let bare = bared(whole);
    if bare.is_empty() {
        return if whole.chars().all(mark) {
            Asked::Nothing
        } else {
            Asked::Other
        };
    }
    let breaks = |c| {
        matches!(
            c,
            '\n' | '\r' | '\u{b}' | '\u{c}' | '\u{85}' | '\u{2028}' | '\u{2029}'
        )
    };
    if whole.contains(breaks)
        || whole.chars().count() > LONGEST
        || !bare.contains(char::is_alphabetic)
        || address(whole, bare)
    {
        return Asked::Other;
    }
    if bare.contains(kana) {
        return in_kana(whole, bare, lang);
    }
    if bare.contains(han) {
        return in_han(whole, bare, lang);
    }

    // `etc.` and `C++` are words with their marks. Without them `C++` would be the letter C.
    let alone = bare.chars().count() == 1 && bare != whole;
    let owner = || seek(bare.strip_suffix("'s")?, look);
    let known = seek(whole, look).or_else(|| if alone { None } else { seek(bare, look) });
    if let Some(entry) = known.or_else(owner) {
        return Asked::Known(entry);
    }
    if alone || bare.contains('/') || secret(bare) {
        return Asked::Other;
    }
    if bare.contains(char::is_whitespace) {
        return phrase(whole, bare, look);
    }
    if bare.contains('\'') || !bare.is_ascii() {
        return unknown(bare);
    }
    name(whole, bare, look)
}

/// As it is written, then in small letters.
fn seek(text: &str, look: &dyn Fn(&str) -> Option<Entry>) -> Option<Entry> {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let small = text.to_lowercase();
    look(&text).or_else(|| if small == text { None } else { look(&small) })
}

/// Soft hyphens, joiners and marks of direction come along from web pages.
fn unseen(c: char) -> bool {
    matches!(c, '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
}

/// The plain form of full-width letters and digits, and of the apostrophes and hyphens of set type.
fn plain(c: char) -> char {
    match c {
        '０'..='９' | 'Ａ'..='Ｚ' | 'ａ'..='ｚ' => {
            char::from_u32(c as u32 - 0xfee0).unwrap_or(c)
        }
        '‘' | '’' | 'ʼ' | '＇' => '\'',
        '‐' | '‑' => '-',
        _ => c,
    }
}

/// Spaces, quotes, brackets and punctuation, but not pictures.
fn mark(c: char) -> bool {
    c.is_whitespace()
        || c.is_ascii_punctuation()
        || matches!(c, '\u{a1}'..='\u{bf}' | '\u{2010}'..='\u{205e}' | '\u{3001}'..='\u{303f}')
        || matches!(c, '\u{fe30}'..='\u{fe6b}' | '\u{ff01}'..='\u{ff65}')
}

pub(crate) fn han(c: char) -> bool {
    matches!(c, '々' | '〇' | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{323af}')
}

/// Katakana, with the point between the parts of a name.
fn abroad(c: char) -> bool {
    matches!(c, 'ァ'..='ヺ' | 'ー' | '・')
}

/// What has kana in it is Japanese: a word or a form of one, and else a word that is not here, or a sentence.
fn in_kana(whole: &str, bare: &str, lang: Lang) -> Asked {
    let mut found = japanese::look(bare, lang);
    if found.len() > 1 {
        return Asked::Parts(found);
    }
    if let Some(entry) = found.pop() {
        return Asked::Known(entry);
    }
    #[rustfmt::skip]
    const ENDS: &[&str] = &[
        "です", "ます", "でした", "ました", "ません", "ですか", "ますか", "ましたか", "ませんか", "でしょう", "ましょう", "ください", "だった", "だよ",
        "だね", "よね", "かな", "のか", "ている", "ていた", "った", "んだ", "って",
    ];
    let long = bare.chars().filter(|&c| c != '・').count();
    let fits = |c: char| kana(c) || han(c) || c == '・' || c.is_ascii_alphanumeric();
    let marked = whole.contains(['！', '？', '!', '?', '。', '、', '…']);
    // を is only ever between a thing and what is done to it.
    let sentence =
        bare.contains('を') || long > SHORT && ENDS.iter().any(|end| bare.ends_with(end));
    let word = long > 1 && long <= EXPRESSION && bare.chars().all(fits) && few_letters(bare);
    if word && !(marked && long > SHORT) && !sentence {
        Asked::Unknown(bare.to_owned())
    } else {
        Asked::Other
    }
}

fn in_han(whole: &str, bare: &str, lang: Lang) -> Asked {
    // What is a word is no sentence: 是不是.
    if lang == Lang::English && chinese::has(bare) {
        return Asked::Chinese(bare.to_owned());
    }
    // 1日 and 20歳: with a number in it nothing is sent, but those are here.
    if bare.starts_with(|c: char| c.is_ascii_digit()) {
        let mut found = japanese::look(bare, lang);
        found.retain(|entry| entry.form.is_none());
        match found.len() {
            0 => {}
            1 => return Asked::Known(found.remove(0)),
            _ => return Asked::Parts(found),
        }
    }
    // `·` is in the names of people: 史蒂夫·乔布斯.
    let fits = |c: char| han(c) || c == '·' || c.is_ascii_alphanumeric();
    if !bare.chars().all(fits) || !few_letters(bare) {
        return Asked::Other;
    }
    let long = bare.chars().filter(|&c| c != '·').count();
    // A word at the end of a sentence is copied with its full stop. A question is never a word.
    let marked = whole.contains(['！', '？', '!', '?'])
        || long > SHORT && whole.contains(['。', '．', '.', '；', ';', '…']);
    if long > EXPRESSION || marked || sentence(bare, long) {
        Asked::Other
    } else {
        Asked::Chinese(bare.to_owned())
    }
}

/// `T恤`, `3D打印`, `卡拉OK`, or none at all. More letters and digits than those may be a password.
fn few_letters(bare: &str) -> bool {
    let mut runs = bare
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|run| !run.is_empty());
    let (Some(run), None) = (runs.next(), runs.next()) else {
        return !bare.contains(|c: char| c.is_ascii_alphanumeric());
    };
    // 密码, 口令, 账号, and as they are written in Taiwan.
    let names = |before: &str| before.ends_with(['码', '碼', '令', '号', '號']);
    run.len() <= 4
        && run.contains(|c: char| c.is_ascii_alphabetic())
        && run.bytes().filter(u8::is_ascii_digit).count() < 2
        && !bare
            .split_once(run)
            .is_some_and(|(before, _)| names(before))
}

/// The simplified form of what [`sentence`] looks for.
fn simple(c: char) -> char {
    const PAIRS: &str = "們们剛刚週周這这個个會会沒没給给現现經经馬马麼么裡里裏里誰谁嗎吗為为終终結结斷断鄉乡國国總总";
    let mut pairs = PAIRS.chars();
    while let (Some(from), Some(to)) = (pairs.next(), pairs.next()) {
        if c == from {
            return to;
        }
    }
    c
}

/// Somebody who does something, or when. Of ECDICT's 158,000 Chinese meanings of 3 to 12 characters these are in some 800, most
/// of which are sentences.
fn sentence(text: &str, long: usize) -> bool {
    let text: &str = &text.chars().map(simple).collect::<String>();
    #[rustfmt::skip]
    const WHEN: &[&str] = &[
        "今天", "今晚", "今早", "明天", "明晚", "明早", "昨天", "昨晚", "刚才", "刚刚", "上周", "下周", "这周", "本周",
        "上个月", "下个月", "这个月",
    ];
    #[rustfmt::skip]
    const WHO: &[&str] = &[
        "我们", "你们", "他们", "她们", "咱们", "我想", "我要", "我会", "我在", "我是", "我不", "我没", "我有", "我和",
        "我去", "我也", "我就", "我把", "我被", "我给", "我很", "你要", "你在", "你是", "你不", "你去", "你有", "他在",
        "他是", "他不", "他要", "他会", "他有", "她在", "她是", "她不", "她要", "她会", "她有",
    ];
    #[rustfmt::skip]
    const LATER: &[&str] = &[
        "上午", "下午", "早上", "晚上", "中午", "现在", "已经", "正在", "马上", "什么", "怎么", "多少", "哪里", "哪个",
        "谁", "是不是", "能不能", "有没有", "要不要", "会不会", "可不可以",
    ];
    let has = |words: &[&str]| words.iter().any(|word| text.contains(word));
    // One of `chars` that is no part of the words it makes with those around it: 自我, 其他, 了解, 但是.
    let alone = |chars: &str, after: &str, before: &str| {
        let all: Vec<char> = text.chars().collect();
        (0..all.len()).any(|at| {
            chars.contains(all[at])
                && !(at > 0 && after.contains(all[at - 1]))
                && !all.get(at + 1).is_some_and(|&next| before.contains(next))
        })
    };
    long > 2 && text.ends_with(['吗', '啊', '呀', '嘛', '啦'])
        || long >= SHORT && (has(WHEN) || has(WHO))
        || long > SHORT
            && (has(LATER)
                || alone("你您她咱俺", "", "")
                || alone("我", "自忘无大小本", "")
                || alone("他", "其吉利排维", "汀人乡国")
                || alone("了", "为除不得明终", "解结如望不却断")
                || alone("是", "于但可就总国求各凡或而", "非否"))
}

/// Two or three words that are not among the words together: `deep learning`. Longer ones are sentences, and so is what has a
/// person or a verb of the commonest in it.
fn phrase(whole: &str, bare: &str, look: &dyn Fn(&str) -> Option<Entry>) -> Asked {
    const SAID: &[&str] = &[
        "am", "are", "he", "her", "him", "his", "i", "i'll", "i'm", "is", "it", "it's", "me", "my",
        "our", "please", "she", "their", "them", "they", "us", "was", "we", "were", "will", "you",
        "your",
    ];
    let words: Vec<&str> = bare.split_whitespace().collect();
    let fits = |word: &&str| {
        word.chars()
            .all(|c| c.is_alphabetic() || c == '-' || c == '\'')
            && !SAID.contains(&word.to_lowercase().as_str())
            && !secret(word)
            && (seek(word, look).is_some() || matches!(unknown(word), Asked::Unknown(_)))
    };
    let marked = whole.contains(['.', '?', '!', ',', ';', ':']);
    if words.len() <= 3 && !marked && words.iter().all(fits) {
        Asked::Unknown(words.join(" "))
    } else {
        Asked::Other
    }
}

/// A web address, an e-mail address or a path.
fn address(whole: &str, bare: &str) -> bool {
    const ENDS: [&str; 24] = [
        "ai", "app", "cc", "cn", "co", "com", "de", "dev", "edu", "eu", "fr", "gov", "hk", "io",
        "jp", "me", "net", "org", "ru", "tv", "tw", "uk", "us", "xyz",
    ];
    let inner = whole
        .trim_matches(|c: char| c.is_whitespace() || "\"'“”`()[]{}<>（）【】《》「」".contains(c));
    if inner.contains('\\') || inner.contains("://") || inner.rfind('@').is_some_and(|at| at > 0) {
        return true;
    }
    // `and/or` may be among the words. `/usr/bin`, `./x` and `src/` are not asked about.
    if inner.contains('/') && !(inner.starts_with(bare) && bare.contains('/')) {
        return true;
    }
    let site = |(before, end): (&str, &str)| !before.is_empty() && ENDS.contains(&end);
    !bare.contains(char::is_whitespace)
        && (bare.to_ascii_lowercase().starts_with("www.")
            || bare.rsplit_once('.').is_some_and(site))
}

/// A key, a hash, a serial number: by how it begins, or by its digits.
fn secret(bare: &str) -> bool {
    const BEGINNINGS: [&str; 21] = [
        "0x",
        "AIza",
        "AKIA",
        "eyJ",
        "gho_",
        "ghp_",
        "ghr_",
        "ghs_",
        "ghu_",
        "github_pat_",
        "glpat-",
        "hf_",
        "pk-",
        "pk_live",
        "pk_test",
        "rk_live",
        "rk_test",
        "sk-",
        "sk_live",
        "sk_test",
        "xox",
    ];
    if BEGINNINGS
        .iter()
        .any(|&beginning| bare.starts_with(beginning))
    {
        return true;
    }
    let digits = bare.chars().filter(char::is_ascii_digit).count();
    let runs = |piece: &str| {
        piece
            .split(|c: char| !c.is_ascii_digit())
            .filter(|run| !run.is_empty())
            .count()
    };
    let hex: Vec<char> = bare.chars().filter(|c| !"-_.:".contains(*c)).collect();
    digits > 5
        || bare
            .split(|c: char| !c.is_alphanumeric())
            .any(|piece| runs(piece) > 2)
        || digits > 0 && hex.len() > 5 && hex.iter().all(char::is_ascii_hexdigit)
}

/// One word that may be sent, if it looks like one.
fn unknown(word: &str) -> Asked {
    let letter =
        |c: char| c.is_ascii_alphabetic() || matches!(c, '\u{c0}'..='\u{24f}') && c.is_alphabetic();
    let long = word.chars().count();
    let first = word.chars().next();
    let sound = (2..=40).contains(&long)
        && word.chars().all(|c| letter(c) || c == '-' || c == '\'')
        && word.chars().any(|c| Some(c) != first)
        && !(long > 5 && word.chars().all(|c| c.is_ascii_hexdigit()))
        && word.split(['-', '\'']).all(likely);
    if sound {
        Asked::Unknown(word.to_owned())
    } else {
        Asked::Other
    }
}

/// Whether its letters follow each other as they do in English. Of random letters, eight pass one time in fifteen, and sixteen
/// one in fifty; of the rarer English words, forty-nine in fifty.
fn likely(word: &str) -> bool {
    let word = word.to_lowercase();
    let letters: Vec<char> = word.chars().collect();
    let follows = |a: char, b: char| match FOLLOW.get((a as usize).wrapping_sub('a' as usize)) {
        Some(after) => after.contains(b) || !b.is_ascii(),
        None => true,
    };
    let odd = letters
        .windows(2)
        .filter(|pair| !follows(pair[0], pair[1]))
        .count();
    letters.len() < 4 || odd < 2 || odd * 4 < letters.len()
}

/// The letters that come after `a`, `b`, … in at least 150 of ECDICT's 55,000 common words.
#[rustfmt::skip]
const FOLLOW: [&str; 26] = [
    "bcdefghiklmnprstuvwyz",
    "abeilorsuy",
    "acehiklorstuy",
    "adegilorsuy",
    "abcdefghilmnoprstuvwxy",
    "aefilortu",
    "aeghilnoruy",
    "aeilortuy",
    "abcdefgklmnoprstuvz",
    "aeou",
    "aeily",
    "adefilmostuvy",
    "abeimopuy",
    "abcdefghiklnorstuvy",
    "abcdefgiklmnoprstuvwxy",
    "aehiloprstuy",
    "u",
    "abcdefghiklmnoprstuvy",
    "acehiklmnopstuwy",
    "acehilorstuwy",
    "abcdefgilmnprst",
    "aeio",
    "aehino",
    "ipt",
    "acelmnpst",
    "aei",
];

/// Never what a name is looked up for.
#[rustfmt::skip]
const SKIPPED: &[&str] = &[
    "a", "an", "and", "are", "as", "at", "be", "been", "but", "by", "can", "did", "do", "does", "for", "from", "get", "had", "has",
    "have", "if", "in", "into", "is", "it", "its", "my", "no", "not", "of", "off", "on", "or", "out", "set", "should", "so", "than",
    "that", "the", "then", "this", "to", "up", "was", "were", "will", "with",
];

/// Known to anyone who reads code.
#[rustfmt::skip]
const PLAIN: &[&str] = &[
    "add", "all", "any", "api", "app", "back", "bad", "big", "body", "book", "box", "call", "car", "change", "class", "close", "code",
    "color", "copy", "count", "data", "date", "day", "db", "down", "each", "email", "end", "error", "every", "file", "find", "first",
    "float", "go", "good", "head", "help", "home", "how", "html", "http", "https", "id", "ids", "image", "img", "int", "io", "ip", "item",
    "items", "json", "key", "keys", "last", "left", "len", "line", "list", "long", "low", "main", "make", "man", "max", "min", "money",
    "more", "name", "names", "new", "next", "now", "number", "off", "ok", "old", "one", "only", "open", "page", "part", "play", "put",
    "read", "right", "run", "save", "see", "send", "show", "size", "sql", "start", "stop", "str", "string", "take", "test", "text",
    "time", "top", "try", "two", "type", "types", "ui", "uri", "url", "urls", "use", "used", "user", "users", "value", "values", "view",
    "what", "when", "where", "who", "why", "word", "work", "write", "xml", "yes", "you", "your",
];

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Worth {
    Skipped,
    Plain,
    More,
}

struct Part {
    word: String,
    worth: Worth,
    entry: Option<Entry>,
}

/// A name from code, or a word with a hyphen, that is not among the words as a whole.
fn name(whole: &str, bare: &str, look: &dyn Fn(&str) -> Option<Entry>) -> Asked {
    let path = bare.replace("::", ".").replace("->", ".");
    if !path
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c))
    {
        return Asked::Other;
    }
    let pieces = split(&path);
    // `URLs`, which came out of the taking apart as `URL`.
    if let ([only], true) = (&pieces[..], bare.chars().all(char::is_alphabetic)) {
        return match look(only) {
            Some(entry) => Asked::Known(entry),
            None => unknown(bare),
        };
    }
    // `e-book` is `ebook` before it is a book.
    if let Some((letter, rest)) = bare.split_once('-') {
        if letter.len() == 1 && rest.chars().all(char::is_alphabetic) {
            if let Some(entry) = seek(&format!("{letter}{rest}"), look) {
                return Asked::Known(entry);
            }
        }
    }

    let count = pieces.len();
    let parts: Vec<Part> = pieces
        .into_iter()
        .filter_map(|word| {
            let worth = match &word[..] {
                word if SKIPPED.contains(&word) => Worth::Skipped,
                word if PLAIN.contains(&word) => Worth::Plain,
                // Two letters are in a dictionary for many things, and seldom for the one meant.
                word if word.len() > 2 => Worth::More,
                _ => return None,
            };
            Some(Part {
                entry: look(&word),
                word,
                worth,
            })
        })
        .collect();
    if random(&path, count, &parts) {
        return Asked::Other;
    }

    let more: Vec<&Part> = parts
        .iter()
        .filter(|part| part.worth == Worth::More)
        .collect();
    let mut found: Vec<&Part> = Vec::new();
    for &part in &more {
        // `file` and `files` are one word.
        let same = |other: &&Part| {
            other.entry.as_ref().map(|entry| &entry.word)
                == part.entry.as_ref().map(|entry| &entry.word)
        };
        if part.entry.is_some() && !found.iter().any(same) {
            found.push(part);
        }
    }
    // The longer words are the rarer ones.
    while found.len() > PARTS {
        let shortest = (0..found.len())
            .rev()
            .min_by_key(|&at| found[at].word.len());
        found.remove(shortest.unwrap_or(0));
    }
    if more.is_empty() {
        let known = parts.iter().filter(|part| part.entry.is_some());
        found.extend(known.max_by_key(|part| (part.worth, part.word.len())));
    }
    if !found.is_empty() {
        return Asked::Parts(
            found
                .into_iter()
                .filter_map(|part| part.entry.clone())
                .collect(),
        );
    }

    // Digits, dots, an @ or stray letters: it may be a password, a host or somebody's name.
    let safe = !whole.contains(|c: char| c.is_ascii_digit() || c == '.' || c == '@');
    match &more[..] {
        [_, ..]
            if safe
                && bare.matches('-').count() == 1
                && bare.chars().all(|c| c.is_alphabetic() || c == '-') =>
        {
            unknown(bare)
        }
        [only] if safe && parts.len() == count => unknown(&only.word),
        _ => Asked::Other,
    }
}

/// `getURLFromId` → `get`, `url`, `from`, `id`. Digits go with what is not a letter.
fn split(name: &str) -> Vec<String> {
    let mut pieces = Vec::new();
    for run in name.split(|c: char| !c.is_ascii_alphabetic()) {
        let letters = run.as_bytes();
        let small = |at: usize| letters.get(at).is_some_and(u8::is_ascii_lowercase);
        let mut start = 0;
        for at in 1..=letters.len() {
            // The `s` of `URLs` and `userIDs` begins no word.
            let plural = |s: usize| {
                s >= start + 2
                    && letters.get(s) == Some(&b's')
                    && !small(s + 1)
                    && !small(s - 1)
                    && !small(s - 2)
            };
            let ends = at == letters.len()
                || !small(at) && small(at - 1)
                || !small(at) && small(at + 1) && !plural(at + 1);
            if ends {
                let end = if plural(at - 1) { at - 1 } else { at };
                pieces.push(run[start..end].to_ascii_lowercase());
                start = at;
            }
        }
    }
    pieces.retain(|piece| !piece.is_empty());
    pieces
}

/// Letters that were drawn by lot also fall into words, but short ones, and few that mean anything.
fn random(name: &str, pieces: usize, parts: &[Part]) -> bool {
    let long = name.chars().filter(char::is_ascii_alphanumeric).count();
    let sense = |part: &&Part| {
        part.entry.is_some()
            || part.worth != Worth::More
            || part.word.len() > 4 && likely(&part.word)
    };
    let meant: usize = parts.iter().filter(sense).map(|part| part.word.len()).sum();
    pieces > 3 && long * 2 < pieces * 5 || long > 15 && meant * 2 < long
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Asked {
        super::read(text, Lang::Chinese)
    }

    fn read_with(text: &str, look: &dyn Fn(&str) -> Option<Entry>) -> Asked {
        super::read_with(text, look, Lang::Chinese)
    }

    #[test]
    fn one_read_looks_up_a_missing_word_or_repeated_part_only_once() {
        for (text, expected) in [
            ("Pavara", vec!["Pavara"]),
            ("(Pavara!)", vec!["(Pavara!)", "Pavara"]),
            ("fileFileFile", vec!["fileFileFile", "file"]),
        ] {
            let tried = std::cell::RefCell::new(Vec::new());
            let lookup = remember(|word| {
                tried.borrow_mut().push(word.to_owned());
                look(word)
            });
            assert_eq!(read_with(text, &lookup), read_with(text, &look));
            assert_eq!(*tried.borrow(), expected);
        }
    }

    #[test]
    fn a_form_keeps_its_case_and_non_ascii_misses_are_exact() {
        let lookup = remember(|word| match word {
            "FILES" | "files" => Some(Entry {
                word: "file".into(),
                form: Some(word.into()),
                ..Entry::default()
            }),
            "café" => look(word),
            _ => None,
        });
        assert_eq!(lookup("missing"), None);
        for form in ["FILES", "files", "FILES"] {
            assert_eq!(lookup(form).unwrap().form.as_deref(), Some(form));
        }
        assert_eq!(lookup("CAFé"), None);
        assert_eq!(lookup("café"), look("café"));
    }

    #[test]
    fn a_chinese_word_is_one_in_english_whatever_it_looks_like() {
        for word in ["爱", "是不是", "怎么了", "無處不在", "卡拉OK"] {
            assert_eq!(
                super::read(word, Lang::English),
                Asked::Chinese(word.into())
            );
        }
        for text in ["明天下午三点开会", "我们明天去", "密码abc123"] {
            assert_eq!(super::read(text, Lang::English), Asked::Other, "{text}");
        }
        // What is not among them may be one all the same.
        assert_eq!(
            super::read("苹果树", Lang::English),
            Asked::Chinese("苹果树".into())
        );
    }

    /// A few words, in small letters and as they are asked for, but for the forms.
    fn look(word: &str) -> Option<Entry> {
        const WORDS: &str = "love|idempotent|quota|exceeded|ephemeral|port|http|server|url|id|ok|is|be|name|user|permission|denied|\
            don't|email|mail|etc.|look forward to|read|write|only|console|log|and/or|a|c|ant|bay|test|key|token|bearer|access|refresh|\
            window|location|vector|utf|parse|request|response|header|dry|force|state|art|café|override|go|man|polish|Polish|time|face";
        let (word, form) = match word {
            "files" | "file" => ("file", (word == "files").then(|| word.to_owned())),
            _ => (word, None),
        };
        (word == "file" || WORDS.split('|').any(|known| known == word)).then(|| Entry {
            word: word.to_owned(),
            form,
            ..Entry::default()
        })
    }

    /// `known love`, `parts quota exceeded`, `unknown rizz`, `chinese 幂等`, `nothing`, `other`.
    fn told(text: &str) -> String {
        match read_with(text, &look) {
            Asked::Nothing => "nothing".into(),
            Asked::Known(entry) => format!("known {}", entry.word),
            Asked::Parts(entries) => entries
                .iter()
                .fold("parts".into(), |told, entry| told + " " + &entry.word),
            Asked::Unknown(word) => format!("unknown {word}"),
            Asked::Chinese(text) => format!("chinese {text}"),
            Asked::Other => "other".into(),
        }
    }

    #[track_caller]
    fn check(table: &[(&str, &str)]) {
        let wrong: Vec<String> = table
            .iter()
            .filter(|(text, expected)| told(text) != *expected)
            .map(|(text, expected)| format!("{text:?}: {expected}, but was {}", told(text)))
            .collect();
        assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
    }

    #[test]
    fn nothing_is_left_of_marks() {
        check(&[
            ("", "nothing"),
            (" \t\r\n", "nothing"),
            ("\u{3000}\u{a0}\u{200b}\u{feff}", "nothing"),
            ("“”", "nothing"),
            ("（）。……", "nothing"),
            ("--- *** ---", "nothing"),
            ("🎉", "other"),
            ("❤️", "other"),
        ]);
    }

    #[test]
    fn a_word_is_known_with_its_marks_and_without() {
        check(&[
            ("love", "known love"),
            ("Love", "known love"),
            ("LOVE", "known love"),
            ("  love\r\n", "known love"),
            ("\u{3000}love\u{3000}", "known love"),
            ("ｌｏｖｅ", "known love"),
            ("lo\u{ad}ve", "known love"),
            ("“love,”", "known love"),
            ("(love)", "known love"),
            ("《love》。", "known love"),
            ("love?", "known love"),
            ("love ❤️", "known love"),
            ("#love", "known love"),
            ("Polish", "known Polish"),
            ("polish", "known polish"),
            ("etc.", "known etc."),
            ("a", "known a"),
            ("don't", "known don't"),
            ("don’t", "known don't"),
            ("‘don’t’", "known don't"),
            ("server's", "known server"),
            ("e-mail", "known email"),
            ("E‑mail", "known email"),
            ("café", "known café"),
            ("--force", "known force"),
            ("@Override", "known override"),
            ("URLs", "known url"),
            // Not the letter C.
            ("C++", "other"),
            ("C#", "other"),
        ]);
    }

    #[test]
    fn a_phrase_is_known_or_not_the_dictionary_s_business() {
        check(&[
            ("look forward to", "known look forward to"),
            ("Look  forward\u{a0}to.", "known look forward to"),
            ("and/or", "known and/or"),
            ("Permission denied", "unknown Permission denied"),
            ("permission\tdenied", "unknown permission denied"),
            ("deep learning", "unknown deep learning"),
            ("happy new year", "unknown happy new year"),
            ("Permission denied.", "other"),
            ("Fire him", "other"),
            ("I love rizz", "other"),
            ("server is dry", "other"),
            ("love xqzvkjwp", "other"),
            ("love sk-ant", "other"),
            ("love a1b2c3d4", "other"),
            ("read the user log", "other"),
            ("look forward\nto", "other"),
            ("love\nlove", "other"),
            ("The user quota was exceeded.", "other"),
            ("isIdempotent = true", "other"),
            ("love,love", "other"),
        ]);
        let phrase = |word: &str| (word == "permission denied").then(Entry::default);
        assert_eq!(
            read_with("Permission denied", &phrase),
            Asked::Known(Entry::default())
        );
    }

    #[test]
    fn a_name_from_code_is_taken_apart() {
        check(&[
            ("isIdempotent", "parts idempotent"),
            ("isIdempotent()", "parts idempotent"),
            ("user_quota_exceeded", "parts quota exceeded"),
            ("userQuotaExceeded", "parts quota exceeded"),
            ("EPHEMERAL_PORT", "parts ephemeral port"),
            ("$EPHEMERAL_PORT", "parts ephemeral port"),
            ("HTTPServer", "parts server"),
            ("HTTP2Server", "parts server"),
            ("getURLFromId", "parts url"),
            ("serverURLs", "parts server"),
            ("console.log", "parts console log"),
            ("window.location.href", "parts window location"),
            ("std::vector", "parts vector"),
            ("request->header", "parts request header"),
            ("--dry-run", "parts dry"),
            ("state-of-the-art", "parts state art"),
            ("utf8", "parts utf"),
            ("parse_utf8_2", "parts parse utf"),
            // The three longest, where they stood.
            (
                "parseServerRequestHeaderToken",
                "parts server request header",
            ),
            ("loveLoveLOVE", "parts love"),
            ("someFilesInFile", "parts file"),
            // One is left when there is no better.
            ("isOk", "parts ok"),
            ("toBe", "parts be"),
            ("userName", "parts name"),
            ("read-only", "parts only"),
            // The one worth asking about is not among the words.
            ("isFrobnicated", "unknown frobnicated"),
            ("user_frobnicate", "unknown frobnicate"),
            ("isEnshittification", "unknown enshittification"),
            ("frobnicateWibbles", "other"),
            ("frobnicate2", "other"),
            ("kubelet.conf", "other"),
            ("foo(bar)", "other"),
        ]);
    }

    #[test]
    fn one_word_that_is_not_among_them_may_be_asked_for() {
        check(&[
            ("doomscrolling", "unknown doomscrolling"),
            ("Kubernetes,", "unknown Kubernetes"),
            ("“rizz”", "unknown rizz"),
            ("_frobnicate", "unknown frobnicate"),
            ("shouldn't've", "unknown shouldn't've"),
            ("Rolls-Royce", "unknown Rolls-Royce"),
            ("naïve", "unknown naïve"),
            ("nginx", "unknown nginx"),
            ("kvm", "unknown kvm"),
            ("webhook", "unknown webhook"),
            ("qi", "unknown qi"),
            ("x", "other"),
            ("zzzz", "other"),
            ("pneumonoultramicroscopicsilicovolcanoconiosis", "other"),
            ("@frobnicate", "unknown frobnicate"),
            ("привет", "other"),
        ]);
    }

    #[test]
    fn kana_is_japanese() {
        check(&[
            ("食べる", "known 食べる"),
            ("「食べました」", "known 食べる"),
            ("ありがとう", "known ありがとう"),
            ("ねこ", "known 猫"),
            ("はしご。", "known はしご"),
            ("かう", "parts 買う 飼う"),
            // Not here, and may be asked for.
            ("ぽんぽこりん", "unknown ぽんぽこりん"),
            ("ズンドコ節", "unknown ズンドコ節"),
            // Sentences, and what may be one.
            ("明日は学校に行きます", "other"),
            ("昨日彼女と別れた。", "other"),
            ("会社を辞める", "other"),
            ("給料が上がった", "other"),
            ("本当？嘘でしょう", "other"),
            ("ねこ\nいぬ", "other"),
            ("パスab12", "other"),
            ("もの", "parts 物 者"),
        ]);
    }

    #[test]
    fn what_may_be_private_goes_nowhere() {
        check(&[
            ("sk-ant-xxx", "other"),
            ("sk-ant-api03-love", "other"),
            ("\"ghp_loveLoveLove\"", "other"),
            ("AKIAIOSFODNNEXAMPLE", "other"),
            ("eyJhbGciOiJIUzI", "other"),
            ("a1b2c3d4e5f6", "other"),
            ("deadbeef", "other"),
            ("0xBADF00D", "other"),
            ("#1a2b3c", "other"),
            ("3f2504e0-4f89-11d3-9a0c-0305e82c3301", "other"),
            ("d41d8cd98f00b204e9800998ecf8427e", "other"),
            ("dGhpcyBpcyBhIHNlY3JldA==", "other"),
            ("QmVhcmVyIHRva", "other"),
            ("xKjQpLmZaBcD", "other"),
            ("wJalrXUtnFEMIKMDENG", "other"),
            ("K7QX-2M9P-LOVE-88TZ", "other"),
            ("xqzvkjwp", "other"),
            ("SF1234567890", "other"),
            ("Tr0ub4dor&3", "other"),
            ("foo@bar.com", "other"),
            ("<foo@bar.com>", "other"),
            ("https://love.com/love", "other"),
            ("www.love.com", "other"),
            ("love.com", "other"),
            ("love.com.", "other"),
            ("localhost:8080", "other"),
            ("C:\\x", "other"),
            ("\"C:\\love\"", "other"),
            ("C:", "other"),
            ("C:/love", "other"),
            ("\\\\server\\love", "other"),
            ("/love", "other"),
            ("~/love", "other"),
            ("./love", "other"),
            ("love/", "other"),
            ("123", "other"),
            ("1,234.56", "other"),
            ("2026-12-31", "other"),
            ("+86 138 0000 0000", "other"),
            ("192.168.0.1", "other"),
            ("1️⃣", "other"),
        ]);
    }

    #[test]
    fn chinese_is_a_word_and_not_a_sentence() {
        check(&[
            ("幂等", "chinese 幂等"),
            ("无处不在", "chinese 无处不在"),
            ("\u{3000}无处不在\u{3000}", "chinese 无处不在"),
            ("「幂等」", "chinese 幂等"),
            ("幂等。", "chinese 幂等"),
            ("幂等，", "chinese 幂等"),
            ("爱", "chinese 爱"),
            ("我行我素", "chinese 我行我素"),
            ("史蒂夫·乔布斯", "chinese 史蒂夫·乔布斯"),
            (
                "一二三四五六七八九十百千",
                "chinese 一二三四五六七八九十百千",
            ),
            ("一二三四五六七八九十百千万", "other"),
            ("今天天气很好。", "other"),
            ("你好吗？", "other"),
            ("你好嗎", "other"),
            ("他們已經走了", "other"),
            ("你們週末去嗎", "other"),
            ("國際會議", "chinese 國際會議"),
            ("走吧!", "other"),
            ("我今天不想去上班", "other"),
            ("先查，再打开", "other"),
            ("幂等 接口", "other"),
            ("幂等\n接口", "other"),
            ("幂等 idempotent", "other"),
            ("幂等 (idempotent)", "other"),
            ("第3名", "other"),
        ]);
    }

    #[test]
    fn chinese_may_have_a_few_letters_in_it() {
        check(&[
            ("T恤", "chinese T恤"),
            ("Ｘ光", "chinese X光"),
            ("3D打印", "chinese 3D打印"),
            ("卡拉OK", "chinese 卡拉OK"),
            ("密码ab1c", "other"),
            ("密碼ab", "other"),
            ("帳號ab", "other"),
            ("账号love", "other"),
            ("爱a1b2", "other"),
            ("爱password", "other"),
            ("A座B座", "other"),
            ("微信13800000000", "other"),
        ]);
    }

    #[test]
    fn a_short_sentence_in_chinese_goes_nowhere() {
        let sentences = "明天下午三点开会|公司下个月裁员三百人|我今晚不回家|今晚开会。|今晚开会|我想辞职|他在开会|老王离婚了|\
            合同已经签了|吃了吗|这是谁的书|你多大年纪|妈妈住院了|今天是我的生日|老板是骗子";
        let expressions = "我行我素|我见犹怜|他山之石|一了百了|实事求是|自我介绍信|其他费用|了如指掌|是非分明|吉他手|酒吧|\
            机器学习工程师|供应链管理系统|不以物喜不以己悲|黑色星期五|中华人民共和国|存在主义|花呢";
        let wrong: Vec<&str> = sentences
            .split('|')
            .filter(|text| told(text) != "other")
            .chain(
                expressions
                    .split('|')
                    .filter(|text| told(text) != format!("chinese {text}")),
            )
            .collect();
        assert!(wrong.is_empty(), "{wrong:?}");
    }

    /// Whichever way its number is written.
    #[test]
    fn a_japanese_word_with_a_number_in_it_is_known() {
        check(&[
            ("１日", "known 1日"),
            ("1日", "known 1日"),
            ("２０歳", "known 20歳"),
            ("20歳", "known 20歳"),
            ("Ｔシャツ", "known Tシャツ"),
            // Those are in no dictionary, and may be anything.
            ("123日", "other"),
            ("138号码", "other"),
        ]);
    }

    /// With the words that come with the plug-in.
    #[test]
    fn a_phrase_is_no_sentence_and_a_sentence_no_phrase() {
        for text in [
            "deep learning",
            "use case",
            "social media",
            "data center",
            "happy birthday",
            "T恤",
            "3D打印",
        ] {
            assert_ne!(read(text), Asked::Other, "{text}");
        }
        for text in [
            "明天下午三点开会",
            "公司下个月裁员三百人",
            "I love him",
            "The server is down again",
        ] {
            assert_eq!(read(text), Asked::Other, "{text}");
        }
    }

    #[test]
    fn what_may_be_a_sentence_waits_for_the_person() {
        for word in [
            "rizz",
            "Rolls-Royce",
            "幂等",
            "无处不在",
            "3D打印",
            "エンシッティ",
            "ぽこ節",
        ] {
            assert!(at_once(word), "{word}");
        }
        for longer in [
            "deep learning",
            "请把文件发给王经理",
            "机器学习工程师",
            "ぽんぽこりん",
            "田中さんの家",
        ] {
            assert!(!at_once(longer), "{longer}");
        }
    }

    #[test]
    fn letters_drawn_by_lot_are_seldom_sent() {
        let mut seed = 7u32;
        let mut draw = |letters: &[u8], long: usize| -> String {
            let mut next = || {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                letters[(seed >> 16) as usize % letters.len()] as char
            };
            (0..long).map(|_| next()).collect()
        };
        let small = b"abcdefghijklmnopqrstuvwxyz";
        let both = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
        let all = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-_";
        let mut sent = |letters: &[u8], long: usize| {
            (0..2000)
                .filter(|_| told(&draw(letters, long)).starts_with("unknown"))
                .count()
        };
        for (letters, long, most) in [
            (&small[..], 8, 200),
            (small, 16, 60),
            (both, 10, 20),
            (both, 20, 2),
            (all, 12, 20),
            (all, 32, 0),
        ] {
            let sent = sent(letters, long);
            assert!(
                sent <= most,
                "{sent} of 2000, {long} long from {}",
                letters.len()
            );
        }
    }

    /// None of it may panic, whatever is copied.
    #[test]
    fn anything_can_be_read() {
        let bits = [
            "a", "B", "s", "9", "-", "'", ".", "::", "/", "@", "é", "ß", "İ", "幂", "🎉", " ",
            "\n", "\u{301}", "_",
        ];
        for a in bits {
            for b in bits {
                for c in bits {
                    for d in bits {
                        told(&[a, b, c, d].concat());
                    }
                }
            }
        }
        assert_eq!(told(&"love ".repeat(100_000)), "other");
        assert_eq!(told(&"a".repeat(100_000)), "other");
    }
}
