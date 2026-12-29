//! Where in a file each part of a document comes from, and that nothing of the file is lost.
#![cfg(windows)]

use std::ops::Range;
use std::time::{Duration, Instant};

use preview_markdown::link::Goes;
use preview_markdown::{read, Block, Document, Kind, Leaf, Style};

fn document(text: &str) -> Document {
    let by = Instant::now() + Duration::from_secs(60);
    read(text, text.len() as u64, by).unwrap_or_else(|why| panic!("{why:?}: {text:?}"))
}

fn leaves(document: &Document) -> impl Iterator<Item = &Leaf> {
    document.blocks.iter().filter_map(|block| match block {
        Block::Leaf(leaf) => Some(leaf),
        _ => None,
    })
}

fn seen(text: &str) -> Vec<String> {
    let document = document(text);
    let seen = leaves(&document).map(|leaf| document.text(leaf).to_owned());
    seen.collect()
}

fn wide(range: &Range<u32>) -> Range<usize> {
    range.start as usize..range.end as usize
}

/// How many lines of `text` end in it, however they do.
fn lines(text: &str) -> usize {
    text.replace("\r\n", "\n").matches(['\r', '\n']).count()
}

/// Whether all that a document says of itself and of the file goes together.
fn check(text: &str, document: &Document) {
    let (mut end, mut span, mut source, mut open) = (0, 0, 0, 0);
    for block in &document.blocks {
        let leaf = match block {
            Block::Open(_) => {
                open += 1;
                continue;
            }
            Block::Close => {
                open -= 1;
                assert!(open >= 0, "{text:?}");
                continue;
            }
            Block::Leaf(leaf) => leaf,
        };
        assert_eq!((leaf.text.start, leaf.spans.start), (end, span), "{text:?}");
        assert!(document.text.get(wide(&leaf.text)).is_some(), "{text:?}");
        let mut at = leaf.text.start;
        for span in &document.spans[wide(&leaf.spans)] {
            assert!(
                span.end > at || span.end == at && span.picture.is_some(),
                "{text:?}"
            );
            assert!(document.text.is_char_boundary(span.end as usize));
            at = span.end;
            assert!(span
                .link
                .is_none_or(|n| (n as usize) < document.links.len()));
            assert!(span
                .picture
                .is_none_or(|n| (n as usize) < document.pictures.len()));
        }
        assert_eq!(at, leaf.text.end, "{text:?}");
        (end, span) = (leaf.text.end, leaf.spans.end);
        let from = wide(&leaf.source);
        assert!(text.get(from.clone()).is_some(), "{from:?} of {text:?}");
        assert!(from.start >= source, "{from:?} after {source} of {text:?}");
        source = from.start;
        assert_eq!(leaf.line as usize, lines(&text[..from.start]), "{text:?}");
    }
    assert_eq!(open, 0, "{text:?}");
    assert_eq!(end as usize, document.text.len());
    assert_eq!(span as usize, document.spans.len());
    assert!(!document.text.contains(['\0', '\r']), "{text:?}");
    for heading in &document.headings {
        let block = &document.blocks[*heading as usize];
        assert!(matches!(block, Block::Leaf(leaf) if matches!(leaf.kind, Kind::Heading(1..=6))));
    }
}

/// A link that is said once and used so often that the parser gets a blank line of 8 MB in front of the text.
fn bomb() -> (String, usize) {
    let times = 100;
    let text = format!(
        "[the bomb]: /{}\n\n{}\n\n",
        "b".repeat(3_000),
        "[the bomb]\n".repeat(times)
    );
    (text, times)
}

/// All of a leaf that can be told without the numbers of anything else.
type Whole<'a> = (
    &'a Kind,
    Vec<(&'a str, Style, Option<&'a str>, Option<&'a str>)>,
    Range<u32>,
    u32,
);

fn whole(document: &Document) -> Vec<Whole<'_>> {
    let all = leaves(document).map(|leaf| {
        let runs = document.runs(leaf).map(|(span, text)| {
            let link = span.link.map(|n| &*document.links[n as usize].to);
            let picture = span.picture.map(|n| &*document.pictures[n as usize].at);
            (text, span.style, link, picture)
        });
        (&leaf.kind, runs.collect(), leaf.source.clone(), leaf.line)
    });
    all.collect()
}

