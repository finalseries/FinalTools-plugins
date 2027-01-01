//! What a document says, as files of other kinds.

use crate::blocks::{self, of_text, of_word};
use crate::md::{self, Block, Inline, Kind, Marks, Source, What};
use crate::word::pack::{self, Now, Pack, Parts};
use crate::word::xml::escape;
use crate::word::Editor;
use crate::{docx, html, plain, reason, Images};

/// A picture of one colour.
fn png(w: u32, h: u32) -> Vec<u8> {
    let mut bytes = std::io::Cursor::new(Vec::new());
    let image = image::RgbImage::from_pixel(w, h, image::Rgb([200, 40, 40]));
    image.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
    bytes.into_inner()
}

const SAMPLE: &str = "# 标题 *one*

一段**粗的**、*斜的*、~~划掉~~和 `code`，还有[链接](https://a.b/c?d=1&e=2)。\\
第二行

## 二级

- 甲
- 乙
  1. 里面一
  2. 里面二
- 丙

3. 从三开始
4. 四

- [x] 做完
- [ ] 没做

> 引用 <b>&

```rust
fn a() {
\tif a < b {}
}
```

| 名 | 数 | 中 |
| :-- | --: | :-: |
| a | 1 | **b** |
| 只有一格 |

---

![红](a.png) 完
";

fn blocks(text: &str) -> Vec<Block> {
    Source::new(text).blocks
}

fn red(src: &str) -> Option<Vec<u8>> {
    (src == "a.png").then(|| png(4, 2))
}

fn markdown(blocks: Vec<Block>) -> String {
    md::write(&Source::new(""), blocks).unwrap().text
}

/// A Word file with this in it.
fn word_of(inside: &str) -> Editor {
    let pack = Pack::open(pack::new().into()).unwrap();
    let mut parts = Parts::new();
    let main = Now {
        pack: &pack,
        parts: &mut parts,
    };
    let main = main.text(&pack.main).unwrap();
    let main = main.replacen("<w:p/>", inside, 1).into_bytes();
    parts.insert(pack.main.clone(), main.into());
    Editor::open(pack.write(&parts).unwrap().into()).unwrap()
}

fn par(props: &str, text: &str) -> String {
    let text = escape(text);
    format!("<w:p><w:pPr>{props}</w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>")
}

#[test]
fn markdown_to_word_and_back() {
    let bytes = docx::make(&blocks(SAMPLE), &red).unwrap();
    let editor = Editor::open(bytes.into()).unwrap();
    let back = markdown(of_word(&editor));
    // What Word has no word for comes back as what it looks like.
    let same = [
        "# 标题 *one*\n",
        "一段**粗的**、*斜的*、~~划掉~~和 `code`，还有[链接](https://a.b/c?d=1&e=2)。",
        "第二行\n",
        "## 二级\n",
        "- 甲\n- 乙\n  1. 里面一\n  2. 里面二\n- 丙\n",
        "3. 从三开始\n4. 四\n",
        "☑",
        "引用 ",
        "fn a() {\n\tif a < b {}\n}\n```\n",
        "| 名 | 数 | 中 |",
        "只有一格",
        "---\n",
        "![图片](",
    ];
    for part in same {
        assert!(back.contains(part), "{part}\n————\n{back}");
    }
}

#[test]
fn a_page_shows_what_is_said_and_runs_nothing() {
    let page = html::make(&blocks(SAMPLE), "a<b", &red).unwrap();
    for part in [
        "<title>a&lt;b</title>",
        "<h1>标题 <em>one</em></h1>",
        "<strong>粗的</strong>",
        "<a href=\"https://a.b/c?d=1&amp;e=2\">链接</a>",
        "<br>第二行</p>",
        "<ol start=\"3\">",
        "checked disabled> 做完",
        "if a &lt; b {}",
        "<td style=\"text-align:right\">1</td>",
        "<th style=\"text-align:center\">中</th>",
        "<img src=\"data:image/png;base64,",
        "alt=\"红\" width=\"4\"",
    ] {
        assert!(page.contains(part), "{part}\n————\n{page}");
    }
    let bad = "<script>alert(1)</script>\n\n[x](javascript:alert%281%29) ![](https://a.b/t.png)\n";
    let page = html::make(&blocks(bad), "x", &|_| None).unwrap();
    assert!(!page.contains("<script"), "{page}");
    assert!(!page.contains("href=\"javascript"), "{page}");
    assert!(!page.contains("<img"), "{page}");
    // No link within a link, and one end of a line for one.
    let page = html::make(
        &blocks("[![x](https://a.b/t.png)](https://c.d)\n"),
        "x",
        &|_| None,
    )
    .unwrap();
    assert!(page.contains("<a href=\"https://c.d\">[x]</a>"), "{page}");
    let page = html::make(&of_text("a\n  b"), "x", &|_| None).unwrap();
    assert!(page.contains("<p class=\"kept\">a<br>  b</p>"), "{page}");
}

#[test]
fn plain_text_has_the_words_and_the_marks_of_lists() {
    let text = plain::make(&blocks(SAMPLE));
    for part in [
        "标题 one\n\n一段粗的、斜的、划掉和 code，还有链接（https://a.b/c?d=1&e=2）。\n第二行\n",
        "- 甲\n- 乙\n  1. 里面一\n  2. 里面二\n- 丙\n",
        "3. 从三开始\n4. 四\n",
        "[x] 做完\n[ ] 没做\n",
        "名\t数\t中\na\t1\tb\n",
        "[红] 完\n",
    ] {
        assert!(text.contains(part), "{part}\n————\n{text}");
    }
    assert_eq!(plain::make(&[]), "");
    let code = |text: &str| {
        let info = String::new();
        let text = text.into();
        Block::new(md::Kind::Code { info, text })
    };
    let mut all = blocks("- a\n- b\n");
    if let md::Kind::List(list) = &mut all[0].kind {
        list.items[0].blocks = vec![code("\nx\ny")];
        list.items[1].blocks.clear();
    }
    assert_eq!(plain::make(&all), "- \n  x\n  y\n- \n");
    // What ends with spaces or with empty cells keeps them.
    assert_eq!(plain::make(&[code("a  \n  \nb\t")]), "a  \n  \nb\t\n");
    let table = blocks("| a | b | c |\n| - | - | - |\n| 1 | | |\n");
    assert_eq!(plain::make(&table), "a\tb\tc\n1\t\t\n");
}

#[test]
fn lines_of_a_source_are_put_together() {
    let say = |text: &str| plain::make(&blocks::shown(blocks(text)));
    assert_eq!(say("中文\n接着\n"), "中文接着\n");
    assert_eq!(say("one\ntwo\n"), "one two\n");
    assert_eq!(say("---\na: 1\n---\n\n<!-- x -->\n\n字\n"), "字\n");
    let two = of_text("甲\r\n  乙\r\n\r\n\r\n丙");
    assert_eq!(plain::make(&two), "甲\n  乙\n\n丙\n");
}

/// Has numbers of two levels: 1. and 1.1.
fn numbered(inside: &str) -> Editor {
    let bytes = docx::make(&blocks("1. a\n"), &red).unwrap();
    let pack = Pack::open(bytes.into()).unwrap();
    let mut parts = Parts::new();
    let now = Now {
        pack: &pack,
        parts: &mut parts,
    };
    let kinds = pack::kind(&pack, now.parts, "numbering").unwrap();
    let all = now.text(&kinds).unwrap();
    let all = all.replacen("w:val=\"%2.\"", "w:val=\"%1.%2.\"", 1);
    let main = now.text(&pack.main).unwrap();
    let from = main.find("<w:body>").unwrap() + 8;
    let to = main.rfind("<w:sectPr").unwrap();
    let main = format!("{}{inside}{}", &main[..from], &main[to..]);
    now.parts.insert(kinds, all.into_bytes().into());
    now.parts
        .insert(pack.main.clone(), main.into_bytes().into());
    Editor::open(pack.write(&parts).unwrap().into()).unwrap()
}

fn item(level: usize, text: &str) -> String {
    par(
        &format!("<w:numPr><w:ilvl w:val=\"{level}\"/><w:numId w:val=\"1\"/></w:numPr>"),
        text,
    )
}

#[test]
fn numbers_of_more_levels_are_those_of_their_own() {
    let all = [(0, "a"), (1, "b"), (1, "c"), (0, "d"), (1, "e")];
    let all = all.map(|(level, text)| item(level, text)).concat();
    let back = markdown(of_word(&numbered(&all)));
    assert_eq!(back, "1. a\n   1. b\n   2. c\n2. d\n   1. e\n");
}

fn word_with_rels(body: &str, rels: &str) -> Editor {
    let pack = Pack::open(pack::new().into()).unwrap();
    let mut parts = Parts::new();
    let main = pack::text(&pack, &parts, &pack.main).unwrap();
    let main = main.replacen("<w:p/>", body, 1);
    parts.insert(pack.main.clone(), main.into_bytes().into());
    parts.insert(
        "word/_rels/document.xml.rels".into(),
        rels.as_bytes().into(),
    );
    Editor::open(pack.write(&parts).unwrap().into()).unwrap()
}

#[test]
fn word_links_use_the_first_relation_for_each_id() {
    let ids = ["a", "b", "c", "absent", "a"];
    let body = ids.map(|id| {
        format!(r#"<w:p><w:hyperlink r:id="{id}"><w:r><w:t>x</w:t></w:r></w:hyperlink></w:p>"#)
    });
    let rels = r#"<Relationships>
        <Relationship Id="a" Target="../media/a"/>
        <Relationship Id="a" Target="ignored"/>
        <Relationship Id="b"/>
        <Relationship Id="b" Target="ignored"/>
        <Relationship Id="c" Target="https://a.b/?x=1&amp;y=2" TargetMode="External"/>
    </Relationships>"#;
    let editor = word_with_rels(&body.concat(), rels);
    let blocks = of_word(&editor);
    assert_eq!(blocks.len(), ids.len());
    for (block, id) in blocks.iter().zip(ids) {
        let md::Kind::Paragraph(runs) = &block.kind else {
            panic!("expected a paragraph");
        };
        let href = runs[0].marks.link.as_ref().map(|l| l.href.as_str());
        assert_eq!(href, editor.address(id).as_deref(), "{id}");
    }
}

#[test]
fn a_new_page_or_column_within_a_paragraph_parts_words() {
    let brk = |kind: &str| format!("<w:r><w:br w:type=\"{kind}\"/></w:r>");
    let word = |w: &str| format!("<w:r><w:t>{w}</w:t></w:r>");
    let (page, column) = (brk("page"), brk("column"));
    let all = format!(
        "<w:p>{page}{}{page}{}{column}<w:r><w:br/></w:r>{}{page}</w:p><w:p>{page}</w:p>",
        word("Hello"),
        word("World"),
        word("!")
    );
    let said = plain::make(&of_word(&word_of(&all)));
    assert_eq!(said, "Hello\nWorld\n\n!\n");
}

fn list(start: Option<u64>, items: Vec<Vec<Block>>) -> Block {
    let item = |blocks| md::Item {
        checked: None,
        blocks,
        span: Default::default(),
        mark: Default::default(),
        indent: Default::default(),
    };
    let items = items.into_iter().map(item).collect();
    Block::new(md::Kind::List(md::List { start, items }))
}

#[test]
fn what_is_in_a_cell_keeps_its_pictures_and_marks() {
    let bytes = docx::make(&blocks("![红](a.png)\n"), &red).unwrap();
    let whole = Editor::open(bytes.into()).unwrap();
    let shot = of_word(&whole).remove(0);
    let bold = || blocks("**b**\n").remove(0);
    let inner = blocks("| x | y |\n| - | - |\n").remove(0);
    let all = [
        blocks("p\n").remove(0),
        list(
            Some(3),
            vec![vec![shot.clone(), list(None, vec![vec![bold()]])], vec![]],
        ),
        Block::new(md::Kind::Quote(vec![shot])),
        inner,
    ];
    let runs = blocks::one(&all);
    let pictures = runs
        .iter()
        .filter(|r| matches!(r.what, md::What::Image { .. }));
    assert_eq!(pictures.count(), 2);
    assert!(runs
        .iter()
        .any(|r| r.marks.bold && r.what == md::What::Text("b".into())));
    assert_eq!(plain::words(&runs), "p\n3. [图片]\n- b\n4.\n[图片]\nx\ty");
}

/// The words of the whole Word file, as it is written.
fn main_of(text: &str, images: Images) -> String {
    let pack = Pack::open(docx::make(&blocks(text), images).unwrap().into()).unwrap();
    let mut parts = Parts::new();
    let now = Now {
        pack: &pack,
        parts: &mut parts,
    };
    now.text(&pack.main).unwrap().to_string()
}

#[test]
fn a_ticked_item_counts() {
    let mut all = list(Some(1), vec![blocks("a\n"), blocks("b\n"), blocks("c\n")]);
    if let md::Kind::List(list) = &mut all.kind {
        list.items[0].checked = Some(true);
        list.items[2].checked = Some(false);
    }
    let bytes = docx::make(&[all], &red).unwrap();
    let back = markdown(of_word(&Editor::open(bytes.into()).unwrap()));
    assert_eq!(back, "1. ☑ a\n2. b\n3. ☐ c\n");
}

#[test]
fn a_picture_in_a_cell_is_no_wider_than_it() {
    let big = |_: &str| Some(png(2000, 100));
    let wide = |text: &str| -> i64 {
        let main = main_of(text, &big);
        let from = main.find("<wp:extent cx=\"").unwrap() + 15;
        main[from..].split('"').next().unwrap().parse().unwrap()
    };
    // Between the margins of the paper, and of one of four columns.
    assert_eq!(wide("![](a.png)\n") / 635, 8306);
    let table = "| a | b | c | d |\n| - | - | - | - |\n| ![](a.png) | | | |\n";
    let cell = wide(table) / 635;
    assert!((1800..=8306 / 4 - 216).contains(&cell), "{cell}");
    // Of thirty, each has little more than its margins.
    let table = format!(
        "|{}\n|{}\n| ![](a.png) |\n",
        " a |".repeat(30),
        " - |".repeat(30)
    );
    let cell = wide(&table) / 635;
    assert!((1..=8306 / 30 - 216).contains(&cell), "{cell}");
}

#[test]
fn numbers_word_does_not_have_are_text() {
    let all = |text: &str| {
        plain::make(&of_word(
            &Editor::open(docx::make(&blocks(text), &red).unwrap().into()).unwrap(),
        ))
    };
    let said = all("40000. 甲\n40001. 乙\n\n    里面\n");
    for part in ["40000.\t甲", "40001.\t乙", "里面"] {
        assert!(said.contains(part), "{said}");
    }
    assert!(all("32767. 甲\n").starts_with("32767. 甲"));
    assert!(all("32767. 甲\n32768. 乙\n").contains("32768.\t乙"));
    let mut ticked = list(Some(40000), vec![blocks("甲\n")]);
    let Kind::List(items) = &mut ticked.kind else {
        panic!()
    };
    items.items[0].checked = Some(true);
    let bytes = docx::make(&[ticked], &red).unwrap();
    let said = plain::make(&of_word(&Editor::open(bytes.into()).unwrap()));
    assert_eq!(said, "40000.\t☑ 甲\n");
}

#[test]
fn a_text_between_two_lines_is_no_setting() {
    let said = |text: &str| plain::make(&crate::blocks::shown(blocks(text)));
    let whole = said("---\n# 标题\n\n正文\n\n---\n\n结尾\n");
    assert!(whole.contains("标题") && whole.contains("正文") && whole.contains("结尾"));
    for text in [
        "https://a.b/c 正文",
        "\"甲: 乙\" 正文: 丙",
        ": 正文",
        "\"正文: 甲",
        "- 甲\n- 乙\n\n注意: 正文",
        "注意: 正文\n- 甲",
        "\n注意: 正文\n",
        "\n第一章: 正文",
        "**注意**: 正文",
        "*注意* : 正文",
        "* 甲 : 正文",
        "*Note : 正文*",
        "& 注意: 正文",
        "    正文: example",
        "\n# 注释\n    正文: example\n    b: c",
        "a: &甲 c\n* 甲 : 正文",
        "a: x # &Note\n*Note : 正文*",
        "- 正文: 甲",
        "a: &b c\n*Note : 正文*",
        "a: &b c\n*b: 正文",
        "![图](a.png): 正文",
        "&nbsp; 正文",
        "> 引用: 正文",
        "a: 正文: 乙\t# 丙",
        "\nNote: 正文: 乙",
        "a: \"甲\" 正文",
        "a: 正文:",
        "    正文\n\n注意: 甲",
    ] {
        let said = said(&format!("---\n{text}\n---\n\n结尾\n"));
        assert!(said.contains("正文") && said.contains("结尾"), "{said}");
    }
    for settings in [
        "title: x",
        "\ntitle: 内部标题",
        "    # 备注\n  title: 内部标题\n  a: b",
        "a: {b: [c, {d: e}]}\nf:\n  - g: h\n    i:\n    - j",
        "!!str title: 内部标题\n&a !<tag:a.b,2000:c> \"b: c\": d\n*a : e",
        "! title: 内部标题\nkey: &b title\n*b : 内部标题",
        "title: 标题\t# 备注: 内容",
        "  # 备注\ntitle: http://a.b/c:d # e: f",
        "a: \"b: c\" # d\nb: {c: d}\nc: \"一\n  二: 三\"\nd: >-\n  四",
        "a: # 注释\n\n- 甲",
        "# 注释\ntitle: \"a: b\"\ntags:\n- a\n- b\n\nmore: [\n  1\n]",
        "text: |\n  一行\n  # 二行",
        "title: 标题\n\"internal:id\": 42",
        "'it''s: a': 1\n\"a\\\": b\" : 2\ndc:title:\t3",
    ] {
        assert_eq!(
            said(&format!("---\n{settings}\n---\n\n结尾\n")),
            "结尾\n",
            "{settings}"
        );
    }
}

#[test]
fn what_is_for_programs_is_shown_nowhere() {
    let text = "> <!-- 备注 -->\n>\n> 正文\n\n- 甲\n\n  <!-- 备注 -->\n\n  [a]: https://b.c\n\n> <!-- 备注 -->\n\n尾\n";
    let shown = crate::blocks::shown(blocks(text));
    assert_eq!(shown.len(), 3);
    let said = plain::make(&shown);
    assert!(!said.contains("备注") && !said.contains("b.c"), "{said}");
    assert!(said.contains("正文") && said.contains("- 甲") && said.contains("尾"));
}

#[test]
fn a_picture_whose_words_are_bold_is_a_picture() {
    let source = Source::new("![**示意** `图`\n二](a.png \"t\") 完\n");
    let Kind::Paragraph(runs) = &source.blocks[0].kind else {
        panic!()
    };
    let picture = What::Image {
        src: "a.png".into(),
        alt: "示意 图 二".into(),
        title: "t".into(),
    };
    assert_eq!(runs[0].what, picture);
    // Changed beside it, it is written as it was.
    let source = Source::new("![**示意**](a.png) 完\n");
    let mut new = source.blocks.clone();
    let Kind::Paragraph(runs) = &mut new[0].kind else {
        panic!()
    };
    runs[1] = Inline::text(" 好", runs[1].marks.clone());
    assert_eq!(
        md::write(&source, new).unwrap().text,
        "![**示意**](a.png) 好\n"
    );
}

#[test]
fn many_spaces_in_a_mark_are_one_step() {
    let bold = Marks {
        bold: true,
        ..Marks::default()
    };
    let spaces = " ".repeat(200_000);
    let runs = vec![
        Inline::text("前", Marks::default()),
        Inline::text(format!("{spaces}粗{spaces}"), bold),
        Inline::text("后", Marks::default()),
    ];
    let begun = std::time::Instant::now();
    let done = crate::markdown(vec![Block::new(Kind::Paragraph(runs))], "", &|_| None).unwrap();
    assert!(done.text.contains("**粗**"));
    assert!(begun.elapsed().as_secs() < 5, "{:?}", begun.elapsed());
}

#[test]
fn comments_and_addresses_go_wherever_they_are() {
    let said = |text: &str| plain::make(&blocks::shown(blocks(text)));
    for (text, left) in [
        ("<!-- 甲 --><!-- 乙 -->\n\n尾\n", "尾\n"),
        ("<!-- 甲\n\n乙 --> <!---->\n<!--> \n\n尾\n", "尾\n"),
        ("甲<!-- 备注 -->乙\n", "甲乙\n"),
        ("甲 `<!-- 码 -->` <b>乙</b>\n", "甲 <!-- 码 --> <b>乙</b>\n"),
        ("# <!-- 备注 -->\n\n尾\n", "尾\n"),
        ("| a<!-- 甲 --> |\n| - |\n| <!-- 乙 --> |\n", "a\n\n"),
        ("<div>\n<!-- 甲 -->\n里\n</div>\n", "<div>\n里\n</div>\n"),
        (
            "<div title=\"<!--\">正文</div>\n",
            "<div title=\"<!--\">正文</div>\n",
        ),
        (
            "<div title='>\"'><!-- 甲 -->1 < 2 <b>乙</b></div>\n",
            "<div title='>\"'>1 < 2 <b>乙</b></div>\n",
        ),
        (
            "<div><title-card><!-- 甲 -->正文</title-card></div>\n",
            "<div><title-card>正文</title-card></div>\n",
        ),
        (
            "<script>\na = \"<!--\";\n</SCRIPT>\n<!-- 甲 -->\n",
            "<script>\na = \"<!--\";\n</SCRIPT>\n",
        ),
        (
            "[说明][a]\n\n[a]: /doc\n  \"标题\"\n[b]:\n  /b\n",
            "说明（/doc）\n",
        ),
    ] {
        assert_eq!(said(text).trim_end(), left.trim_end(), "{text}");
    }
    // A comment that does not end hides the rest, as in a browser.
    assert_eq!(said("甲\n\n<!-- 乙\n\n丙\n"), "甲\n");
}

#[test]
fn code_in_a_cell_keeps_its_lines() {
    let line = |text: &str| {
        let text = escape(text);
        format!("<w:p><w:r><w:rPr><w:rFonts w:ascii=\"Consolas\" w:hAnsi=\"Consolas\"/></w:rPr><w:t xml:space=\"preserve\">{text}</w:t></w:r></w:p>")
    };
    let cell = |text: &str| format!("<w:tc><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:tc>");
    let code = [line("def f(a|b):"), line("    a = 1"), line("    b")].concat();
    let table = format!(
        "<w:tbl><w:tr>{}{}</w:tr><w:tr><w:tc>{code}</w:tc>{}</w:tr></w:tbl><w:p/>",
        cell("甲"),
        cell("乙"),
        cell("丙")
    );
    let said = of_word(&word_of(&table));
    let page = html::make(&said, "", &|_| None).unwrap();
    assert!(page.contains("<code>    a = 1</code><br>"), "{page}");
    assert!(page.contains("white-space:pre-wrap"));
    assert!(plain::make(&said).contains("def f(a|b):     a = 1     b\t丙"));
    let text = crate::markdown(said, "", &|_| None).unwrap().text;
    let back = html::make(&blocks(&text), "", &|_| None).unwrap();
    assert!(
        back.contains("<code>    a = 1</code><br>"),
        "{text}\n{back}"
    );
    // Empty lines within it are of it as well.
    let code = |text: &str| {
        let info = String::new();
        let text = text.into();
        Block::new(Kind::Code { info, text })
    };
    let runs = blocks::one(&[code("a\n\n  b\n"), code("")]);
    assert_eq!(plain::words(&runs), "a\n\n  b");
}

#[test]
fn tasks_with_numbers_keep_them() {
    let mut said = blocks("3. 甲\n4. 乙\n\n- [x] 丙\n");
    let Kind::List(tasks) = &mut said[0].kind else {
        panic!()
    };
    tasks.items[0].checked = Some(true);
    tasks.items[1].checked = Some(false);
    assert_eq!(plain::make(&said), "3. [x] 甲\n4. [ ] 乙\n\n[x] 丙\n");
    let page = html::make(&said, "", &|_| None).unwrap();
    assert!(page.contains("ul>li.task{list-style:none"));
    assert!(page.contains("<ol start=\"3\">"), "{page}");
}

#[test]
fn a_text_box_says_all_of_it() {
    let long = "一二三四五六七八九十".repeat(4);
    let shape = format!("<w:p><w:r><w:pict><v:textbox><w:txbxContent><w:p><w:r><w:t>{long}</w:t></w:r></w:p><w:p><w:r><w:t>尾</w:t></w:r></w:p></w:txbxContent></v:textbox></w:pict></w:r></w:p>");
    let said = plain::make(&of_word(&word_of(&shape)));
    assert_eq!(said, format!("文本框：{long} 尾\n"));
}

#[test]
fn a_list_that_shows_nothing_is_no_list() {
    let bytes = docx::make(&blocks("3. 甲\n4. 乙\n"), &red).unwrap();
    let pack = Pack::open(bytes.into()).unwrap();
    let name = "word/numbering.xml";
    let old = pack::text(&pack, &Parts::new(), name).unwrap();
    let said = |new: String| {
        let mut parts = Parts::new();
        parts.insert(name.into(), new.into_bytes().into());
        plain::make(&of_word(
            &Editor::open(pack.write(&parts).unwrap().into()).unwrap(),
        ))
    };
    assert_eq!(said(old.clone()), "3. 甲\n4. 乙\n");
    let none = old.replace("w:val=\"decimal\"", "w:val=\"none\"");
    assert_eq!(said(none), "甲\n\n乙\n");
    // Where the first number is not said, it is 0.
    let unsaid = old.replace("<w:start w:val=\"3\"/>", "");
    assert_ne!(unsaid, old);
    assert_eq!(said(unsaid), "0. 甲\n1. 乙\n");
}

/// Regression: what Windows says about a file is in the language it is in.
#[test]
fn why_a_file_cannot_be_had_is_in_the_language_in_use() {
    use std::io::{Error, ErrorKind};
    let said = |e: Error| {
        let both = [lang::Lang::Zh, lang::Lang::En];
        both.map(|lang| lang::with(lang, || reason(&e)))
    };
    let of = Error::from_raw_os_error;
    let gone = ["找不到这个位置", "This location can’t be found"];
    assert_eq!(said(of(2)), gone);
    assert_eq!(said(ErrorKind::NotFound.into()), gone);
    let taken = ["文件正被别的程序占用", "Another app is using the file"];
    assert_eq!(said(of(32)), taken);
    assert_eq!(said(of(1117)), ["错误 1117", "Error 1117"]);
    // What this program says itself.
    let own = lang::Text::new("和写的不一样", "It is not what was written");
    let own = said(Error::other(lang::Spoken::from(own)));
    assert_eq!(own, ["和写的不一样", "It is not what was written"]);
}
