//! The examples of the CommonMark specification, all of them, and the parts of GitHub's that are taken over.
//!
//! What came of a document is written as the HTML that the specification has for it, and both are taken apart into what a
//! reader would see: the letters with what they look like, and the blocks around them. HTML in a document is written out as
//! it is there, so that these examples are compared as well; that it is text is looked at apart.
#![cfg(windows)]

use std::time::{Duration, Instant};

use preview_markdown::{read, Align, Block, Document, Kind, Leaf, Open};

fn document(text: &str) -> Document {
    let by = Instant::now() + Duration::from_secs(60);
    read(text, text.len() as u64, by).unwrap_or_else(|why| panic!("{why:?}: {text:?}"))
}

fn escaped(text: &str) -> String {
    let text = text.replace('&', "&amp;").replace('<', "&lt;");
    text.replace('>', "&gt;").replace('"', "&quot;")
}

/// An address as it is in the specification's HTML.
fn address(to: &str) -> String {
    let mut all = String::new();
    for byte in to.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.+!*'(),%#@?=;:/,+&$~[]".contains(&byte) {
            all.push(byte.into());
        } else {
            all.push_str(&format!("%{byte:02X}"));
        }
    }
    let all = all.replace('[', "%5B").replace(']', "%5D");
    all.replace('&', "&amp;").replace('\'', "&#x27;")
}

fn titled(title: &str) -> String {
    if title.is_empty() {
        String::new()
    } else {
        format!(" title=\"{}\"", escaped(title))
    }
}

fn inline(document: &Document, leaf: &Leaf) -> String {
    let mut html = String::new();
    let mut linked = None;
    for (span, text) in document.runs(leaf) {
        if span.link != linked {
            html += if linked.is_some() { "</a>" } else { "" };
            if let Some(link) = span.link {
                let link = &document.links[link as usize];
                html += &format!("<a href=\"{}\"{}>", address(&link.to), titled(&link.title));
            }
            linked = span.link;
        }
        let style = span.style;
        let marks = [
            (style.is_slanted, "em"),
            (style.is_bold, "strong"),
            (style.is_struck, "del"),
            (style.is_code, "code"),
        ];
        let marks: Vec<_> = marks.iter().filter(|m| m.0).map(|m| m.1).collect();
        marks.iter().for_each(|mark| html += &format!("<{mark}>"));
        if let Some(picture) = span.picture {
            let picture = &document.pictures[picture as usize];
            let (at, title) = (address(&picture.at), titled(&picture.title));
            html += &format!("<img src=\"{at}\" alt=\"{}\"{title} />", escaped(text));
        } else if style.is_markup {
            html += text;
        } else {
            html += &escaped(text).replace('\n', "<br />\n");
        }
        marks
            .iter()
            .rev()
            .for_each(|mark| html += &format!("</{mark}>"));
    }
    html + if linked.is_some() { "</a>" } else { "" }
}