fn examples() -> Vec<String> {
    let all = include_str!("../testdata/commonmark-0.31.2/spec.json");
    let all: serde_json::Value = serde_json::from_str(all).unwrap();
    let all = all.as_array().unwrap().iter();
    all.map(|example| example["markdown"].as_str().unwrap().to_owned())
        .collect()
}

/// The blank line that a parser is given for these is nowhere in what comes of them: the same text is the same after a
/// bomb as without one, and as many bytes and lines further on as the bomb is long.
#[test]
fn a_blank_line_that_is_not_in_the_file_moves_nothing() {
    let (bomb, times) = bomb();
    let more = [
        "# 標題\r\n\r\n一\r\n二\r\n\r\n- a\r\n- 中 `b`\r\n",
        "a\rb\r\r# c\r",
        "\0\n\n| 中 | b |\n|---|---|\n| \0 | ![c](d) |\n",
        "[^1]: note\n\n[^2]: another\nand more",
    ];
    for text in examples().into_iter().chain(more.map(String::from)) {
        let (alone, after) = (document(&text), document(&(bomb.clone() + &text)));
        check(&(bomb.clone() + &text), &after);
        let mut alone = whole(&alone);
        for leaf in &mut alone {
            leaf.2 = leaf.2.start + bomb.len() as u32..leaf.2.end + bomb.len() as u32;
            leaf.3 += lines(&bomb) as u32;
        }
        let after = whole(&after);
        // None of them is left out, and each counts for 3,001 bytes: without the blank line there would be 33.
        let linked = after[0].1.iter().filter(|run| run.2.is_some()).count();
        assert_eq!((linked, after[0].2.start, after[0].3), (times, 3_015, 2));
        assert_eq!(after[1..], alone, "{text:?}");
    }
}

#[test]
fn a_blank_line_that_is_not_in_the_file_moves_nothing_after_what_is_before_the_text() {
    let (bomb, _) = bomb();
    for end in ["\n", "\r\n", "\r"] {
        let front = format!("---{end}title: 題{end}---{end}");
        let rest = format!("{bomb}# 中{end}{end}text{end}");
        let text = format!("{front}{rest}");
        let read = document(&text);
        check(&text, &read);
        let all: Vec<_> = leaves(&read).collect();
        assert_eq!(all[0].kind, Kind::Front);
        assert_eq!((wide(&all[0].source), all[0].line), (0..front.len(), 0));
        assert_eq!(read.text(all[0]), "---\ntitle: 題\n---");
        let heading = &text[wide(&all[2].source)];
        assert_eq!(heading.trim_end(), "# 中");
        assert_eq!(all[2].line as usize, 3 + lines(&bomb));
        assert_eq!(text[wide(&all[3].source)].trim_end(), "text");
    }
}

#[test]
fn each_part_is_where_it_is_said_to_be() {
    let text = "---\r\na: b\r\n---\r\n# 一 #\r\n\r\npara\r\ngraph\r\n\r\n> - in *it*\r\n\r\n```rs\r\ncode\r\n\r\n```\r\n***\r\n<!-- a -->\r\n";
    let document = document(text);
    check(text, &document);
    let is = [
        ("---\na: b\n---", "---\r\na: b\r\n---\r\n", 0),
        ("一", "# 一 #", 3),
        ("para graph", "para\r\ngraph", 5),
        ("in it", "in *it*", 8),
        ("code\n", "```rs\r\ncode\r\n\r\n```", 10),
        ("", "***", 14),
        ("<!-- a -->", "<!-- a -->", 15),
    ];
    let all: Vec<_> = leaves(&document)
        .map(|leaf| {
            let source = &text[wide(&leaf.source)];
            let source = match leaf.kind {
                Kind::Front => source,
                _ => source.trim_end(),
            };
            (document.text(leaf), source, leaf.line)
        })
        .collect();
    assert_eq!(all, is);
}

#[test]
fn all_examples_go_together() {
    for text in examples() {
        check(&text, &document(&text));
        let text = text.replace('\n', "\r\n");
        check(&text, &document(&text));
        let text = text.replace("\r\n", "\r");
        check(&text, &document(&text));
    }
}

