//! The formatted text of a [`crate::ui::Kind::Document`]: the few marks a panel's page needs, read into blocks and spans.
//! It is not Markdown, though what it reads is written the same way there:
//!
//! - `# `, `## `, `### `: a heading; `- `: an item, `1. `: a numbered one, two spaces before either for each step in;
//!   `> `: a quote; `---` alone: a line across; three backticks alone, or with a word after them, before and after code.
//! - Any other line is text. A line break is kept; an empty line ends the paragraph.
//! - In a line: `**bold**`, `*slanted*`, `` `code` ``, `[words](https://address)`. A backslash before a mark makes it a plain
//!   character. A mark that is not closed on its line is a plain character too, so no text is refused for its marks.
//!
//! The plug-in's text comes from anywhere, so reading it takes time in proportion to its length whatever is in it.

/// Characters in a link's words and in its address, at most; a longer one is plain text.
const MAX_LABEL: usize = 512;
const MAX_ADDRESS: usize = 2_048;
/// How far in an item can be.
const MAX_STEPS: u8 = 3;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    /// `level` 1 to 3.
    Heading { level: u8, spans: Vec<Span> },
    Paragraph(Vec<Span>),
    /// `steps` in from the left; `number` when it is a numbered one.
    Item { steps: u8, number: Option<u32>, spans: Vec<Span> },
    Quote(Vec<Span>),
    /// As it was written, with no marks read in it.
    Code(String),
    Rule,
}

/// A run of characters that look the same.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub bold: bool,
    pub slanted: bool,
    pub code: bool,
    /// The address a press on it goes to.
    pub link: Option<String>,
}

/// The document's blocks, from the top.
pub fn parse(text: &str) -> Vec<Block> {
    let mut blocks = Vec::new();
    // The lines of a paragraph or a quote not ended yet.
    let mut open: Option<(bool, Vec<&str>)> = None;
    let mut lines = text.split('\n');
    while let Some(line) = lines.next() {
        let quoted = line.strip_prefix("> ").or((line == ">").then_some(""));
        let single = if quoted.is_some() { None } else { single(line) };
        if single.is_some() || line.trim().is_empty() || open.as_ref().is_some_and(|(q, _)| *q != quoted.is_some()) {
            close(&mut open, &mut blocks);
        }
        match single {
            Some(Line::Fence) => {
                let code: Vec<&str> = lines.by_ref().take_while(|l| !is_fence(l)).collect();
                blocks.push(Block::Code(code.join("\n")));
            }
            Some(Line::Block(block)) => blocks.push(block),
            None if line.trim().is_empty() => {}
            None => open.get_or_insert_with(|| (quoted.is_some(), Vec::new())).1.push(quoted.unwrap_or(line)),
        }
    }
    close(&mut open, &mut blocks);
    blocks
}

/// Whether the document has a link to `address`.
pub fn links_to(blocks: &[Block], address: &str) -> bool {
    blocks.iter().flat_map(Block::spans).any(|s| s.link.as_deref() == Some(address))
}

impl Block {
    /// Its text; none for code, which is not read, and for a line across.
    pub fn spans(&self) -> &[Span] {
        match self {
            Block::Heading { spans, .. } | Block::Item { spans, .. } | Block::Paragraph(spans) | Block::Quote(spans) => spans,
            Block::Code(_) | Block::Rule => &[],
        }
    }
}

fn close(open: &mut Option<(bool, Vec<&str>)>, blocks: &mut Vec<Block>) {
    let Some((quote, lines)) = open.take() else { return };
    let mut all: Vec<Span> = Vec::new();
    for (i, line) in lines.into_iter().enumerate() {
        if i > 0 {
            push(&mut all, Span { text: "\n".into(), ..Span::default() });
        }
        spans(line).into_iter().for_each(|s| push(&mut all, s));
    }
    blocks.push(if quote { Block::Quote(all) } else { Block::Paragraph(all) });
}

