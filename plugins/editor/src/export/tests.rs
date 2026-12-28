use std::path::Path;

use gpui::{AppContext as _, TestAppContext};

use super::*;
use crate::pdf::tests::{says, HELLO};
use crate::pdf::{Area, Paper, Thing};
use crate::word::pack::{self, Now, Pack, Parts};
use crate::word::xml::escape;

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

fn made(next: Result<Next, String>) -> Made {
    match next.unwrap() {
        Next::Made(made) => made,
        Next::Lay(_) => panic!("it has to be laid out"),
    }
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
    let page = html::make(&blocks(SAMPLE), "a<b", &red);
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
    let page = html::make(&blocks(bad), "x", &|_| None);
    assert!(!page.contains("<script"), "{page}");
    assert!(!page.contains("href=\"javascript"), "{page}");
    assert!(!page.contains("<img"), "{page}");
    // No link within a link, and one end of a line for one.
    let page = html::make(
        &blocks("[![x](https://a.b/t.png)](https://c.d)\n"),
        "x",
        &|_| None,
    );
    assert!(page.contains("<a href=\"https://c.d\">[x]</a>"), "{page}");
    let page = html::make(&of_text("a\n  b"), "x", &|_| None);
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
fn plain_text_keeps_picture_words_without_taking_the_file() {
    let folder = std::env::temp_dir().join(format!("ft-editor-txt-{}", std::process::id()));
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("a.png"), png(4, 2)).unwrap();
    let source = "<!-- hidden -->\n\n![红](a.png) ![](a.png) ![缺](missing.png)";
    let export = |format| text(blocks(source), Some(&folder), format, Path::new("out"));
    let txt = export(Format::Text);
    let html = export(Format::Html);
    fs::remove_dir_all(folder).unwrap();

    assert!(matches!(&txt, Taken::Said { pictures, .. } if pictures.is_empty()));
    assert_eq!(made(txt.make()).bytes, "[红] [图片] [缺]\r\n".as_bytes());
    let page = String::from_utf8(made(html.make()).bytes).unwrap();
    assert!(page.contains("data:image/png;base64,"));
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

#[test]
fn lines_of_a_page_that_go_on() {
    let line = |text: &str, y: f64, wide: f64| Written {
        text: text.into(),
        area: Area::new(50., y, 50. + wide, y + 12.),
        size: 12.,
    };
    let pages = [
        vec![
            line("第一行一直写到边", 0., 400.),
            line("上，到这里", 16., 90.),
            line("another line that", 32., 395.),
        ],
        vec![line("goes on", 0., 60.), line("新的", 60., 40.)],
    ];
    let text = plain::make(&of_pages(&pages));
    let whole = "第一行一直写到边上，到这里\n\nanother line that goes on\n\n新的\n";
    assert_eq!(text, whole);
}

#[test]
fn a_scan_says_so_and_words_come_out() {
    assert!(read(&[vec![]], Format::Word).is_err());
    let paper = Paper::open(crate::pdf::tests::sample(&[HELLO, HELLO], 0)).unwrap();
    let words = Words::of(&paper);
    let text = made(Taken::Pages(words, Format::Text).make());
    let said = String::from_utf8(text.bytes).unwrap();
    let first = says(&paper, 0);
    let first = first.split_whitespace().next().unwrap();
    assert_eq!(
        said.matches(first).count(),
        2 * says(&paper, 0).matches(first).count()
    );
    assert!(text.lacks.is_some());
    let words = Words::of(&paper);
    let word = made(Taken::Pages(words, Format::Word).make());
    let editor = Editor::open(word.bytes.into()).unwrap();
    assert!(editor.text().contains(first));
}

#[test]
fn names_get_the_end_they_need() {
    let of = |name: &str, format| {
        let (path, other) = place(Path::new("C:/x").join(name), format);
        (
            path.file_name().unwrap().to_str().unwrap().to_owned(),
            other,
        )
    };
    assert_eq!(of("a.PDF", Format::Pdf), ("a.PDF".into(), false));
    assert_eq!(of("a", Format::Pdf), ("a.pdf".into(), true));
    assert_eq!(of("a.md", Format::Word), ("a.md.docx".into(), true));
    assert_eq!(of("a.htm", Format::Html), ("a.htm".into(), false));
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

#[gpui::test]
fn a_picture_that_cannot_be_read_is_told_of(cx: &mut TestAppContext) {
    let bytes = docx::make(&blocks("![](a.png) ![](a.png) ![](a.png)\n"), &red).unwrap();
    let pack = Pack::open(bytes.into()).unwrap();
    let mut parts = Parts::new();
    let names = (1..3).map(|n| format!("word/media/image{n}.png"));
    for name in names.filter(|n| pack.has(n)) {
        parts.insert(name, b"no picture".to_vec().into());
    }
    let bytes = pack.write(&parts).unwrap();
    let cx = cx.add_empty_window();
    let drawn = cx.update(|window, _| lay(bytes, window).unwrap());
    let lacks = made(drawn.make()).lacks.unwrap();
    assert!(lacks.starts_with("有 3 张图片读不出来"), "{lacks}");
}

/// The lowest that anything is, in points.
fn lowest(things: &[Thing]) -> f64 {
    let low = things.iter().map(|t| match t {
        Thing::Words { base, .. } => *base,
        Thing::Fill { area, .. } | Thing::Picture { area, .. } | Thing::Link { area, .. } => {
            area.y1
        }
    });
    low.fold(0., f64::max)
}

/// The words of each page.
fn said_on(drawn: &Drawn) -> Vec<String> {
    let of = |things: &Vec<Thing>| {
        let words = things.iter().filter_map(|t| match t {
            Thing::Words { letters, .. } => Some(letters.iter().map(|l| l.0)),
            _ => None,
        });
        words.flatten().collect()
    };
    drawn.pages.iter().map(of).collect()
}

fn on_pages(inside: &str, cx: &mut TestAppContext) -> Drawn {
    let editor = word_of(inside);
    let cx = cx.add_empty_window();
    cx.update(|window, _| print::pages(&editor, window))
}

/// Each address and the letters inside its rectangle on that page.
fn linked_text(drawn: &Drawn) -> Vec<(&str, String)> {
    let mut links = Vec::new();
    for page in &drawn.pages {
        for thing in page {
            let Thing::Link { area, to } = thing else {
                continue;
            };
            let mut text = String::new();
            for words in page {
                let Thing::Words { base, letters, .. } = words else {
                    continue;
                };
                // Allow for rounding when the right edge is computed from the width.
                let across = area.x0..area.x1 - 0.001;
                for &(ch, x) in letters {
                    if (area.y0..area.y1).contains(base) && across.contains(&x) {
                        text.push(ch);
                    }
                }
            }
            links.push((to.as_str(), text));
        }
    }
    links
}

#[gpui::test]
fn pdf_links_cover_only_their_runs(cx: &mut TestAppContext) {
    let body = r#"<w:p>
        <w:hyperlink w:anchor="here"><w:r><w:t>a</w:t></w:r></w:hyperlink>
        <w:hyperlink r:id="one"><w:r><w:t>b</w:t></w:r><w:r><w:t>cd</w:t></w:r></w:hyperlink>
        <w:hyperlink r:id="absent"><w:r><w:t>e</w:t></w:r></w:hyperlink>
        <w:hyperlink r:id="empty"><w:r><w:t>f</w:t></w:r></w:hyperlink>
        <w:hyperlink r:id="file"><w:r><w:t>g</w:t></w:r></w:hyperlink>
    </w:p><w:p>
        <w:pPr><w:pageBreakBefore/></w:pPr>
        <w:hyperlink r:id="two"><w:r><w:t>h</w:t></w:r></w:hyperlink>
        <w:hyperlink r:id="one"><w:r><w:t>i</w:t></w:r></w:hyperlink>
    </w:p>"#;
    let rels = r#"<Relationships>
        <Relationship Target="https://no-id" TargetMode="External"/>
        <Relationship Id="one" Target="HTTPS://a.b" TargetMode="External"/>
        <Relationship Id="one" Target="https://ignored" TargetMode="External"/>
        <Relationship Id="empty"/>
        <Relationship Id="empty" Target="https://ignored" TargetMode="External"/>
        <Relationship Id="file" Target="file:///a" TargetMode="External"/>
        <Relationship Id="two" Target="mailto:a@b" TargetMode="External"/>
    </Relationships>"#;
    let editor = word_with_rels(body, rels);
    let window = cx.add_empty_window();
    let drawn = window.update(|window, _| print::pages(&editor, window));
    assert_eq!(said_on(&drawn), ["abcdefg", "hi"]);
    assert_eq!(
        linked_text(&drawn),
        [
            ("HTTPS://a.b", "b".into()),
            ("HTTPS://a.b", "cd".into()),
            ("mailto:a@b", "h".into()),
            ("HTTPS://a.b", "i".into()),
        ]
    );
}

#[gpui::test]
fn pdf_links_follow_markdown_and_unsaved_word_edits(cx: &mut TestAppContext) {
    let path = Path::new("out.pdf");
    let source = blocks("[first](https://a.b) and [last](https://a.b)");
    let Next::Lay(bytes) = text(source, None, Format::Pdf, path).make().unwrap() else {
        panic!("expected a Word file for layout");
    };
    let window = cx.add_empty_window();
    let Taken::Drawn(drawn) = window.update(|w, _| lay(bytes.clone(), w).unwrap()) else {
        panic!("expected pages");
    };
    assert_eq!(
        linked_text(&drawn),
        [
            ("https://a.b", "first".into()),
            ("https://a.b", "last".into())
        ]
    );
    let mut editor = Editor::open(bytes.into()).unwrap();
    let mut pages = |editor: &Editor| window.update(|w, _| print::pages(editor, w));
    assert_eq!(linked_text(&pages(&editor)), linked_text(&drawn));
    assert!(editor.set_link("http://changed.test"));
    assert_eq!(
        linked_text(&pages(&editor)),
        [
            ("http://changed.test", "first".into()),
            ("https://a.b", "last".into())
        ]
    );
}

#[gpui::test]
fn pages_are_cut_between_lines(cx: &mut TestAppContext) {
    let all: String = (0..200).map(|n| par("", &format!("<{n}>"))).collect();
    let drawn = on_pages(&all, cx);
    assert!(drawn.pages.len() > 2, "{}", drawn.pages.len());
    let said = said_on(&drawn).concat();
    let want: String = (0..200).map(|n| format!("<{n}>")).collect();
    assert_eq!(said, want, "every line once and in its order");
    // A4 with an inch above and below.
    for things in &drawn.pages {
        for thing in things {
            if let Thing::Words { base, .. } = thing {
                assert!((72. ..842. - 72. + 1.).contains(base), "{base}");
            }
        }
    }
}

#[gpui::test]
fn pages_begin_where_the_document_says(cx: &mut TestAppContext) {
    let brk = "<w:p><w:r><w:t>b</w:t><w:br w:type=\"page\"/><w:t>c</w:t></w:r></w:p>";
    let alone = "<w:p><w:r><w:br w:type=\"page\"/></w:r></w:p>";
    let all = [
        par("", "a"),
        brk.into(),
        par("<w:pageBreakBefore/>", "d"),
        par("", "e"),
        alone.into(),
        par("", "f"),
    ];
    let drawn = on_pages(&all.concat(), cx);
    assert_eq!(said_on(&drawn), ["ab", "c", "de", "f"]);
}

#[gpui::test]
fn a_heading_goes_with_what_is_below_it(cx: &mut TestAppContext) {
    // Wherever the end of the page comes, a heading is not the last thing on it.
    for n in 20..60 {
        let mut all: String = (0..n).map(|_| par("", "x")).collect();
        all += &par("<w:pStyle w:val=\"Heading1\"/>", "H");
        all += &(0..9).map(|_| par("", "y")).collect::<String>();
        let drawn = on_pages(&all, cx);
        let pages = said_on(&drawn);
        assert_eq!(
            pages.concat(),
            format!("{}H{}", "x".repeat(n), "y".repeat(9))
        );
        for page in pages {
            assert!(!page.ends_with('H'), "{n}: {page}");
        }
    }
}

#[gpui::test]
fn all_that_is_to_stay_together_goes_to_the_next_page(cx: &mut TestAppContext) {
    let kept = |n: usize| par("<w:keepNext/>", &n.to_string());
    for before in 20..60 {
        let mut all: String = (0..before).map(|_| par("", "x")).collect();
        all += &(0..7).map(kept).collect::<String>();
        all += &(0..9).map(|_| par("", "y")).collect::<String>();
        let said = said_on(&on_pages(&all, cx));
        assert!(
            said.iter().any(|p| p.contains("0123456y")),
            "{before}: {said:?}"
        );
    }
    // More than a page of it is cut as anything else, and not after each paragraph.
    let all: String = (0..200).map(kept).collect();
    let first = said_on(&on_pages(&all, cx)).remove(0);
    // Also after something else, which is not left alone.
    let after = said_on(&on_pages(&(par("", "x") + &all + &par("", "y")), cx));
    assert!(after[0].len() + 3 > first.len(), "{after:?}");
    // It ends where a page does anyway.
    let brk = "<w:p><w:pPr><w:keepNext/></w:pPr><w:r><w:br w:type=\"page\"/></w:r></w:p>";
    let few: String = (0..7).map(kept).collect();
    let before = par("", "x").repeat(40);
    let said = said_on(&on_pages(&(before + &few + brk + &all), cx));
    assert!(
        said.iter()
            .any(|p| p == "0123456" || p.ends_with("x0123456")),
        "{said:?}"
    );
    let said = said_on(&on_pages(&all, cx));
    assert!(said.len() < 9, "{}", said.len());
    assert_eq!(
        said.concat(),
        (0..200).map(|n| n.to_string()).collect::<String>()
    );
}

/// A paragraph that ends a section with paper of this size, in twentieths of a point, and a left margin of an inch.
fn ends_section(text: &str, how: &str, (wide, high): (u32, u32)) -> String {
    let page = format!("<w:pgSz w:w=\"{wide}\" w:h=\"{high}\"/><w:pgMar w:top=\"720\" w:bottom=\"720\" w:left=\"1440\" w:right=\"1440\"/>");
    par(
        &format!("<w:sectPr><w:type w:val=\"{how}\"/>{page}</w:sectPr>"),
        text,
    )
}

#[gpui::test]
fn each_section_has_its_own_paper(cx: &mut TestAppContext) {
    let (tall, broad) = ((12000, 16000), (16000, 12000));
    let long = "字".repeat(120);
    let all = [
        ends_section(&long, "nextPage", tall),
        // The same size goes on on the page, and another one cannot.
        ends_section("b", "continuous", tall),
        ends_section(&long, "continuous", broad),
        (0..60).map(|_| par("", "x")).collect(),
        // Within what holds it, as a cover does.
        format!(
            "<w:sdt><w:sdtContent>{}</w:sdtContent></w:sdt>",
            ends_section("c", "nextPage", broad)
        ),
        par("", "d"),
    ];
    let drawn = on_pages(&all.concat(), cx);
    let sizes: Vec<_> = drawn
        .sizes
        .iter()
        .map(|s| (s.0.round() as u32, s.1.round() as u32))
        .collect();
    let n = sizes.len();
    assert!(n > 4, "{sizes:?}");
    assert_eq!(sizes[0], (600, 800));
    assert!(
        sizes[1..n - 1].iter().all(|s| *s == (800, 600)),
        "{sizes:?}"
    );
    // A4, as a new file has it.
    assert_eq!(sizes[n - 1], (595, 842));
    let said = said_on(&drawn);
    assert_eq!(said[0], format!("{long}b"));
    assert_eq!(said[1], long);
    assert!(
        said[n - 2].ends_with("xc") && said[n - 1] == "d",
        "{said:?}"
    );
    // Lines are as long as each paper has room, and nothing is off it.
    let right = |n: usize| {
        let edges = drawn.pages[n].iter().filter_map(|t| match t {
            Thing::Words { letters, .. } => Some(letters.last()?.1),
            _ => None,
        });
        edges.fold(0., f64::max)
    };
    assert!(
        right(0) < 600. - 72. && right(1) > 600. && right(1) < 800. - 72.,
        "{}, {}",
        right(0),
        right(1)
    );
    for (things, size) in drawn.pages.iter().zip(&drawn.sizes) {
        assert!(lowest(things) <= size.1 - 36. + 1., "{}", lowest(things));
    }
    // The file has them as well.
    let paper = Paper::open(drawn.write().unwrap().0).unwrap();
    let boxes = paper
        .leaves()
        .iter()
        .map(|l| (l.size.0.round() as u32, l.size.1.round() as u32));
    assert_eq!(boxes.collect::<Vec<_>>(), sizes);
}

#[gpui::test]
fn sections_begin_on_the_side_they_say(cx: &mut TestAppContext) {
    let section = |kind: &str| {
        format!("<w:p><w:pPr><w:sectPr><w:type w:val=\"{kind}\"/></w:sectPr></w:pPr><w:r><w:t>s</w:t></w:r></w:p>")
    };
    // Each says how it begins itself.
    let all = [
        section("nextPage"),
        section("oddPage"),
        section("oddPage"),
        section("evenPage"),
        par("", "e"),
    ];
    let drawn = on_pages(&all.concat(), cx);
    assert_eq!(said_on(&drawn), ["s", "", "s", "", "s", "s", "e"]);
    assert!(drawn.pages[1].is_empty() && drawn.pages[3].is_empty());
}

/// On paper of 600 by 600 pixels with these margins above and below, in twentieths of a point.
fn on_paper(inside: &str, (top, bottom): (u32, u32), cx: &mut TestAppContext) -> Drawn {
    let page = format!("<w:sectPr><w:pgSz w:w=\"9000\" w:h=\"9000\"/><w:pgMar w:top=\"{top}\" w:bottom=\"{bottom}\" w:left=\"900\" w:right=\"900\"/></w:sectPr>");
    let pack = Pack::open(word_of(inside).write().unwrap().into()).unwrap();
    let mut parts = Parts::new();
    let main = Now {
        pack: &pack,
        parts: &mut parts,
    };
    let main = main.text(&pack.main).unwrap();
    let (from, to) = (main.rfind("<w:sectPr"), main.rfind("</w:sectPr>"));
    let main = format!(
        "{}{page}{}",
        &main[..from.unwrap()],
        &main[to.unwrap() + 11..]
    );
    parts.insert(pack.main.clone(), main.into_bytes().into());
    let editor = Editor::open(pack.write(&parts).unwrap().into()).unwrap();
    let window = cx.add_empty_window();
    window.update(|window, _| print::pages(&editor, window))
}

#[gpui::test]
fn margins_are_kept_and_nothing_is_off_the_paper(cx: &mut TestAppContext) {
    // Little room, and none.
    for margins in [(7200, 450), (9000, 9000)] {
        let all: String = (0..9).map(|_| par("", "x")).collect();
        let drawn = on_paper(&all, margins, cx);
        assert_eq!(said_on(&drawn).concat(), "x".repeat(9));
        for things in &drawn.pages {
            assert!(lowest(things) <= drawn.sizes[0].1, "{}", lowest(things));
        }
    }
}

#[gpui::test]
fn no_page_comes_after_a_last_line_higher_than_one(cx: &mut TestAppContext) {
    let high = "<w:spacing w:before=\"0\" w:after=\"0\" w:line=\"2250\" w:lineRule=\"exact\"/>";
    let drawn = on_paper(&par(high, "x").repeat(3), (3600, 3900), cx);
    assert_eq!(said_on(&drawn), ["x", "x", "x"]);
}

/// A row of two cells with a colour, each with lines of one height, in twentieths of a point.
fn beside(cells: [(u32, usize); 2]) -> String {
    let cell = |(high, lines): (u32, usize)| {
        let par = format!("<w:p><w:pPr><w:spacing w:before=\"0\" w:after=\"0\" w:line=\"{high}\" w:lineRule=\"exact\"/></w:pPr><w:r><w:t>x</w:t></w:r></w:p>");
        format!("<w:tc><w:tcPr><w:tcW w:w=\"3000\" w:type=\"dxa\"/><w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"EEEEEE\"/></w:tcPr>{}</w:tc>", par.repeat(lines))
    };
    let cells = cells.map(cell).concat();
    format!("<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"3000\"/><w:gridCol w:w=\"3000\"/></w:tblGrid><w:tr>{cells}</w:tr></w:tbl><w:p/>")
}

#[gpui::test]
fn cells_beside_each_other_go_on_with_their_colour(cx: &mut TestAppContext) {
    // Lines of 40 and of 45 pixels, on pages with room for 100 and a little: two of each on a page.
    let drawn = on_paper(&beside([(600, 4), (675, 4)]), (3600, 3825), cx);
    let count = |page: &Vec<Thing>| {
        let words = |t: &&Thing| matches!(t, Thing::Words { .. });
        page.iter().filter(words).count()
    };
    let counts: Vec<_> = drawn.pages.iter().map(count).filter(|n| *n > 0).collect();
    assert_eq!(counts, [4, 4]);
    // Lines higher than a page: each has its own, and the colour ends where the margin begins.
    let drawn = on_paper(&beside([(2250, 3), (600, 1)]), (3600, 3900), cx);
    let counts: Vec<_> = drawn.pages.iter().map(count).collect();
    // The last has the empty paragraph after the table.
    assert_eq!(counts, [2, 1, 1, 0]);
    for things in &drawn.pages {
        let fills = things.iter().filter_map(|t| match t {
            Thing::Fill { area, .. } => Some(area.y1),
            _ => None,
        });
        // The last has the edge of the table as well.
        let low = fills.fold(0., f64::max);
        assert!(low <= 450. - 195. + 9., "{low}");
    }
    // Any heights: each line is there once, on the paper within its margins, and on the colour of its cell.
    for high in [310, 400, 555, 900] {
        let drawn = on_paper(&beside([(285, 60), (high, 30)]), (1500, 1500), cx);
        assert_eq!(said_on(&drawn).concat().len(), 90);
        assert!(drawn.pages.len() <= 5, "{high}: {}", drawn.pages.len());
        for things in &drawn.pages {
            assert!(lowest(things) <= 450. - 75. + 1., "{high}");
            for thing in things {
                let Thing::Words { base, letters, .. } = thing else {
                    continue;
                };
                let behind = |t: &Thing| {
                    matches!(t, Thing::Fill { area, .. } if area.height() > 9.
                        && (area.x0..area.x1).contains(&letters[0].1)
                        && (area.y0..=area.y1).contains(base))
                };
                assert!(things.iter().any(behind), "{high}: {base}");
            }
        }
    }
}

#[gpui::test]
fn a_document_as_a_pdf(cx: &mut TestAppContext) {
    let bytes = docx::make(&blocks(SAMPLE), &red).unwrap();
    let cx = cx.add_empty_window();
    let drawn = cx.update(|window, _| lay(bytes, window).unwrap());
    let made = made(drawn.make());
    let paper = Paper::open(made.bytes).unwrap();
    assert_eq!(paper.leaves().len(), 1);
    let said: String = says(&paper, 0).split_whitespace().collect();
    for part in ["标题one", "粗的", "里面二", "fna(){", "只有一格"] {
        assert!(said.contains(part), "{part}\n————\n{said}");
    }
}

#[gpui::test]
fn a_table_longer_than_a_page_and_an_empty_file(cx: &mut TestAppContext) {
    let rows: String = (0..120).map(|n| format!("| {n}; | b |\n")).collect();
    let bytes = docx::make(&blocks(&format!("| a | b |\n| - | - |\n{rows}")), &red).unwrap();
    let editor = Editor::open(bytes.into()).unwrap();
    let drawn = cx.add_empty_window();
    let drawn = drawn.update(|window, _| print::pages(&editor, window));
    assert!(drawn.pages.len() > 1);
    let said = said_on(&drawn).concat();
    let numbers: String = said
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == ';')
        .collect();
    assert_eq!(
        numbers,
        (0..120).map(|n| format!("{n};")).collect::<String>()
    );
    let none = on_pages("<w:p/>", cx);
    assert_eq!(none.pages.len(), 1);
    assert!(lacks(&none.write().unwrap().1).is_none());
}

#[test]
fn pictures_go_beside_and_nothing_is_left_when_it_fails() {
    let folder = std::env::temp_dir().join(format!("ft-editor-apart-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(folder.join("我的 (1).files")).unwrap();
    let to = folder.join("我的 (1).md");
    let text = "![红](a.png) ![还是](a.png) ![没有](b.png)\n";
    let done = made(said(blocks(text), &red, Format::Markdown, &to));
    let backups = folder.join("backups");
    write(&done, &to, None, &backups).unwrap();
    let text = fs::read_to_string(&to).unwrap();
    assert!(
        text.contains("[没有]") || text.contains("\\[没有"),
        "{text}"
    );
    // It leads to the picture, for this program as well.
    let md::Kind::Paragraph(runs) = &blocks(&text)[0].kind else {
        panic!("{text}")
    };
    let src = runs.iter().find_map(|r| match &r.what {
        crate::md::What::Image { src, .. } => Some(src.clone()),
        _ => None,
    });
    assert!(pictures::name(&folder, &src.unwrap()).is_some(), "{text}");
    assert!(folder.join("我的 (1).files-2/1.png").exists());
    assert!(!folder.join("我的 (1).files-2/2.png").exists());
    // Somebody else wrote there since it was chosen.
    let done = made(said(blocks("![红](a.png)\n"), &red, Format::Markdown, &to));
    assert!(write(&done, &to, None, &backups).is_err());
    assert_eq!(fs::read_to_string(&to).unwrap(), text);
    assert!(!folder.join("我的 (1).files-3").exists());
    // Somebody else made the folder since its name was chosen: what they put in stays.
    let theirs = folder.join(&done.beside.as_ref().unwrap().0);
    fs::create_dir(&theirs).unwrap();
    fs::write(theirs.join("1.png"), "theirs").unwrap();
    let there = crate::file::seen(&to);
    assert!(write(&done, &to, there, &backups).is_err());
    assert_eq!(fs::read_to_string(theirs.join("1.png")).unwrap(), "theirs");
    let _ = fs::remove_dir_all(&folder);
}

/// The first pages of a PDF as pictures beside it.
fn draw(bytes: &[u8], out: &Path, name: &str) {
    let pdf = hayro::hayro_syntax::Pdf::new(std::sync::Arc::new(bytes.to_vec())).unwrap();
    println!("{} pages, {} KB", pdf.pages().len(), bytes.len() >> 10);
    for (n, page) in pdf.pages().iter().take(5).enumerate() {
        let how = hayro::PixmapSettings {
            x_scale: 1.5,
            y_scale: 1.5,
            bg_color: hayro::vello_cpu::color::palette::css::WHITE,
        };
        let cache = hayro::RenderCache::new();
        let picture = hayro::render(page, &cache, &Default::default(), &Default::default(), &how);
        let png = picture.into_png().unwrap();
        fs::write(out.join(format!("{name}-{}.png", n + 1)), png).unwrap();
    }
}

/// With the fonts of this computer, which the other tests do not have.
#[test]
#[ignore = "exports the files in the folder FT_EXPORT to the folder out in it"]
fn files_named() {
    let folder = PathBuf::from(std::env::var_os("FT_EXPORT").expect("a folder"));
    let platform = gpui_platform_windows::WindowsPlatform::new(false).unwrap();
    let app = gpui::Application::with_platform(std::rc::Rc::new(platform));
    app.run(move |cx| {
        let options = gpui::WindowOptions {
            show: false,
            focus: false,
            ..Default::default()
        };
        let made = cx.open_window(options, move |window, cx| {
            let out = folder.join("out");
            fs::create_dir_all(&out).unwrap();
            for file in fs::read_dir(&folder).unwrap() {
                let path = file.unwrap().path();
                if path.is_dir() || path.extension().is_some_and(|e| e == "png") {
                    continue;
                }
                let kind = Kind::of(&path);
                for &format in Format::from(kind) {
                    let name = path.file_name().unwrap().to_str().unwrap();
                    let to = out.join(format!("{name}.{}", format.end()));
                    let bytes = fs::read(&path).unwrap();
                    let start = std::time::Instant::now();
                    let mut taken = match kind {
                        Kind::Word => {
                            word(&Editor::open(bytes.into()).unwrap(), format, &to, window)
                        }
                        Kind::Pdf => Taken::Pages(Words::of(&Paper::open(bytes).unwrap()), format),
                        kind => {
                            let all = String::from_utf8(bytes).unwrap();
                            let all = match kind {
                                Kind::Markdown => blocks(&all),
                                _ => of_text(&all),
                            };
                            text(all, Some(&folder), format, &to)
                        }
                    };
                    let mut held = start.elapsed();
                    let done = loop {
                        match taken.make() {
                            Ok(Next::Lay(bytes)) => {
                                let start = std::time::Instant::now();
                                taken = lay(bytes, window).unwrap();
                                held += start.elapsed();
                            }
                            Ok(Next::Made(made)) => break Ok(made),
                            Err(why) => break Err(why),
                        }
                    };
                    let whole = start.elapsed();
                    let done = done.and_then(|made| {
                        let (there, backups) = (crate::file::seen(&to), out.join("backups"));
                        write(&made, &to, there, &backups).map(|()| made.lacks)
                    });
                    if format == Format::Pdf && done.is_ok() {
                        draw(&fs::read(&to).unwrap(), &out, name);
                    }
                    println!("{name} {format:?}: {done:?}, window {held:?} of {whole:?}");
                }
            }
            cx.new(|_| gpui::Empty)
        });
        cx.spawn(async move |cx| {
            made.await.unwrap();
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
}
