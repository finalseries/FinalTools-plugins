//! A passage: what is no word for a dictionary, and is put into another language. Whether a text is one, and from which language
//! into which, is told here by its letters and its commonest words, without asking anybody.
//!
//! One language: the letters and words by which languages are told apart.

use crate::japanese::kana;
use crate::kinds::{Lang, Tongue};
use crate::terms::han;

/// Which way a passage goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// Into the language of the interface, for the person to read.
    Home,
    /// Out of it, for somebody else to read.
    Away,
}

/// Chinese of fewer characters than this is a name or an expression, unless it is marked as a sentence.
const SENTENCE: usize = 8;
const MARKED: usize = 3;
/// The same of English, in words.
const WORDS: usize = 4;

/// What becomes of a text that was copied and nobody has said anything about. `own`: a sentence in the person's own language is
/// one to translate too.
pub fn copied(text: &str, lang: Lang, own: bool) -> Option<Way> {
    if foreign(text, lang) {
        Some(Way::Home)
    } else {
        (own && sentence(text, lang)).then_some(Way::Away)
    }
}

/// The same of a text that is behind the keyword, and so is meant to be looked up or translated, whatever it looks like. One
/// word in Latin letters, a number, an address or a key is no passage.
pub fn meant(text: &str, lang: Lang) -> Option<Way> {
    let words = words(text);
    let count = count(&words);
    let close = count.han + count.kana + count.hangul;
    let spoken = words.iter().filter(|w| w.contains(char::is_alphabetic));
    if close < 2 && (spoken.count() < 2 || count.latin + count.apart < 3) {
        return None;
    }
    let others = count.latin + count.apart;
    let own = match lang {
        Lang::Chinese => {
            // Japanese has kana between its Chinese characters, and Chinese with some English in it is Chinese.
            count.han > 0 && (count.kana + count.hangul) * 4 < count.han && others <= count.han * 4
        }
        Lang::English => count.latin > close * 3 + count.apart && !not_english(text),
    };
    Some(if own { Way::Away } else { Way::Home })
}

/// Whether the direction may be the wrong one, so that the person is offered the other: a text in two languages, or one in Latin
/// letters where English is the person's own.
pub fn unsure(text: &str, lang: Lang) -> bool {
    let count = count(&words(text));
    let close = count.han + count.kana + count.hangul;
    match lang {
        Lang::Chinese => count.han >= 2 && close - count.han + count.latin + count.apart >= 4,
        Lang::English => count.latin >= 4,
    }
}

/// What a passage is in, where that is a language whose words can be looked up here.
pub fn tongue(text: &str, lang: Lang) -> Option<Tongue> {
    let words = words(text);
    let count = count(&words);
    let close = count.han + count.kana + count.hangul;
    if count.hangul * 4 >= close.max(1) || count.apart > count.latin + close {
        None
    } else if count.kana * 4 >= close.max(1) {
        Some(Tongue::Japanese)
    } else if close * 3 > count.latin {
        (lang == Lang::English).then_some(Tongue::Chinese)
    } else {
        let common = |of: &[&str]| words.iter().filter(|w| of.contains(&&*bare(w))).count();
        let english = common(ENGLISH) + common(SHARED) >= common(OTHERS);
        (lang == Lang::Chinese && english).then_some(Tongue::English)
    }
}

/// Letters of each kind.
#[derive(Default)]
struct Count {
    han: usize,
    kana: usize,
    hangul: usize,
    latin: usize,
    /// Of any other alphabet.
    apart: usize,
    /// Signs that code has more of than a sentence.
    marks: usize,
}

fn count(words: &[&str]) -> Count {
    let mut count = Count::default();
    for c in words.iter().flat_map(|w| w.chars()) {
        match c {
            _ if kana(c) => count.kana += 1,
            _ if han(c) => count.han += 1,
            '\u{ac00}'..='\u{d7a3}' => count.hangul += 1,
            _ if mark(c) => count.marks += 1,
            _ if c.is_ascii_alphabetic() => count.latin += 1,
            '\u{c0}'..='\u{24f}' | '\u{1e00}'..='\u{1eff}' if c.is_alphabetic() => {
                count.latin += 1;
            }
            _ if c.is_alphabetic() => count.apart += 1,
            _ => {}
        }
    }
    count
}

