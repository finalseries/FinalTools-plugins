//! How a question gets to an app or a page of its maker's, where the person is signed in.

use ai_line::who::Who;

/// Bytes of a link to a page. A Chinese character is nine of them.
const MAX_LINK: usize = 8_000;
/// Characters the Claude app takes from a link, by its maker's word, and bytes of a link Windows hands on whole.
const MAX_CLAUDE: usize = 14_000;
const MAX_CLAUDE_LINK: usize = 30_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Route {
    /// Written and sent in the app, as a screen reader would (`app.rs`).
    Drive,
    /// A link that opens a new chat with the question written in it. The person sends it.
    Link(String),
    /// The question is copied and this address opened, for the person to paste it.
    Paste(&'static str),
}

/// `app` is whether its app is on this computer.
pub fn route(who: Who, app: bool, question: &str) -> Route {
    let (page, max) = match (who, app) {
        (Who::Gemini, true) => return Route::Drive,
        // No address of its takes a question along.
        (Who::Gemini, false) => return Route::Paste(web(who)),
        (Who::Claude, true) => ("claude://claude.ai/new", MAX_CLAUDE_LINK),
        _ => (web(who), MAX_LINK),
    };
    const QUERY: &str = "?q=";
    const HEX: &[u8; 16] = b"0123456789ABCDEF";

    // Escaping can only make the question longer. Skip what cannot fit even as written.
    let prefix = page.len() + QUERY.len();
    if prefix + question.len() > max
        || (question.len() > MAX_CLAUDE && question.chars().count() > MAX_CLAUDE)
    {
        return Route::Paste(page);
    }

    let mut link = String::with_capacity((prefix + 3 * question.len()).min(max));
    link.push_str(page);
    link.push_str(QUERY);
    for byte in question.bytes() {
        let plain = byte.is_ascii_alphanumeric() || b"-._~".contains(&byte);
        let width = if plain { 1 } else { 3 };
        if link.len() + width > max {
            return Route::Paste(page);
        }
        if plain {
            link.push(byte.into());
        } else {
            link.push('%');
            link.push(HEX[(byte >> 4) as usize].into());
            link.push(HEX[(byte & 0x0f) as usize].into());
        }
    }
    Route::Link(link)
}

/// The page of a new chat.
pub fn web(who: Who) -> &'static str {
    match who {
        Who::Gemini => "https://gemini.google.com/app",
        Who::Claude => "https://claude.ai/new",
        Who::ChatGpt => "https://chatgpt.com/",
        Who::Grok => "https://grok.com/",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_goes_whole_and_as_nothing_but_a_question() {
        let link = |who, app| match route(who, app, "1 & 2?\n\"蓝\"") {
            Route::Link(link) => link,
            other => panic!("{other:?}"),
        };
        let q = "?q=1%20%26%202%3F%0A%22%E8%93%9D%22";
        assert_eq!(
            link(Who::Claude, true),
            format!("claude://claude.ai/new{q}")
        );
        assert_eq!(
            link(Who::Claude, false),
            format!("https://claude.ai/new{q}")
        );
        assert_eq!(
            link(Who::ChatGpt, false),
            format!("https://chatgpt.com/{q}")
        );
        assert_eq!(link(Who::Grok, false), format!("https://grok.com/{q}"));
    }

    #[test]
    fn only_unreserved_bytes_pass_through() {
        assert_eq!(
            route(Who::Grok, true, "aZ09-._~+%/#=\0🙂"),
            Route::Link("https://grok.com/?q=aZ09-._~%2B%25%2F%23%3D%00%F0%9F%99%82".into())
        );
    }

    #[test]
    fn the_byte_limit_includes_the_page_and_query_prefix() {
        for (who, app, page, max) in [
            (Who::ChatGpt, false, web(Who::ChatGpt), 8_000),
            (Who::Grok, true, web(Who::Grok), 8_000),
            (Who::Claude, false, web(Who::Claude), 8_000),
            (Who::Claude, true, "claude://claude.ai/new", 30_000),
        ] {
            let room = max - page.len() - "?q=".len();
            let question = "a".repeat(room % 9) + &"圖".repeat(room / 9);
            assert!(matches!(route(who, app, &question), Route::Link(link) if link.len() == max));
            assert_eq!(route(who, app, &format!("a{question}")), Route::Paste(page));
        }
    }

    #[test]
    fn claude_also_limits_characters_before_escaping() {
        let question = "a".repeat(13_999) + "圖";
        assert!(matches!(
            route(Who::Claude, true, &question),
            Route::Link(_)
        ));
        assert_eq!(
            route(Who::Claude, true, &(question + "a")),
            Route::Paste("claude://claude.ai/new")
        );
    }

    #[test]
    fn what_no_link_takes_is_pasted() {
        assert_eq!(route(Who::Gemini, true, "a"), Route::Drive);
        assert_eq!(
            route(Who::Gemini, false, "a"),
            Route::Paste(web(Who::Gemini))
        );
        assert_eq!(
            route(Who::ChatGpt, false, &"a".repeat(8_000)),
            Route::Paste(web(Who::ChatGpt))
        );
        let long = "问".repeat(1_000);
        assert_eq!(route(Who::Grok, false, &long), Route::Paste(web(Who::Grok)));
        assert!(matches!(route(Who::Claude, true, &long), Route::Link(_)));
        let paste = Route::Paste("claude://claude.ai/new");
        assert_eq!(route(Who::Claude, true, &"问".repeat(4_000)), paste);
        assert_eq!(route(Who::Claude, true, &"a".repeat(14_001)), paste);
    }
}