/// However its lines end, a document is the same.
#[test]
fn the_ends_of_lines_are_all_the_same() {
    for text in examples().iter().filter(|text| !text.contains('\r')) {
        let own = document(text);
        for end in ["\r\n", "\r"] {
            let other = document(&text.replace('\n', end));
            assert_eq!(own.text, other.text, "{text:?} with {end:?}");
            let spans = own.spans == other.spans;
            assert!(spans && own.links == other.links, "{text:?} with {end:?}");
            assert_eq!(own.blocks.len(), other.blocks.len());
        }
    }
}

/// Anything at all is a document.
#[test]
fn nothing_makes_it_fail() {
    const PARTS: [&str; 56] = [
        "a",
        "b",
        "中",
        "é",
        "\u{1F600}",
        "\0",
        "1",
        " ",
        "  ",
        "    ",
        "\n",
        "\n",
        "\n\n",
        "\r\n",
        "\r",
        "*",
        "**",
        "_",
        "~~",
        "`",
        "```\n",
        "[",
        "]",
        "(",
        ")",
        "[a]",
        "[a]: b\n",
        "[^a]",
        "[^a]:",
        "[^b]: c\n",
        "![",
        "<",
        ">",
        "<a@b>",
        "<b>",
        "<!--",
        "-->",
        "<div>",
        "&",
        "&amp;",
        "&#0;",
        "&#13;",
        "&#10;",
        "\\",
        "|",
        "|-|-|\n",
        "---\n",
        "a: b\n",
        "- ",
        "+ ",
        "1. ",
        "\t",
        "# ",
        "=\n",
        "\u{FEFF}",
        "- [x] ",
    ];
    let mut seed = 7_u64;
    let mut any = |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % below as u64) as usize
    };
    for _ in 0..20_000 {
        let text: String = (0..any(40)).map(|_| PARTS[any(PARTS.len())]).collect();
        check(&text, &document(&text));
    }
}

/// A note of one word is, for CommonMark, where a link leads, and would be gone.
#[test]
fn a_note_is_seen_as_it_is_written() {
    for (text, is) in [
        ("[^1]: note", &["[^1]: note"][..]),
        ("text[^1]\n\n[^1]: note\n", &["text[^1]", "[^1]: note"]),
        ("[^1]: note\n\ntext[^1]\n", &["[^1]: note", "text[^1]"]),
        (
            "[^1]: a note of more words\n",
            &["[^1]: a note of more words"],
        ),
        ("[^1]: a\n[^2]: b\n", &["[^1]: a", "[^2]: b"]),
        // The parser keeps the first alone.
        ("[^1]: a\n\n[^1]: b\n", &["[^1]: a", "[^1]: b"]),
        ("[^1]: a \"b\"\n", &["[^1]: a \"b\""]),
        ("[^1]:\n  note\n\ntext", &["[^1]: note", "text"]),
        ("[^1]:\n2026\n\ntext", &["[^1]: 2026", "text"]),
        ("> [^1]:\n> 2.5\n", &["[^1]: 2.5"]),
        ("[^1]:\n[a]\n\n[a]", &["[^1]: [a]", "[a]"]),
        ("[^1]: a '\n[b]: c\nd'\n", &["[^1]: a ' [b]: c d'"]),
        ("[^a\\]b]: note\n", &["[^a\\]b]: note"]),
        ("[^a\nb]: note\n", &["[^a b]: note"]),
        // The same of one that the parser does not tell of.
        (
            "[^1]: a\n\n[^1]:\n2026\n\ntext",
            &["[^1]: a", "[^1]: 2026", "text"],
        ),
        ("[^1]: a\n\n[^1]:\n[a]\n[b]: c\n", &["[^1]: a", "[^1]: [a]"]),
        (
            "[^1]: a\n\n[^1]: b\n[foo\nbar]: /url\n\n[foo bar]",
            &["[^1]: a", "[^1]: b", "foo bar"],
        ),
        ("[^a\\]b]: a\n[^a\\]b]: c", &["[^a\\]b]: a", "[^a\\]b]: c"]),
        ("- [^1]: note\n- b\n", &["[^1]: note", "b"]),
        ("> [^1]: note\n\ntext", &["[^1]: note", "text"]),
        ("[^1]: a\n[foo]: /url\n\n[foo]", &["[^1]: a", "foo"]),
        ("# a\n[^1]: note\n# b", &["a", "[^1]: note", "b"]),
        ("[^註]: 說明\n", &["[^註]: 說明"]),
        (
            "[text][^1] ![picture][^1]\n\n[^1]: note",
            &["[text][^1] ![picture][^1]", "[^1]: note"],
        ),
        // It is there once where it is seen as it is.
        ("```\n[^1]: note\n```\n", &["[^1]: note"]),
        ("    [^1]: note\n", &["[^1]: note"]),
        ("text\n[^1]: note\n", &["text [^1]: note"]),
        ("<!--\n[^1]: note\n-->\n", &["<!--\n[^1]: note\n-->"]),
    ] {
        let read = document(text);
        check(text, &read);
        assert_eq!(seen(text), is, "{text:?}");
        let links: Vec<_> = read.links.iter().map(|link| &*link.to).collect();
        let is_foo = text.contains("[foo");
        assert_eq!(
            links,
            if is_foo { vec!["/url"] } else { vec![] },
            "{text:?}"
        );
        assert!(read.pictures.is_empty(), "{text:?}");
    }
}