fn bare(word: &str) -> String {
    word.trim_matches(|c: char| !c.is_alphabetic())
        .to_lowercase()
}

/// Whether `text` is a whole sentence in the language of the interface. A name, a heading or code that was copied is to be left
/// alone: the person most likely wants to search for it.
fn sentence(text: &str, lang: Lang) -> bool {
    if code(text) || gives(text) {
        return false;
    }
    let words = words(text);
    let count = count(&words);
    match lang {
        Lang::Chinese => {
            let marked = text.contains(['。', '！', '？', '，', '；', '…', '!', '?']);
            let enough = count.han >= if marked { MARKED } else { SENTENCE };
            let others = count.kana + count.hangul + count.apart;
            enough && others == 0 && count.latin <= count.han * 4 && count.marks < count.han * 2
        }
        Lang::English => {
            let common = words.iter().any(|w| {
                let word = bare(w);
                ENGLISH.contains(&&*word) || SHARED.contains(&&*word)
            });
            let spoken = words.iter().filter(|w| w.contains(char::is_alphabetic));
            common
                && spoken.count() >= WORDS
                && count.latin > count.marks * 6
                && count.latin > (count.han + count.kana + count.hangul) * 3 + count.apart
                && !not_english(text)
        }
    }
}

/// Whether the person is not taken to read `text` in the language of the interface.
fn foreign(text: &str, lang: Lang) -> bool {
    match lang {
        Lang::Chinese => not_chinese(text),
        Lang::English => not_english(text),
    }
}

/// A line of code ends like this. A sentence that does is taken for one as well, also when its last word is an address: whether
/// `git clone https://a.b/c.git;` is a command nobody can tell by its looks.
fn code(text: &str) -> bool {
    let code = |line: &str| line.trim_end().ends_with([';', '{', '}']);
    text.lines().any(code)
}

/// Where in `word` the address begins, if there is one.
fn address(word: &str) -> Option<usize> {
    let is_one = |at: usize| {
        let start = word.as_bytes()[at..].get(..4).unwrap_or_default();
        start.eq_ignore_ascii_case(b"www.") || word[at..].starts_with("://")
    };
    word.char_indices().map(|(at, _)| at).find(|at| is_one(*at))
}

/// The words, without the addresses among them. What is written right at an address, as in Chinese, goes with it: where one
/// begins and ends cannot be told for certain, as it may have any character in it. Then only the rest counts, and where that
/// is too little nothing is offered, which takes nothing from anybody: the text can still be asked about.
fn words(text: &str) -> Vec<&str> {
    let words = text.split_whitespace();
    words.filter(|w| address(w).is_none()).collect()
}

/// What is before, between and behind the addresses, each for itself: what opens before one may end in it, and its own signs say
/// nothing of the text. It has neither `"` nor the `](` of a link in it, and what ends a sentence, a bracket or the quote right
/// before it is not taken for its end. Where that quote goes on behind it, both are one.
fn pieces(text: &str) -> Vec<String> {
    let (mut all, mut piece) = (Vec::new(), String::new());
    for mut word in text.split_inclusive(char::is_whitespace) {
        while let Some(at) = address(word) {
            piece += word[..at].trim_end_matches(|c: char| c.is_ascii_alphanumeric());
            let quote = piece.chars().last().filter(|c| "\"'`".contains(*c));
            let ends = |c: char| c.is_whitespace() || ")]>.,:;".contains(c) || Some(c) == quote;
            word = &word[at..];
            // The first of both, and nothing is looked at twice: a text may be long.
            let signs = word.char_indices();
            let mut end = signs.filter(|(at, c)| *c == '"' || word[*at..].starts_with("]("));
            let end = end.next().map(|(at, _)| at);
            word = &word[end.unwrap_or_else(|| word.trim_end_matches(ends).len())..];
            if quote.is_none_or(|quote| word.starts_with(quote)) {
                all.push(std::mem::take(&mut piece));
            }
        }
        piece += word;
    }
    all.push(piece);
    all
}

