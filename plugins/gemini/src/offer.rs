//! What the result list offers for a text that was copied: a passage in another language can be put into that of the
//! interface, Chinese or English. Nothing is sent for it before the person presses Enter on that row.

use ft_plugin_guest::core::process::AskFrom;
use ft_plugin_guest::core::protocol::Answer;
use lang::{tr, trf, Lang};

/// What is asked for `text`. The translation is to be in the language of the interface.
pub fn question(text: &str) -> String {
    trf!(
        "把下面的文字翻译成中文，只写译文：\n\n{text}",
        "Translate the text below into English. Write only the translation:\n\n{text}"
    )
}

pub fn offer(text: &str, from: AskFrom) -> Option<Answer> {
    (from == AskFrom::Attached && foreign(text)).then(|| Answer {
        title: tr!("用 问 AI 翻译", "Translate with Ask AI").into(),
        text: text.into(),
        enter: tr!("翻译", "Translate").into(),
        offer: true,
        ..Answer::default()
    })
}

/// Whether the person is not taken to read `text` in the language of the interface.
fn foreign(text: &str) -> bool {
    match lang::current() {
        Lang::Zh => not_chinese(text),
        Lang::En => not_english(text),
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

    #[test]
    fn a_passage_in_another_language_is_offered() {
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
            let offer = offer(text, AskFrom::Attached).expect(text);
            assert!(offer.offer && offer.text == text && offer.enter == "翻译");
        }
    }

    #[test]
    fn in_english_what_is_not_english_is_offered_to_be_put_into_it() {
        lang::with(Lang::En, || {
            for text in [
                "明天下午三点开会",
                "失敗したリクエストは再試行できます",
                "실패한 요청은 다시 시도할 수 있습니다",
                "Повторите попытку позже",
                "Les requêtes échouées peuvent être relancées.",
                "Das ist nicht mein Hund",
                "No se puede abrir el archivo para editar los datos",
            ] {
                let offer = offer(text, AskFrom::Attached).expect(text);
                assert_eq!(
                    (&*offer.title, &*offer.enter),
                    ("Translate with Ask AI", "Translate")
                );
            }
            for text in [
                "It is safe to retry failed requests.",
                "The café on the corner is open",
                "The song 後来 by René is on the list",
                "Export Backup Now",
                "blorp zzyzx",
                "明天",
                "https://example.com/한국어문서",
                "let größe = zahl(eins, zwei);",
                "12,50 € 2026-12-31 08:00",
            ] {
                assert_eq!(offer(text, AskFrom::Attached), None, "{text}");
            }
            assert!(question("你好").starts_with("Translate the text below into English."));
        });
    }

    #[test]
    fn what_needs_no_translation_is_left_alone() {
        for text in [
            "",
            "ubiquitous",
            "明天下午三点开会",
            "请把 pull request 的标题改成中文，再通知大家",
            "https://example.com/a b",
            "https://example.com/こんにちは",
            "https://example.com/한국어문서 https://example.com/일본어문서",
            "www.example.com/こんにちは",
            "A B",
            "let x = foo(bar); if (x) { return 0; }",
            "SELECT id, name FROM users WHERE id = 1;",
            "2026-12-31 08:00 12.50 USD",
        ] {
            assert_eq!(offer(text, AskFrom::Attached), None, "{text}");
        }
        for from in [AskFrom::Typed, AskFrom::Keyword] {
            assert_eq!(offer("It is safe to retry.", from), None, "{from:?}");
        }
    }
}