#[test]
fn what_is_before_the_text_is_seen_first_and_as_it_is_written() {
    let text = "---\ntitle: *a* [b](c)\ntags:\n  - <b>\n---\n---\n\ntext";
    let read = document(text);
    check(text, &read);
    let all: Vec<_> = leaves(&read).collect();
    assert_eq!(all[0].kind, Kind::Front);
    assert_eq!(read.text(all[0]), &text[..text.len() - 10]);
    assert_eq!((&all[1].kind, all[1].line), (&Kind::Rule, 5));
    assert_eq!((read.text(all[2]), all[2].line), ("text", 7));
    assert!(read.links.is_empty());
    // One that is none is Markdown, and all of it is there.
    assert_eq!(seen("---\nA paragraph.\n---\n"), ["", "A paragraph."]);
    assert_eq!(seen("---\ntitle: a\n"), ["", "title: a"]);
}

/// Nothing of it does anything, nor is it hidden.
#[test]
fn html_is_text() {
    for html in [
        "<script>alert(1)</script>",
        "<style>\n* { color: red }\n</style>",
        "<!-- a note -->",
        "<iframe src=\"https://a.example\"></iframe>",
        "<meta http-equiv=\"refresh\" content=\"0;url=https://a.example\">",
        "<form action=\"https://a.example\"><input name=\"a\"></form>",
        "<div onclick=\"alert(1)\">a</div>",
        "<details>\n<summary>a</summary>\n</details>",
    ] {
        let read = document(html);
        check(html, &read);
        assert_eq!(read.text, html);
        assert!(read.links.is_empty() && read.pictures.is_empty(), "{html}");
        let marked = leaves(&read).all(|leaf| leaf.kind == Kind::Markup);
        let spans = read.spans.iter();
        assert!(marked || spans.clone().any(|span| span.style.is_markup));
    }
    let inline = "a <img src=\"https://a.example/a.png\" onerror=\"b\"> <b>c</b><br>d";
    let read = document(inline);
    assert_eq!(read.text, inline);
    assert!(read.pictures.is_empty() && read.spans.iter().all(|span| !span.style.is_bold));
    // Written as its letters it is letters, and does not become HTML or Markdown after all.
    let read = document("&lt;script&gt; &#42;a&#42; &#91;b](c)");
    assert_eq!(read.text, "<script> *a* [b](c)");
    assert!(read.links.is_empty() && read.spans.len() == 1);
    assert_eq!(read.spans[0].style, Style::default());
}

#[test]
fn what_is_not_taken_over_is_text() {
    for text in [
        "$a^2$ and $$b$$",
        "https://a.example and www.a.example",
        ":smile: ==a== H~2",
        "[[a]] {#b}",
        "@somebody #1",
    ] {
        let read = document(text);
        assert_eq!(read.text, text);
        assert!(read.links.is_empty() && read.spans.len() == 1, "{text}");
    }
    let read = document("```mermaid\ngraph TD\n```");
    assert_eq!(
        leaves(&read).next().unwrap().kind,
        Kind::Code("mermaid".into())
    );
    assert_eq!(read.text, "graph TD");
}