fn html(document: &Document) -> String {
    let mut html = String::new();
    let mut open: Vec<&Open> = Vec::new();
    let (mut column, mut is_head) = (0, false);
    for block in &document.blocks {
        match block {
            Block::Open(new) => {
                html += &match new {
                    Open::Quote => "<blockquote>".into(),
                    Open::List(None) => "<ul>".into(),
                    Open::List(Some(1)) => "<ol>".into(),
                    Open::List(Some(n)) => format!("<ol start=\"{n}\">"),
                    Open::Item(None) => "<li>".into(),
                    Open::Item(Some(false)) => "<li>[ ]".into(),
                    Open::Item(Some(true)) => "<li>[x]".into(),
                    Open::Table(_) => "<table>".into(),
                    Open::Row { is_head: head } => {
                        (column, is_head) = (0, *head);
                        "<tr>".into()
                    }
                };
                open.push(new);
            }
            Block::Close => {
                html += match open.pop().expect("one that is open") {
                    Open::Quote => "</blockquote>",
                    Open::List(None) => "</ul>",
                    Open::List(_) => "</ol>",
                    Open::Item(_) => "</li>",
                    Open::Table(_) => "</table>",
                    Open::Row { .. } => "</tr>",
                };
            }
            Block::Leaf(leaf) => {
                let text = document.text(leaf);
                html += &match &leaf.kind {
                    Kind::Front => panic!("{text:?}"),
                    Kind::Paragraph { is_tight: true } => inline(document, leaf),
                    Kind::Paragraph { is_tight: false } => {
                        format!("<p>{}</p>", inline(document, leaf))
                    }
                    Kind::Heading(n) => format!("<h{n}>{}</h{n}>", inline(document, leaf)),
                    Kind::Code(language) => {
                        let class = match &**language {
                            "" => String::new(),
                            name => format!(" class=\"language-{}\"", escaped(name)),
                        };
                        let end = if text.is_empty() { "" } else { "\n" };
                        format!("<pre><code{class}>{}{end}</code></pre>", escaped(text))
                    }
                    Kind::Markup => format!("{text}\n"),
                    Kind::Rule => "<hr />".into(),
                    Kind::Cell => {
                        let Some(Open::Table(aligns)) = open.iter().rev().nth(1) else {
                            panic!("a cell is in a row of a table");
                        };
                        let align = match aligns[column] {
                            Align::None => "",
                            Align::Left => " align=\"left\"",
                            Align::Middle => " align=\"center\"",
                            Align::Right => " align=\"right\"",
                        };
                        column += 1;
                        let cell = if is_head { "th" } else { "td" };
                        format!("<{cell}{align}>{}</{cell}>", inline(document, leaf))
                    }
                };
            }
        }
    }
    assert!(open.is_empty());
    html
}

/// What a reader sees of `html`: each run of letters with what is around it, and the tags of blocks. Two marks in one
/// another are the same whichever is the outer one, and one in itself is one.
fn seen(html: &str) -> Vec<String> {
    const MARKS: [&str; 5] = ["em", "strong", "del", "code", "a"];
    let mut all: Vec<(String, String)> = Vec::new();
    let mut around: Vec<String> = Vec::new();
    let mut is_code_block = false;
    let mut rest = html;
    while !rest.is_empty() {
        let tag = rest.strip_prefix('<').and_then(|tag| tag.split_once('>'));
        let is_tag = tag.is_some_and(|(tag, _)| {
            tag.starts_with(|c: char| c.is_ascii_alphabetic() || c == '/') && !tag.contains('<')
        });
        if let (Some((tag, after)), true) = (tag, is_tag) {
            rest = after;
            let name = tag
                .trim_start_matches('/')
                .split([' ', '\n'])
                .next()
                .unwrap();
            if tag == "br /" {
                all.push(("\u{23CE}".into(), marks_of(&around)));
            } else if name == "img" {
                all.push((format!("<{tag}>"), marks_of(&around)));
            } else if MARKS.contains(&name) && !is_code_block {
                if tag.starts_with('/') {
                    if let Some(at) = around
                        .iter()
                        .rposition(|t| t.split(' ').next() == Some(name))
                    {
                        around.remove(at);
                    }
                } else {
                    around.push(tag.into());
                }
            } else {
                is_code_block = match name {
                    "pre" => rest.starts_with("<code"),
                    _ => is_code_block,
                };
                all.push((format!("<{tag}>"), "block".into()));
            }
        } else {
            let first = rest.chars().next().unwrap().len_utf8();
            let next = rest[first..].find('<').map_or(rest.len(), |at| at + first);
            // In a paragraph the end of a line is a blank.
            let text = &rest[..next];
            let text = if is_code_block {
                text.into()
            } else {
                text.replace('\n', " ")
            };
            all.push((text, marks_of(&around)));
            rest = &rest[next..];
        }
    }
    // Letters with the same around them belong together, and blanks beside a block are nobody's, if they are not code.
    let mut runs: Vec<(String, String)> = Vec::new();
    for (text, marks) in all {
        match runs.last_mut() {
            Some(last) if last.1 == marks && marks != "block" => last.0 += &text,
            _ => runs.push((text, marks)),
        }
    }
    let is_block = |run: Option<&(String, String)>| {
        run.is_none_or(|(tag, marks)| {
            marks == "block" && !tag.contains("pre") && !tag.contains("code")
        })
    };
    let mut all = Vec::new();
    for (n, (text, marks)) in runs.iter().enumerate() {
        let mut text = &**text;
        if marks != "block" && !marks.split(',').any(|mark| mark == "code") {
            if is_block(n.checked_sub(1).and_then(|before| runs.get(before))) {
                text = text.trim_start_matches(' ');
            }
            if is_block(runs.get(n + 1)) {
                text = text.trim_end_matches(' ');
            }
        }
        if !text.is_empty() {
            all.push(format!("{marks}|{text}"));
        }
    }
    all
}