/// Something is given a value or a name, or there is a text in quotes among what is in brackets, as in any language of code. In
/// a sentence these signs are hardly ever there, and where they are, nothing is offered, which takes nothing from anybody.
fn gives(text: &str) -> bool {
    let name = |after: &str| after.trim_start().starts_with(':');
    let named = |text: &str, sign| text.split(sign).skip(1).any(name);
    let gives = |piece: &String| {
        piece.contains('=') || named(piece, '"') || named(piece, '\'') || quotes(piece)
    };
    let all = pieces(text);
    all.iter().any(gives) || all.iter().flat_map(|p| p.lines()).any(given)
}

/// A word of a command, and then a text in quotes that has another script in it, as in `echo "早"` and `title: "To do: 早"`. In
/// one that has none it is the only word before it, and nothing comes after.
fn given(line: &str) -> bool {
    let name = |c: char| c.is_ascii_lowercase() || "-_.:".contains(c);
    let alone = line.split_once(' ').is_some_and(|(word, text)| {
        let in_quotes = |sign| text.len() > 1 && text.starts_with(sign) && text.ends_with(sign);
        word.starts_with(|c: char| c.is_ascii_lowercase())
            && word.chars().all(name)
            && (in_quotes('"') || in_quotes('\''))
    });
    if alone {
        return true;
    }
    let Some(other) = line.find(|c| c >= '\u{250}') else {
        return false;
    };
    let mut open = None;
    let mut signs = line[..other].char_indices();
    while let Some((at, c)) = signs.next() {
        match open {
            // `\"` ends nothing, and in PowerShell a backtick is before it.
            Some(('"', _)) if c == '\\' || c == '`' => _ = signs.next(),
            Some((sign, _)) if sign == c => open = None,
            None if c == '"' || c == '`' || c == '\'' && begins(&line[..at]) => {
                open = Some((c, at))
            }
            _ => {}
        }
    }
    open.is_some_and(|(_, at)| line[..at].contains(|c: char| c.is_ascii_alphabetic()))
}

/// A text in quotes is within brackets, however deep and after whatever else. A `'` may be an apostrophe, as in `(l'autre)`:
/// that comes right after a letter, and what is before it is no kind of text that Python has, as in `f'`.
fn quotes(text: &str) -> bool {
    let mut open = 0;
    text.char_indices().any(|(at, c)| {
        match c {
            '(' | '[' => open += 1,
            ')' | ']' if open > 0 => open -= 1,
            _ => {}
        }
        open > 0 && (matches!(c, '"' | '`') || c == '\'' && begins(&text[..at]))
    })
}

/// Whether a text in `'` may begin after `before`.
fn begins(before: &str) -> bool {
    let word = before.rsplit(|c: char| !c.is_alphanumeric()).next();
    let kinds = [
        "", "f", "r", "b", "u", "t", "fr", "rf", "br", "rb", "tr", "rt",
    ];
    word.is_some_and(|w| kinds.contains(&w.to_ascii_lowercase().as_str()))
}

fn mark(c: char) -> bool {
    matches!(
        c,
        '{' | '}' | '<' | '>' | '=' | '\\' | '|' | '_' | '$' | '@' | '#' | '`' | '0'..='9'
    )
}

/// Words that an English passage has at least one of, some that are as common in others, and some of both: with those it
/// depends on how many others there are.
const ENGLISH: &[&str] = &[
    "the", "and", "to", "are", "were", "be", "it", "its", "that", "this", "with", "you", "your",
    "they", "he", "she", "his", "my", "not", "have", "from", "by", "or", "if", "can", "when",
    "what", "how", "please", "but", "our", "their", "there", "which", "would",
];
const SHARED: &[&str] = &[
    "i", "was", "is", "of", "for", "at", "we", "will", "her", "has", "had", "all",
];
const OTHERS: &[&str] = &[
    "le", "les", "des", "est", "et", "une", "pour", "que", "qui", "dans", "pas", "el", "los",
    "las", "es", "una", "para", "con", "por", "del", "como", "der", "das", "und", "ist", "ein",
    "eine", "nicht", "den", "mit", "auf", "il", "che", "di", "non", "sono", "della", "um", "uma",
    "não", "com", "het", "een", "van", "niet", "att", "och", "som",
];