enum Line {
    Fence,
    Block(Block),
}

fn is_fence(line: &str) -> bool {
    line.strip_prefix("```").is_some_and(|rest| rest.trim().chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '+' | '#' | '_')))
}

/// A line that is a block by itself, or begins code; none for one of a paragraph or a quote.
fn single(line: &str) -> Option<Line> {
    if is_fence(line) {
        return Some(Line::Fence);
    }
    if line.trim() == "---" {
        return Some(Line::Block(Block::Rule));
    }
    for (mark, level) in [("# ", 1), ("## ", 2), ("### ", 3)] {
        if let Some(rest) = line.strip_prefix(mark) {
            return Some(Line::Block(Block::Heading { level, spans: spans(rest.trim()) }));
        }
    }
    let inner = line.trim_start_matches(' ');
    let steps = u8::try_from((line.len() - inner.len()) / 2).map_or(MAX_STEPS, |s| s.min(MAX_STEPS));
    if let Some(rest) = inner.strip_prefix("- ") {
        return Some(Line::Block(Block::Item { steps, number: None, spans: spans(rest.trim()) }));
    }
    let digits = inner.bytes().take_while(u8::is_ascii_digit).count();
    if let (1..=4, Some(rest)) = (digits, inner[digits..].strip_prefix(". ")) {
        return Some(Line::Block(Block::Item { steps, number: inner[..digits].parse().ok(), spans: spans(rest.trim()) }));
    }
    None
}

fn spans(line: &str) -> Vec<Span> {
    let mut out = Vec::new();
    inline(line, &Span::default(), &mut out);
    out
}

/// One more span, joined to the last when it looks the same.
fn push(out: &mut Vec<Span>, span: Span) {
    match out.last_mut() {
        _ if span.text.is_empty() => {}
        Some(last) if (last.bold, last.slanted, last.code, &last.link) == (span.bold, span.slanted, span.code, &span.link) => last.text.push_str(&span.text),
        _ => out.push(span),
    }
}

/// Reads the marks of `line`, whose text is as `style` where no mark says more. What is inside a mark is read again with that
/// mark's look and does not have it once more, so this goes three deep at most.
fn inline(line: &str, style: &Span, out: &mut Vec<Span>) {
    let bytes = line.as_bytes();
    let (mut plain, mut at) = (String::new(), 0);
    // A mark that no later one closes is not looked for again: each line is gone through once for each mark.
    let mut unclosed = [false; 3];
    while let Some(c) = line[at..].chars().next() {
        // Of three stars that open, the one is the outer when two of them close first; otherwise the two are.
        let one_first = !style.bold && !style.slanted && !unclosed[2] && closes_first(line, at) == Some(2) && {
            unclosed[2] = closing(line, at + 1, 1).is_none();
            !unclosed[2]
        };
        let found = match c {
            '\\' if bytes.get(at + 1).is_some_and(|b| is_mark(*b)) => {
                plain.push(char::from(bytes[at + 1]));
                at += 2;
                continue;
            }
            '`' if !unclosed[0] => {
                let end = line[at + 1..].find('`').map(|i| at + 1 + i);
                unclosed[0] = end.is_none();
                end.filter(|end| *end > at + 1).map(|end| (at + 1..end, end + 1, Span { code: true, ..style.clone() }))
            }
            '*' if !one_first && bytes.get(at + 1) == Some(&b'*') && !style.bold && !unclosed[1] && bytes.get(at + 2).is_some_and(|b| *b != b' ') => {
                let end = closing(line, at + 2, 2);
                unclosed[1] = end.is_none();
                end.map(|end| (at + 2..end, end + 2, Span { bold: true, ..style.clone() }))
            }
            '*' if (one_first || bytes.get(at + 1) != Some(&b'*')) && !style.slanted && !unclosed[2] && bytes.get(at + 1).is_some_and(|b| *b != b' ') => {
                let end = closing(line, at + 1, 1);
                unclosed[2] = end.is_none();
                end.map(|end| (at + 1..end, end + 1, Span { slanted: true, ..style.clone() }))
            }
            '[' if style.link.is_none() => link(line, at).map(|(words, address, after)| (words, after, Span { link: Some(address), ..style.clone() })),
            _ => None,
        };
        match found {
            Some((inside, after, look)) => {
                push(out, Span { text: std::mem::take(&mut plain), ..style.clone() });
                if look.code && !style.code {
                    push(out, Span { text: line[inside].to_string(), ..look });
                } else {
                    inline(&line[inside], &look, out);
                }
                at = after;
            }
            None => {
                // Both of a pair, so that the second does not begin another mark.
                let pair = c == '*' && bytes.get(at + 1) == Some(&b'*');
                plain.push_str(if pair { "**" } else { &line[at..at + c.len_utf8()] });
                at += if pair { 2 } else { c.len_utf8() };
            }
        }
    }
    push(out, Span { text: plain, ..style.clone() });
}

