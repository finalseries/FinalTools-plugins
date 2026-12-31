//! What the result list offers for a text that was copied: a passage in another language can be put into Chinese. Nothing is
//! sent for it before the person presses Enter on that row.

use ft_plugin_guest::core::process::AskFrom;
use ft_plugin_guest::core::protocol::Answer;

/// What is asked for `text`.
pub fn question(text: &str) -> String {
    format!("把下面的文字翻译成中文，只写译文：\n\n{text}")
}

pub fn offer(text: &str, from: AskFrom) -> Option<Answer> {
    (from == AskFrom::Attached && foreign(text)).then(|| Answer {
        title: "用 问 AI 翻译".into(),
        text: text.into(),
        enter: "翻译".into(),
        offer: true,
        ..Answer::default()
    })
}

/// Two words or more, or a run of kana or hangul, which have no spaces to count. A line of code or of data is neither, and
/// addresses in it do not count.
fn foreign(text: &str) -> bool {
    let code = |line: &str| line.trim_end().ends_with([';', '{', '}']);
    if text.lines().any(code) {
        return false;
    }
    let address = |word: &&str| word.contains("://") || word.starts_with("www.");
    let words: Vec<&str> = text.split_whitespace().filter(|w| !address(w)).collect();
    let (mut letters, mut han, mut asian, mut marks) = (0, 0, 0, 0);
    for c in words.iter().flat_map(|w| w.chars()) {
        match c {
            '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' => han += 1,
            '\u{3041}'..='\u{30fa}' | '\u{ac00}'..='\u{d7a3}' => asian += 1,
            '{' | '}' | '<' | '>' | '=' | '\\' | '|' | '_' | '$' | '@' | '#' | '`' | '0'..='9' => {
                marks += 1
            }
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
