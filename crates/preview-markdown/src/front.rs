//! What some programs keep at the beginning of a document, between two lines of `---`: it is no part of the text, and a
//! document that only begins with a line across is not to lose anything to it.

const LINES: usize = 200;
const BYTES: usize = 32 << 10;
const KEY: usize = 64;

/// How many bytes that takes, with the end of its last line. None if there is none.
pub(crate) fn find(text: &str) -> Option<usize> {
    let mut at = 0;
    let mut has_key = false;
    for number in 0..LINES {
        let rest = text.get(at..).filter(|rest| !rest.is_empty())?;
        // One line longer than all of it may be need not be looked through to its end.
        let near = rest.as_bytes().get(..BYTES + 1).unwrap_or(rest.as_bytes());
        let (line, whole) = match memchr::memchr2(b'\r', b'\n', near) {
            Some(end) => {
                let two = rest.as_bytes()[end..].starts_with(b"\r\n");
                (&rest[..end], end + 1 + usize::from(two))
            }
            None if near.len() < rest.len() => return None,
            None => (rest, rest.len()),
        };
        at += whole;
        if at > BYTES {
            return None;
        }
        let bare = line.trim_end();
        if number == 0 {
            if bare != "---" {
                return None;
            }
            continue;
        }
        if bare == "---" || bare == "..." {
            return has_key.then_some(at);
        }
        if bare.is_empty() || line.starts_with('#') {
            continue;
        }
        let is_more = line.starts_with(char::is_whitespace) || line.starts_with("- ");
        if is_key(line) {
            has_key = true;
        } else if !(has_key && is_more) {
            return None;
        }
    }
    None
}

/// `key: value` or `key:`.
fn is_key(line: &str) -> bool {
    let Some((key, value)) = line.split_once(':') else {
        return false;
    };
    (1..=KEY).contains(&key.chars().take(KEY + 1).count())
        && !key.contains(char::is_whitespace)
        && (value.is_empty() || value.starts_with(char::is_whitespace))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_there_only_if_all_of_it_is_as_it_should_be() {
        for whole in [
            "---\ntitle: a\n---\n",
            "---  \ntitle:\n...\t\n",
            "---\r\ntitle: a\r\n---\r\n",
            "---\rtitle: a\r---\r",
            "---\n\n# note\ntitle: a\ntags:\n- one\n  - two\n\n\tmore\n---\n",
            "---\n標題: 一\n---\n",
            "---\nurl:\thttps://a.b\n---\n",
        ] {
            for after in ["", "# text\n", "---\n"] {
                assert_eq!(
                    find(&format!("{whole}{after}")),
                    Some(whole.len()),
                    "{whole:?}"
                );
            }
        }
        assert_eq!(find("---\na: b\n---"), Some(12), "to the end");
        for text in [
            "",
            "---",
            "---\n",
            "---\n---\n",
            "---\n\n---\n",
            "---\n# only a note\n---\n",
            "---\ntitle: a\n",
            " ---\ntitle: a\n---\n",
            "----\ntitle: a\n---\n",
            "\n---\ntitle: a\n---\n",
            "---\ntitle: a\n ---\n",
            "---\nA paragraph.\n---\n",
            "---\ntitle: a\nA paragraph.\n---\n",
            "---\n- one\ntitle: a\n---\n",
            "---\n  title: a\n---\n",
            "---\ntitle:a\n---\n",
            "---\nmy title: a\n---\n",
            "---\n: a\n---\n",
            "---\ntitle: a\n-one\n---\n",
            "---\ntitle: a\n+++\n",
        ] {
            assert_eq!(find(text), None, "{text:?}");
        }
        let key = |n: usize| format!("---\n{}: a\n---\n", "鍵".repeat(n));
        assert!(find(&key(64)).is_some() && find(&key(65)).is_none());
    }

    #[test]
    fn it_has_an_end_within_two_hundred_lines_and_32_kb() {
        let lines = |n: usize| format!("---\n{}---\n# text\n", "a: b\n".repeat(n - 2));
        assert!(find(&lines(200)).is_some());
        assert_eq!(find(&lines(201)), None);
        for end in ["\n", "\r\n"] {
            let long = |n: usize| {
                let text = format!("---{end}a: {end}---{end}");
                text.replacen("a: ", &format!("a: {}", "b".repeat(n - text.len())), 1)
            };
            assert_eq!(long(BYTES).len(), BYTES);
            assert_eq!(find(&long(BYTES)), Some(BYTES));
            assert_eq!(find(&long(BYTES + 1)), None);
            assert_eq!(find(&long(4 << 20)), None);
        }
        // A character may be where the look at a long line ends.
        assert_eq!(find(&format!("---\na: b{}", "中".repeat(20_000))), None);
    }
}