/// A passage in another script, or in Latin letters that no English word is among: then a letter English does not have, or
/// words common elsewhere, show that it is no name or title.
fn not_english(text: &str) -> bool {
    if code(text) || gives(text) {
        return false;
    }
    let words = words(text);
    let (mut latin, mut beyond, mut close, mut apart, mut marks) = (0, 0, 0, 0, 0);
    for c in words.iter().flat_map(|w| w.chars()) {
        match c {
            _ if c.is_ascii_alphabetic() => latin += 1,
            // `×` and `÷` are among them.
            '\u{c0}'..='\u{24f}' | '\u{1e00}'..='\u{1eff}' if c.is_alphabetic() => beyond += 1,
            _ if mark(c) => marks += 1,
            // Chinese, Japanese and Korean say as much in fewer, and the first two have no spaces.
            '\u{3041}'..='\u{30fa}' | '\u{3400}'..='\u{9fff}' | '\u{ac00}'..='\u{d7a3}' => {
                close += 1
            }
            _ if c.is_alphabetic() => apart += 1,
            _ => {}
        }
    }
    let spoken = words.iter().filter(|w| w.contains(char::is_alphabetic));
    if close >= 4 || apart >= 4 && spoken.count() >= 2 {
        let others = close * 3 + apart;
        // A date is among them, and with a sign of code it is none.
        let mut all = words.iter().flat_map(|w| w.chars());
        let signs = all.any(|c| mark(c) && !c.is_ascii_digit());
        return others >= latin + beyond && (!signs || others > marks * 6);
    }
    let plain = |w: &&str| w.trim_matches(|c: char| !c.is_alphabetic()).to_lowercase();
    let words: Vec<String> = words.iter().map(plain).filter(|w| !w.is_empty()).collect();
    let common = |of: &[&str]| words.iter().filter(|w| of.contains(&w.as_str())).count();
    let (others, shared) = (common(OTHERS), common(SHARED));
    // `café` and `Zoë` are in English as well, and a name may have any letter: one word like that shows nothing by itself.
    let loan = |c: char| c.is_ascii() || !c.is_alphabetic() || "àâçèéêëîïñóôöûü".contains(c);
    let strange = words.iter().filter(|w| !w.chars().all(loan)).count();
    let marked = beyond > 0 && shared == 0 && (others >= 1 || strange >= 2);
    let shown = others >= 2 && others > shared || marked;
    words.len() >= 3 && common(ENGLISH) == 0 && shown && latin + beyond > marks * 6
}