/// Whether a backslash before `b` makes it a plain character.
fn is_mark(b: u8) -> bool {
    matches!(b, b'\\' | b'*' | b'`' | b'[' | b']' | b'#' | b'>' | b'-')
}

/// Where what begins at `at` ends when no mark in it counts: a character with a backslash before it, or code.
fn passed(line: &str, at: usize) -> Option<usize> {
    let bytes = line.as_bytes();
    match bytes[at] {
        b'\\' if bytes.get(at + 1).is_some_and(|b| is_mark(*b)) => Some(at + 2),
        b'`' => line[at + 1..].find('`').filter(|n| *n > 0).map(|n| at + 1 + n + 1),
        _ => None,
    }
}

/// How many stars the next run of them has, when there are just three at `at` and that run can close some of them.
fn closes_first(line: &str, at: usize) -> Option<usize> {
    let bytes = line.as_bytes();
    let mut on = at + 3;
    if !line[at..].starts_with("***") || matches!(bytes.get(on), None | Some(b'*' | b' ')) {
        return None;
    }
    while on < bytes.len() && bytes[on] != b'*' {
        let whole = if bytes[on] == b'[' { link(line, on).map(|(.., after)| after) } else { passed(line, on) };
        on = whole.unwrap_or(on + 1);
    }
    (bytes[on - 1] != b' ').then(|| bytes[on..].iter().take_while(|b| **b == b'*').count())
}

/// Where the mark of `count` stars that is open at `from` closes: at a run of just so many, not after a space, with something
/// before it, and not inside code or a link.
fn closing(line: &str, from: usize, count: usize) -> Option<usize> {
    let bytes = line.as_bytes();
    let mut at = from;
    // The other of the two marks opened inside this one and is not closed yet.
    let other = 3 - count;
    let mut inner = false;
    while at < bytes.len() {
        let whole = if bytes[at] == b'[' { link(line, at).map(|(.., after)| after) } else { passed(line, at) };
        if let Some(after) = whole {
            at = after;
            continue;
        }
        let run = bytes[at..].iter().take_while(|b| **b == b'*').count();
        if (run == count || run == 3) && at > from && bytes[at - 1] != b' ' {
            // Of three, the first close what is inside.
            return Some(if run == 3 && inner { at + other } else { at });
        }
        if run == other {
            // As where it is read: one opens before a character and closes after one.
            inner = if inner { bytes[at - 1] == b' ' } else { bytes.get(at + run).is_some_and(|b| *b != b' ') };
        }
        at += run.max(1);
    }
    None
}

