//! A model's Markdown as the panel's documents have it ([`ft_plugin_guest::core::document`]), which knows fewer marks.

/// Characters and lines of one answer that are shown, under what a document and a panel hold.
const MAX_CHARS: usize = 30_000;
const MAX_LINES: usize = 1_000;

pub struct Shown {
    pub text: String,
    pub lines: usize,
    /// Not all of it is here.
    pub cut: bool,
}

pub fn shown(markdown: &str) -> Shown {
    let (mut text, mut chars, mut lines, mut cut) = (String::new(), 0, 0, false);
    let mut code = false;
    for line in markdown.lines() {
        let fence = line.trim_start().starts_with("```");
        let line: String = if fence {
            code = !code;
            line.trim_start().into()
        } else if code {
            line.into()
        } else {
            marks(line)
        };
        // A tab would push code to the left; no other control character has a place in a text.
        let line = line.replace('\t', "    ").replace(char::is_control, "");
        let long = line.chars().count() + 1;
        if chars + long > MAX_CHARS || lines == MAX_LINES {
            cut = true;
            // One line may be longer than all that is shown.
            if text.is_empty() {
                text.extend(line.chars().take(MAX_CHARS));
                lines = 1;
            }
            break;
        }
        text.push_str(&line);
        text.push('\n');
        chars += long;
        lines += 1;
    }
    let text = text.trim().to_string();
    Shown { text, lines, cut }
}

/// The marks at the beginning of a line that a document has another way.
fn marks(line: &str) -> String {
    let inner = line.trim_start();
    let before = &line[..line.len() - inner.len()];
    let rule = |c: char| inner.len() >= 3 && inner.trim_end().chars().all(|i| i == c);
    if rule('*') || rule('_') || rule('-') {
        return "---".into();
    }
    if let Some(rest) = inner.strip_prefix("* ").or(inner.strip_prefix("+ ")) {
        return format!("{before}- {rest}");
    }
    let deep = inner.bytes().take_while(|b| *b == b'#').count();
    match inner[deep..].strip_prefix(' ') {
        Some(rest) if deep > 3 => format!("### {rest}"),
        _ => line.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_plugin_guest::core::document::{parse, Block};
    use ft_plugin_guest::core::ui::MAX_DOCUMENT;

    #[test]
    fn marks_a_document_does_not_know_are_written_its_way() {
        let text = shown("#### 小标题\r\n*   一\n    * 二\n***\n**粗**体\n* * *").text;
        assert_eq!(text, "### 小标题\n-   一\n    - 二\n---\n**粗**体\n- * *");
        assert!(matches!(
            parse(&text)[2],
            Block::Item {
                steps: 2,
                number: None,
                ..
            }
        ));
    }

    #[test]
    fn code_stays_as_it_is_written() {
        let text = shown("  ```rust\n* a\n\tb\n  ```\n* c").text;
        assert_eq!(text, "```rust\n* a\n    b\n```\n- c");
        assert_eq!(parse(&text)[0], Block::Code("* a\n    b".into()));
    }

    #[test]
    fn a_long_answer_is_cut_to_what_a_panel_holds() {
        let long = "字".repeat(100_000);
        let lines = "a\n\n".repeat(5_000);
        for markdown in [long.as_str(), lines.as_str()] {
            let shown = shown(markdown);
            assert!(shown.cut && !shown.text.is_empty());
            assert!(shown.text.chars().count() <= MAX_DOCUMENT);
            assert!(parse(&shown.text).len() <= MAX_LINES);
        }
        assert!(!shown("短").cut);
        assert_eq!(shown("a\u{7}b\u{1b}").text, "ab");
    }
}