fn marks_of(around: &[String]) -> String {
    let mut marks = around.to_vec();
    marks.sort();
    marks.dedup();
    marks.join(",")
}

struct Example {
    number: u64,
    section: String,
    markdown: String,
    html: String,
}

fn examples() -> Vec<Example> {
    let all = include_str!("../testdata/commonmark-0.31.2/spec.json");
    let all: serde_json::Value = serde_json::from_str(all).unwrap();
    let text = |example: &serde_json::Value, of: &str| example[of].as_str().unwrap().to_owned();
    let all = all.as_array().unwrap().iter().map(|example| Example {
        number: example["example"].as_u64().unwrap(),
        section: text(example, "section"),
        markdown: text(example, "markdown"),
        html: text(example, "html"),
    });
    all.collect()
}

#[test]
fn every_example_of_commonmark_is_read_as_it_says() {
    let examples = examples();
    assert_eq!(examples.len(), 652);
    let mut wrong = Vec::new();
    for example in &examples {
        let document = document(&example.markdown);
        let (got, is) = (seen(&html(&document)), seen(&example.html));
        if got != is {
            wrong.push(format!(
                "#{} {:?}\n   got {got:?}\n    is {is:?}",
                example.number, example.markdown
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} differ:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// The comparison is worth nothing if it takes one thing for another.
#[test]
fn the_comparison_sees_what_differs() {
    for (one, other) in [
        ("<p>a</p>", "<p>b</p>"),
        ("<p>a</p>", "a"),
        ("<p>a b</p>", "<p>a  b</p>"),
        ("<p><em>a</em></p>", "<p>a</p>"),
        ("<p><em>a</em> b</p>", "<p><em>a b</em></p>"),
        ("<p><em>a</em></p>", "<p><strong>a</strong></p>"),
        ("<p>a<br />b</p>", "<p>a\nb</p>"),
        ("<p><a href=\"a\">x</a></p>", "<p><a href=\"b\">x</a></p>"),
        ("<p>&lt;b&gt;</p>", "<p><b></p>"),
        ("<ul><li>a</li></ul>", "<ul><li><p>a</p></li></ul>"),
        (
            "<pre><code>a\n b</code></pre>",
            "<pre><code>a\nb</code></pre>",
        ),
        ("<ol start=\"2\"></ol>", "<ol></ol>"),
        ("<p><code>  </code></p>", "<p></p>"),
        ("<p><code> a</code></p>", "<p><code>a</code></p>"),
    ] {
        assert_ne!(seen(one), seen(other));
    }
    let nested = "<p><strong><em><em>a</em></em></strong>\nb</p>\n";
    assert_eq!(seen(nested), seen("<p><em><strong>a</strong></em> b</p>"));
}

/// No example's HTML is anything but letters: what looks like it is said to be, and all of it is there.
#[test]
fn html_in_an_example_is_text() {
    let sections = ["HTML blocks", "Raw HTML"];
    let examples = examples();
    let of_these = examples.iter().filter(|e| sections.contains(&&*e.section));
    let mut with = 0;
    for example in of_these {
        let document = document(&example.markdown);
        let marked: String = document
            .blocks
            .iter()
            .filter_map(|block| match block {
                Block::Leaf(leaf) => Some(leaf),
                _ => None,
            })
            .flat_map(|leaf| document.runs(leaf))
            .filter(|(span, _)| span.style.is_markup)
            .map(|(_, text)| text)
            .collect();
        with += usize::from(!marked.is_empty());
        // Every tag that the HTML has and Markdown did not make.
        for tag in [
            "<table", "<div", "<script", "<style", "<!--", "<?", "<!A", "<![", "<del>", "<bab",
        ] {
            let written = example.html.matches(tag).count();
            assert_eq!(
                marked.matches(tag).count(),
                written,
                "#{} {tag}",
                example.number
            );
        }
    }
    assert!(with > 40, "{with}");
}

#[test]
fn tables_tasks_and_struck_text_are_read_as_github_says() {
    for (markdown, is) in [
        (
            "| foo | bar |\n| --- | --- |\n| baz | bim |",
            "<table><tr><th>foo</th><th>bar</th></tr><tr><td>baz</td><td>bim</td></tr></table>",
        ),
        (
            "| abc | defghi |\n:-: | -----------:\nbar | baz",
            "<table><tr><th align=\"center\">abc</th><th align=\"right\">defghi</th></tr>\
             <tr><td align=\"center\">bar</td><td align=\"right\">baz</td></tr></table>",
        ),
        (
            "| f\\|oo  |\n| :------ |\n| b `\\|` az |\n| b **\\|** im |",
            "<table><tr><th align=\"left\">f|oo</th></tr>\
             <tr><td align=\"left\">b <code>|</code> az</td></tr>\
             <tr><td align=\"left\">b <strong>|</strong> im</td></tr></table>",
        ),
        (
            "| abc | def |\n| --- | --- |\n| bar | baz |\n> bar",
            "<table><tr><th>abc</th><th>def</th></tr><tr><td>bar</td><td>baz</td></tr></table>\
             <blockquote><p>bar</p></blockquote>",
        ),
        (
            "| abc | def |\n| --- | --- |\n| bar | baz |\nbar\n\nbar",
            "<table><tr><th>abc</th><th>def</th></tr><tr><td>bar</td><td>baz</td></tr>\
             <tr><td>bar</td><td></td></tr></table><p>bar</p>",
        ),
        (
            "| abc | def |\n| --- |\n| bar |",
            "<p>| abc | def | | --- | | bar |</p>",
        ),
        (
            "| abc | def |\n| --- | --- |\n| bar |\n| bar | baz | boo |",
            "<table><tr><th>abc</th><th>def</th></tr><tr><td>bar</td><td></td></tr>\
             <tr><td>bar</td><td>baz</td></tr></table>",
        ),
        (
            "- [ ] foo\n- [x] bar",
            "<ul><li>[ ]foo</li><li>[x]bar</li></ul>",
        ),
        (
            "- [x] foo\n  - [ ] bar\n  - [x] baz\n- [ ] bim",
            "<ul><li>[x]foo<ul><li>[ ]bar</li><li>[x]baz</li></ul></li><li>[ ]bim</li></ul>",
        ),
        (
            "~~Hi~~ Hello, ~there~ world!",
            "<p><del>Hi</del> Hello, <del>there</del> world!</p>",
        ),
        (
            "This ~~has a\n\nnew paragraph~~.",
            "<p>This ~~has a</p><p>new paragraph~~.</p>",
        ),
        (
            "This will ~~~not~~~ strike.",
            "<p>This will ~~~not~~~ strike.</p>",
        ),
        // Right under a paragraph it is one if its first line begins with `|`, and part of that if not. For GitHub both
        // are tables.
        (
            "text\n| a | b |\n| - | - |\n| c | d |",
            "<p>text</p><table><tr><th>a</th><th>b</th></tr><tr><td>c</td><td>d</td></tr></table>",
        ),
        (
            "text\na | b\n:-: | -\nc | d",
            "<p>text a | b :-: | - c | d</p>",
        ),
    ] {
        assert_eq!(seen(&html(&document(markdown))), seen(is), "{markdown}");
    }
}