/// The link that begins at `at`: where its words are, its address, and where it ends.
fn link(line: &str, at: usize) -> Option<(std::ops::Range<usize>, String, usize)> {
    let from = at + 1;
    let (mut open, mut count) = (from, 0);
    loop {
        let c = line[open..].chars().next().filter(|c| *c != '[')?;
        if c == ']' {
            break;
        }
        let next = passed(line, open).unwrap_or(open + c.len_utf8());
        count += line[open..next].chars().count();
        if count > MAX_LABEL {
            return None;
        }
        open = next;
    }
    let start = open + 2;
    if count == 0 || !line[open..].starts_with("](") {
        return None;
    }
    let (length, end) = line[start..].char_indices().take(MAX_ADDRESS + 1).find(|(_, c)| matches!(c, ')' | '(' | ' '))?;
    let address = &line[start..start + length];
    let rest = address.strip_prefix("https://").or_else(|| address.strip_prefix("http://"))?;
    (end == ')' && !rest.is_empty() && !address.chars().any(|c| c.is_control() || c.is_whitespace())).then(|| (from..open, address.to_string(), start + length + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(text: &str) -> Span {
        Span { text: text.into(), ..Span::default() }
    }

    fn bold(text: &str) -> Span {
        Span { bold: true, ..plain(text) }
    }

    fn slanted(text: &str) -> Span {
        Span { slanted: true, ..plain(text) }
    }

    #[test]
    fn lines_become_blocks() {
        let text = "# 标题\n第一行\n第二行\n\n另一段\n- 甲\n  - 乙\n12. 丙\n> 引\n> 用\n---\n```rust\n**原样**\n\n```\n###没有空格\n结尾";
        let item = |steps, number, text| Block::Item { steps, number, spans: vec![plain(text)] };
        assert_eq!(
            parse(text),
            [
                Block::Heading { level: 1, spans: vec![plain("标题")] },
                Block::Paragraph(vec![plain("第一行\n第二行")]),
                Block::Paragraph(vec![plain("另一段")]),
                item(0, None, "甲"),
                item(1, None, "乙"),
                item(0, Some(12), "丙"),
                Block::Quote(vec![plain("引\n用")]),
                Block::Rule,
                Block::Code("**原样**\n".into()),
                Block::Paragraph(vec![plain("###没有空格\n结尾")]),
            ]
        );
        assert_eq!(parse(""), []);
        assert_eq!(parse("```\n没有结束"), [Block::Code("没有结束".into())]);
    }

    #[test]
    fn marks_in_a_line_become_spans() {
        let link = Span { link: Some("https://example.com/a".into()), ..plain("这里") };
        for (text, wanted) in [
            ("a **b** *c* `d*`", vec![plain("a "), bold("b"), plain(" "), slanted("c"), plain(" "), Span { code: true, ..plain("d*") }]),
            ("**粗*斜*粗**", vec![bold("粗"), Span { slanted: true, ..bold("斜") }, bold("粗")]),
            ("*甲 **乙***", vec![slanted("甲 "), Span { slanted: true, ..bold("乙") }]),
            ("*甲 **乙** 丙*", vec![slanted("甲 "), Span { slanted: true, ..bold("乙") }, slanted(" 丙")]),
            ("**甲 *乙***", vec![bold("甲 "), Span { slanted: true, ..bold("乙") }]),
            ("*甲 ** 乙***丙**", vec![slanted("甲 ** 乙"), bold("丙")]),
            ("**甲***乙*", vec![bold("甲"), slanted("乙")]),
            ("*甲***乙**", vec![slanted("甲"), bold("乙")]),
            ("***甲**乙*", vec![Span { slanted: true, ..bold("甲") }, slanted("乙")]),
            ("***甲*乙**", vec![Span { slanted: true, ..bold("甲") }, bold("乙")]),
            ("***甲**乙", vec![bold("*甲"), plain("乙")]),
            ("***都***", vec![Span { slanted: true, ..bold("都") }]),
            ("看[这里](https://example.com/a)。", vec![plain("看"), link.clone(), plain("。")]),
            ("**[这里](https://example.com/a)**", vec![Span { bold: true, ..link }]),
        ] {
            assert_eq!(spans(text), wanted, "{text}");
        }
    }

    /// What is inside code or an address closes nothing outside it, and a backslash counts in a link's words too.
    #[test]
    fn marks_do_not_reach_into_code_links_and_escapes() {
        let to = |address: &str, span: Span| Span { link: Some(address.into()), ..span };
        for (text, wanted) in [
            ("*详见[说明](https://a.b/x*y)*", vec![slanted("详见"), to("https://a.b/x*y", slanted("说明"))]),
            ("**看`a**b`吧**", vec![bold("看"), Span { code: true, ..bold("a**b") }, bold("吧")]),
            (r"[甲\]乙](https://a.b)", vec![to("https://a.b", plain("甲]乙"))]),
            (r"[甲\](https://a.b)", vec![plain("[甲](https://a.b)")]),
            (r"[甲\\](https://a.b)", vec![to("https://a.b", plain(r"甲\"))]),
            ("[a`]`](https://a.b)", vec![to("https://a.b", plain("a")), to("https://a.b", Span { code: true, ..plain("]") })]),
        ] {
            assert_eq!(spans(text), wanted, "{text}");
        }
    }

    /// The limits are in characters, whatever their bytes, and what is just as long as allowed is a link.
    #[test]
    fn a_link_may_be_as_long_as_its_limits() {
        let linked = |words: String, address: String| parse(&format!("[{words}]({address})")).iter().flat_map(Block::spans).any(|s| s.link.is_some());
        let address = |c: &str, length: usize| format!("https://{}", c.repeat(length - 8));
        for c in ["a", "说"] {
            assert_eq!([MAX_LABEL, MAX_LABEL + 1].map(|n| linked(c.repeat(n), address("a", 20))), [true, false], "{c}");
            assert_eq!([MAX_ADDRESS, MAX_ADDRESS + 1].map(|n| linked("x".into(), address(c, n))), [true, false], "{c}");
        }
    }

    #[test]
    fn what_is_no_mark_is_text() {
        for text in ["2 * 3 * 4", "**", "****", "a ** b", "a ** b**", "*没关", "**没关", "`没关", "``", "[x]", "[](https://a.b)", "[x](file:///c:/a)", "[x](javascript:1)", "[x](https://)", "[x](https://a b)", "[x](https://a", "a*"] {
            assert_eq!(spans(text), [plain(text)], "{text}");
        }
        assert_eq!(spans(r"\*a\* \`b\` \[c](https://a.b) c:\d"), [plain(r"*a* `b` [c](https://a.b) c:\d")]);
        assert_eq!(spans(r"**a\** b**"), [bold("a** b")], "an escaped star closes nothing");
    }

    #[test]
    fn only_a_link_of_the_document_is_one() {
        let blocks = parse("- [a](https://a.b/1)\n\n`[b](https://a.b/2)`\n```\n[c](https://a.b/3)\n```");
        assert_eq!(["https://a.b/1", "https://a.b/2", "https://a.b/3", ""].map(|a| links_to(&blocks, a)), [true, false, false, false]);
    }

    /// Text made to be slow is not: every one of these is a line that a careless reading goes through again for each mark.
    #[test]
    fn only_three_dashes_alone_are_a_line_across() {
        assert_eq!(parse("---"), [Block::Rule]);
        for text in ["--", "----", "--- 甲"] {
            assert_eq!(parse(text), [Block::Paragraph(vec![plain(text)])], "{text}");
        }
    }

    #[test]
    fn a_line_full_of_marks_is_read_at_once() {
        let started = std::time::Instant::now();
        for part in ["*a ", "**a ", "*", "`", "[", "[a](", "[a](https://", "\\", "**a*", "*a**", "a* ", "***", "*[a](https://b)", "*`a`", "[`a`", "*[`", "***a**b", "***a "] {
            let text = part.repeat(crate::ui::MAX_DOCUMENT / part.len());
            let written: usize = parse(&text).iter().flat_map(Block::spans).map(|s| s.text.len()).sum();
            assert!(written <= text.len());
        }
        assert!(started.elapsed().as_secs() < 5, "{:?}", started.elapsed());
    }
}