#[test]
fn links_and_pictures_are_what_they_say() {
    let read = document(
        "[a *b*](https://a.example \"t\") <c@d.example> <https://e.example/f> [g](#h) \
         ![i *j* [k](l)](m.png \"n\") [![o](p.png)](https://q.example) ![](r.png)",
    );
    let to: Vec<_> = read.links.iter().map(|l| (&*l.to, &*l.title)).collect();
    assert_eq!(
        to,
        [
            ("https://a.example", "t"),
            ("mailto:c@d.example", ""),
            ("https://e.example/f", ""),
            ("#h", ""),
            ("https://q.example", ""),
        ]
    );
    assert_eq!(read.links[1].goes, Goes::Mail);
    assert_eq!(read.links[3].goes, Goes::Here("h".into()));
    let at: Vec<_> = read.pictures.iter().map(|p| (&*p.at, &*p.title)).collect();
    assert_eq!(at, [("m.png", "n"), ("p.png", ""), ("r.png", "")]);
    let all: Vec<_> = leaves(&read).collect();
    let runs = read.runs(all[0]).filter(|(span, _)| span.picture.is_some());
    let runs: Vec<_> = runs.map(|(span, text)| (text, span.link)).collect();
    assert_eq!(runs, [("i j k", None), ("o", Some(4)), ("", None)]);
}

#[test]
fn a_heading_is_found_by_its_name() {
    let text = "# One\n## Two *words*, `c_d`!\n# One\n# 中文 標題\n# One\n# one-1\nother\n===\n# ![pic](a) x\n";
    let read = document(text);
    let line = |name: &str| {
        let block = read.heading(name)?;
        match &read.blocks[block] {
            Block::Leaf(leaf) => Some(leaf.line),
            block => panic!("{block:?}"),
        }
    };
    for (name, is) in [
        ("one", Some(0)),
        ("two-words-c_d", Some(1)),
        ("one-1", Some(2)),
        ("中文-標題", Some(3)),
        ("one-2", Some(4)),
        ("other", Some(6)),
        ("one-1-1", Some(5)),
        ("one-3", None),
        ("One", None),
        ("", None),
        ("one-01", None),
    ] {
        assert_eq!(line(name), is, "{name}");
    }
    // One may have the name already that another would get.
    let read = document("# a\n\n# a-1\n\n# a\n\n# a\n\n# a-1\n");
    let found = ["a", "a-1", "a-2", "a-3", "a-1-1", "a-4"].map(|name| read.heading(name));
    assert_eq!(found, [Some(0), Some(1), Some(2), Some(3), Some(4), None]);
}

/// However notes are written, no word in them is gone. Without numbers of lists, which would take some for theirs.
#[test]
fn no_word_of_a_note_is_lost() {
    const PARTS: [&str; 21] = [
        "[^1]: ",
        "[^1]: ",
        "[^2]:",
        "[^3]:\n",
        "[^a\\]b]: ",
        "[^a\nb]: ",
        "[^1]",
        "\n",
        "\n",
        "\n\n",
        "\r\n",
        "> ",
        "- ",
        "  ",
        "\t",
        "\"",
        "\"",
        "'",
        "(",
        "# ",
        " ",
    ];
    let mut seed = 3_u64;
    let mut any = |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % below as u64) as usize
    };
    for _ in 0..40_000 {
        let mut text = String::new();
        let mut words = Vec::new();
        for n in 0..1 + any(16) {
            if any(3) == 0 {
                // Some are only numbers.
                words.push(format!("{}{}", ["w", ""][any(2)], 100 + n));
                text += &words[words.len() - 1];
            } else {
                text += PARTS[any(PARTS.len())];
            }
        }
        let read = document(&text);
        check(&text, &read);
        for word in &words {
            assert!(
                read.text.contains(word),
                "{word} of {text:?}: {:?}",
                read.text
            );
        }
    }
}