/// Two words or more, or a run of kana or hangul, which have no spaces to count. A line of code or of data is neither, and
/// addresses in it do not count.
fn not_chinese(text: &str) -> bool {
    if code(text) {
        return false;
    }
    let words = words(text);
    let (mut letters, mut han, mut asian, mut marks) = (0, 0, 0, 0);
    for c in words.iter().flat_map(|w| w.chars()) {
        match c {
            '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' => han += 1,
            '\u{3041}'..='\u{30fa}' | '\u{ac00}'..='\u{d7a3}' => asian += 1,
            _ if mark(c) => marks += 1,
            _ if c.is_alphabetic() => letters += 1,
            _ => {}
        }
    }
    // Chinese with some English in it is read as it is. Japanese has kana between its Chinese characters.
    if asian >= 4 {
        return asian * 4 >= han;
    }
    // "I agree." is two, "A B" is none.
    let length = |word: &&str| word.chars().filter(|c| c.is_alphabetic()).count();
    let (mut some, mut longest) = (0, 0);
    for count in words.iter().map(length).filter(|n| *n > 0) {
        some += 1;
        longest = longest.max(count);
    }
    some >= 2 && longest >= 2 && letters > han * 4 && letters > marks * 6
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sign_between_numbers_is_no_letter() {
        assert!(!not_english("Length × Width × Height"));
        assert!(!not_english("Length ÷ Width ÷ Height"));
        assert!(!not_english("const 使用者名称 = 123456"));
        assert!(not_english("2026年12月31日去北京"));
        let asks = "明天下午三点开会 https://example.com/?q=':test'";
        assert!(not_english(asks));
        assert!(not_english("Tom's 明天下午三点开会"));
        let first = "https://example.com/Products('123') 明天下午三点开会";
        assert!(not_english(first));
        assert!(not_english("See \"https://example.com\" 明天下午三点开会"));
        assert!(not_english("https://example.com \"明天下午三点开会\""));
        let link = "[参考](https://example.com) 请先运行 `git pull`，然后再重新启动电脑";
        assert!(not_english(link));
        let link = "[说明](https://example.com/wiki/Foo_(bar)?v=1) 明天下午三点开会";
        assert!(not_english(link));
        let open = "https://example.com/?q=( \"明天下午三点开会\"";
        assert!(not_english(open));
        let within = "(参考 https://example.com) \"明天下午三点开会\"";
        assert!(not_english(within));
        let more = "https://example.com/foo)?v=1 明天下午三点开会";
        assert!(not_english(more));
        assert!(not_english("- \"明天下午三点开会\""));
        let link = "参考 [https://example.com](https://example.com) \"明天下午三点开会\"";
        assert!(not_english(link));
        assert!(not_english(&"甲 https://a.b ".repeat(100_000)));
        assert!(not_english("https://[::1]/?v=1 明天下午三点开会"));
        assert!(not_english("https://me@[::1]/?v=1 明天下午三点开会"));
        assert!(not_english("[https://a.b] \"明天下午三点开会\""));
        let name = "See https://example.com/rockin' 明天下午三点开会";
        assert!(not_english(name));
        let name = "See https://example.com/rockin': 明天下午三点开会";
        assert!(not_english(name));
        let name = "See https://example.com/it's 明天下午三点开会";
        assert!(not_english(name));
        assert!(not_english("Er sagte \"das ist nicht mein Hund\""));
        assert!(!not_english("echo \"Das ist nicht mein Hund\""));
        assert!(not_english("他说:\"明天下午三点开会\""));
        assert!(not_english("请先运行 `git pull`，然后再重新启动电脑"));
        assert!(not_english(
            "Elle m'a dit \"à demain\" et puis les autres sont partis."
        ));
        assert!(not_english("他说“明天(星期五)下午三点开会”"));
        assert!(not_english(
            "Les élèves sont dans la salle (l'autre est fermée)."
        ));
        // What is in an address is no sign of code.
        assert!(not_english("2026年12月31日去北京 https://example.com/?a=1"));
        assert!(not_english("明天下午三点开会 <https://example.com/docs>"));
        assert!(not_english(
            "明天下午三点开会 https://example.com/Products('123')"
        ));
        // With nothing else there is nothing to translate, whatever is written right at it.
        for only in [
            "https://example.com/首页：中文使用指南",
            "<https://example.com/首页（中文使用指南）>",
            "WWW.example.com/中文使用指南",
            "（www.example.com/中文使用指南）",
            "git+https://example.com/中文使用指南 git+ssh://example.org/b.git",
            "Пушкин https://example.com",
        ] {
            assert!(!not_english(only) && !not_chinese(only), "{only}");
        }
        // Words that English has as well.
        assert!(not_english("I documenti non sono disponibili."));
        assert!(not_english("Das ist nicht was ich wollte."));
        assert!(not_english("Dit is een test van het systeem"));
        assert!(!not_english("The café was closed for all of us"));
        assert!(!not_english("Café Zoë is open for all"));
        assert!(!not_english("Café opens tomorrow."));
        assert!(!not_english("Škoda opens tomorrow."));
        assert!(!not_english("const 网页地址 = \"https://example.com\""));
        assert!(not_english("Żółta łódź płynie powoli"));
        assert!(not_english("Dosya başka bir yerde açık"));
        for code in [
            "let address = \"https://example.com/a\";",
            "const 网页地址 = \"https://a.b\";",
            "const msg = \"明天下午三点开会 https://example.com/docs\";",
            "const msg = '明天下午三点开会 https://example.com/docs';",
            "const msg = \"明天下午三点开会 https://example.com/docs\".trim();",
            "background: url(https://example.com/bg.png);",
            "print('明天下午三点开会 https://example.com/docs');",
            "git remote add origin https://example.com/repo.git;",
            "print('明天下午三点开会 https://example.com/docs')",
            "print('https://example.com/docs 明天下午三点开会')",
            "msg=\"https://example.com/docs 明天下午三点开会\"",
            "print( \"明天下午三点开会\" )",
            "print(\n  '明天下午三点开会'\n)",
            "labels[\"https://example.com/docs\"]=\"明天 下午三点开会\"",
            "print(f\"明天有{n}場會議\")",
            "print(f'明天有{n}場會議')",
            "print(rb'明天下午三点开会')",
            "Console.WriteLine($@\"明天有{n}場會議\")",
            "println!(r#\"明天下午三点开会\"#)",
            "[f\"明天有{n}場會議\"]",
            "print(n, \"明天下午三点开会\")",
            "print(len(items), \"明天下午三点开会\")",
            "print(items[at(0)], '明天下午三点开会')",
            "print (42, \"明天下午三点开会\")",
            "[1, \"明天下午三点开会\"]",
            "[1, '明天下午三点开会']",
            "\"title\": \"明天下午三点开会\",",
            "'title': '明天下午三点开会',",
            "title: '明天下午三点开会'",
            "console.log(String.raw`明天下午三点开会`)",
            "echo \"明天下午三点开会\"",
            "git commit -m \"明天下午三点开会\"",
            "echo \"Reminder: 明天下午三点开会\"",
            "echo 'first' '明天下午三点开会'",
            "'https://example.com': '明天下午三点开会'",
            "echo \"https://example.com 明天下午三点开会\"",
            "echo \"Say \\\"明天下午三点开会\\\"\"",
            "Write-Output \"He said `\"明天下午三点开会`\"\"",
            "echo \"Café: 明天下午三点开会\"",
            "echo 'Reminder: 明天下午三点开会'",
        ] {
            assert!(!not_chinese(code) && !not_english(code), "{code}");
        }
    }

    const WAYS: [Lang; 2] = [Lang::Chinese, Lang::English];

    #[test]
    fn a_copied_passage_in_another_language_comes_home() {
        for text in [
            "It is safe to retry failed requests.",
            "blorp zzyzx",
            "I agree.",
            "I understand.",
            "See https://example.com/a for the details",
            "Les requêtes échouées peuvent être relancées.",
            "失敗したリクエストは再試行できます",
            "실패한 요청은 다시 시도할 수 있습니다",
            "In 2026 the quota was raised to 500 requests,\nand it is reset every hour.",
        ] {
            assert_eq!(
                copied(text, Lang::Chinese, false),
                Some(Way::Home),
                "{text}"
            );
            assert_eq!(meant(text, Lang::Chinese), Some(Way::Home), "{text}");
        }
        for text in [
            "明天下午三点开会",
            "失敗したリクエストは再試行できます",
            "실패한 요청은 다시 시도할 수 있습니다",
            "Повторите попытку позже",
            "Les requêtes échouées peuvent être relancées.",
            "Das ist nicht mein Hund",
            "No se puede abrir el archivo para editar los datos",
        ] {
            assert_eq!(
                copied(text, Lang::English, false),
                Some(Way::Home),
                "{text}"
            );
            assert_eq!(meant(text, Lang::English), Some(Way::Home), "{text}");
        }
    }

    #[test]
    fn a_copied_sentence_of_ones_own_goes_away_where_that_is_wanted() {
        for (lang, text) in [
            (Lang::Chinese, "明天下午三点开会"),
            (Lang::Chinese, "我同意。"),
            (Lang::Chinese, "你到了吗？"),
            (
                Lang::Chinese,
                "请把 pull request 的标题改成中文，再通知大家",
            ),
            (Lang::Chinese, "2026年12月31日去北京的票已经买好了"),
            (
                Lang::Chinese,
                "参考 https://example.com/docs 里的做法，今天改完",
            ),
            (Lang::English, "It is safe to retry failed requests."),
            (Lang::English, "The café on the corner is open"),
            (Lang::English, "Can you send it to me?"),
        ] {
            assert_eq!(copied(text, lang, true), Some(Way::Away), "{text}");
            assert_eq!(copied(text, lang, false), None, "{text}");
            assert_eq!(meant(text, lang), Some(Way::Away), "{text}");
        }
    }

    #[test]
    fn what_was_copied_and_is_no_sentence_is_left_alone() {
        for text in [
            "",
            "ubiquitous",
            "供应链",
            "供应链管理系统",
            "张三",
            "print(\"明天下午三点开会\")",
            "title: '明天下午三点开会，别忘了'",
            "const 使用者名称 = 123456",
            "https://example.com/a b",
            "https://example.com/こんにちは",
            "https://example.com/한국어문서 https://example.com/일본어문서",
            "www.example.com/こんにちは",
            "https://example.com/首页：中文使用指南，第一章",
            "A B",
            "let x = foo(bar); if (x) { return 0; }",
            "SELECT id, name FROM users WHERE id = 1;",
            "2026-12-31 08:00 12.50 USD",
        ] {
            assert_eq!(copied(text, Lang::Chinese, true), None, "{text}");
        }
        for text in [
            "Export Backup Now",
            "blorp zzyzx",
            "明天",
            "https://example.com/한국어문서",
            "let größe = zahl(eins, zwei);",
            "echo \"it is safe to retry\"",
            "12,50 € 2026-12-31 08:00",
        ] {
            assert_eq!(copied(text, Lang::English, true), None, "{text}");
        }
    }

    #[test]
    fn behind_the_keyword_whatever_says_something_is_a_passage() {
        for (text, chinese, english) in [
            ("我同意", Way::Away, Way::Home),
            ("你好", Way::Away, Way::Home),
            ("把 README 和 CHANGELOG 都更新一下", Way::Away, Way::Home),
            ("deep fake", Way::Home, Way::Away),
            ("食べた人は誰", Way::Home, Way::Home),
            ("The song 後来 by René is on the list", Way::Home, Way::Away),
            ("Привет всем", Way::Home, Way::Home),
        ] {
            assert_eq!(meant(text, Lang::Chinese), Some(chinese), "{text}");
            assert_eq!(meant(text, Lang::English), Some(english), "{text}");
        }
        for text in [
            "",
            "ubiquitous",
            "Tr0ub4dor&3",
            "sk-ant-api03-abcdefghijklmnopqrstuvwxyz",
            "https://example.com/a",
            "2048",
            "2026-12-31 08:00",
            "A B",
            "爱",
        ] {
            for lang in WAYS {
                assert_eq!(meant(text, lang), None, "{text}");
            }
        }
    }

    #[test]
    fn a_passage_in_two_languages_may_go_either_way() {
        assert!(unsure("请把 pull request 的标题改一下", Lang::Chinese));
        assert!(!unsure("请把标题改一下", Lang::Chinese));
        assert!(!unsure("It is safe to retry.", Lang::Chinese));
        // French without a word that gives it away is taken for English.
        assert!(unsure("Bonjour mes amis", Lang::English));
        assert!(!unsure("明天下午三点开会", Lang::English));
    }

    #[test]
    fn words_are_picked_only_out_of_what_can_be_looked_up() {
        for (text, chinese, english) in [
            ("It is safe to retry.", Some(Tongue::English), None),
            ("Retry failed requests", Some(Tongue::English), None),
            ("Les requêtes échouées dans la salle", None, None),
            (
                "失敗したリクエスト",
                Some(Tongue::Japanese),
                Some(Tongue::Japanese),
            ),
            ("明天下午三点开会", None, Some(Tongue::Chinese)),
            ("실패한 요청은 다시", None, None),
            ("Привет всем", None, None),
        ] {
            assert_eq!(tongue(text, Lang::Chinese), chinese, "{text}");
            assert_eq!(tongue(text, Lang::English), english, "{text}");
        }
    }
}
