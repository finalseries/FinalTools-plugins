//! How a question gets to an app or a page of its maker's, where the person is signed in.

use crate::who::Who;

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
    let link = format!("{page}?q={}", encoded(question));
    if link.len() > max || question.chars().count() > MAX_CLAUDE {
        Route::Paste(page)
    } else {
        Route::Link(link)
    }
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

fn encoded(text: &str) -> String {
    let mut out = String::with_capacity(3 * text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(byte.into());
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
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
    fn what_no_link_takes_is_pasted() {
        assert_eq!(route(Who::Gemini, true, "a"), Route::Drive);
        assert_eq!(
            route(Who::Gemini, false, "a"),
            Route::Paste(web(Who::Gemini))
        );
        let long = "问".repeat(1_000);
        assert_eq!(route(Who::Grok, false, &long), Route::Paste(web(Who::Grok)));
        assert!(matches!(route(Who::Claude, true, &long), Route::Link(_)));
        let paste = Route::Paste("claude://claude.ai/new");
        assert_eq!(route(Who::Claude, true, &"问".repeat(4_000)), paste);
        assert_eq!(route(Who::Claude, true, &"a".repeat(14_001)), paste);
    }
}
