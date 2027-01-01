//! Documents that are edited without a window, and written again.

use std::fs;
use std::rc::Rc;

use super::cut::{self, Pos};
use super::edit::{count, Editor, Heading, Line};
use super::model::{Block, Par};
use super::pack::{self, Pack, Parts};
use super::styles::Align;

const NAMES: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:mc=\"x\" mc:Ignorable=\"w14\"";
const PAGE: &str = "<w:sectPr w:rsidR=\"1\"><w:headerReference w:type=\"default\" r:id=\"rId9\"/><w:pgSz w:w=\"11906\" w:h=\"16838\"/></w:sectPr>";

/// A file with this in its body.
pub fn file(body: &str) -> Rc<[u8]> {
    let new: Rc<[u8]> = pack::new().into();
    let pack = Pack::open(new).unwrap();
    let text = format!(
        "<?xml version=\"1.0\"?>\r\n<w:document {NAMES}><w:body>{body}{PAGE}</w:body></w:document>"
    );
    let mut parts = Parts::new();
    parts.insert(pack.main.clone(), text.as_bytes().into());
    pack.write(&parts).unwrap().into()
}

fn open(body: &str) -> Editor {
    Editor::open(file(body)).unwrap()
}

/// The body as it would be written.
fn body(editor: &Editor) -> String {
    let bytes: Rc<[u8]> = editor.write().unwrap().into();
    let pack = Pack::open(bytes).unwrap();
    let text = pack::text(&pack, &Parts::new(), &pack.main).unwrap();
    let from = text.find("<w:body>").unwrap() + 8;
    text[from..text.rfind(PAGE).unwrap()].into()
}

fn part(editor: &Editor, name: &str) -> String {
    let pack = Pack::open(editor.write().unwrap().into()).unwrap();
    pack::text(&pack, &Parts::new(), name).unwrap_or_default()
}

fn p(text: &str) -> String {
    format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>")
}

fn at(editor: &mut Editor, path: &[usize], a: usize, b: usize) {
    editor.go(Pos::new(path, a), false);
    editor.go(Pos::new(path, b), true);
}

#[test]
fn word_count_follows_edits_and_undo_across_blocks() {
    let check = |editor: &Editor| {
        let expected = count(&editor.text());
        assert_eq!(editor.word_count(), expected);
        assert_eq!(editor.word_count(), expected);
    };
    let mut editor = open(&format!(
        "<w:p><w:r><w:t>hel</w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>lo</w:t></w:r></w:p>\
         {}<w:p/><w:sdt><w:sdtContent>{}</w:sdtContent></w:sdt><w:altChunk r:id='rId3'/>",
        p("world"),
        table(&[&["甲", "one two", ""]])
    ));
    check(&editor);
    assert_eq!(editor.word_count(), 5);
    at(&mut editor, &[3, 0, 0, 1, 0], 0, 3);
    editor.insert("三四五");
    check(&editor);
    assert_eq!(editor.word_count(), 7);

    at(&mut editor, &[0], 3, 3);
    editor.enter();
    check(&editor);
    editor.delete(false, false);
    check(&editor);
    editor.insert(" \t\u{a0}");
    check(&editor);
    editor.insert("甲");
    check(&editor);
    editor.insert("乙");
    check(&editor);
    while editor.back(false) {
        check(&editor);
    }
    while editor.back(true) {
        check(&editor);
    }
}

#[test]
fn only_the_paragraph_that_is_typed_in_changes() {
    let odd = "<w:p w:rsidR='00A1' ><w:pPr><w:jc w:val=\"center\"/></w:pPr><w:r w:rsidRPr=\"7\"><w:rPr><w:b/></w:rPr><w:t xml:space='preserve'>甲 </w:t></w:r><x:new a=\"1\"/></w:p>\r\n  ";
    let table = "<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"100\"/></w:tblGrid><w:tr><w:tc><w:p/></w:tc></w:tr></w:tbl>";
    let old = format!("{odd}{}{table}<w:altChunk r:id=\"rId3\"/>{odd}", p("乙"));
    let mut editor = open(&old);
    assert_eq!(body(&editor), old, "as it was");
    editor.go(Pos::new(&[1], 1), false);
    editor.insert("丙 & <丁>");
    // The space between tags goes with the paragraph after it.
    let new = old.replace(&format!("\r\n  {}", p("乙")), &p("乙丙 &amp; &lt;丁&gt;"));
    assert_eq!(body(&editor), new);
    assert!(editor.back(false) && !editor.back(false));
    assert_eq!((body(&editor), editor.revision()), (old, 0));
    assert!(editor.back(true));
    assert_eq!(body(&editor), new);
}

#[test]
fn other_parts_are_copied_byte_for_byte() {
    let bytes = file(&p("a"));
    let mut editor = Editor::open(bytes.clone()).unwrap();
    editor.insert("b");
    let new: Rc<[u8]> = editor.write().unwrap().into();
    let (old, new) = (Pack::open(bytes).unwrap(), Pack::open(new).unwrap());
    for name in ["word/styles.xml", "_rels/.rels", "[Content_Types].xml"] {
        let of = |pack| pack::bytes(pack, &Parts::new(), name).unwrap();
        assert_eq!(of(&old), of(&new), "{name}");
    }
}

#[test]
fn what_is_not_a_word_file_is_refused() {
    for no in [&b""[..], b"PK\x03\x04", b"\xD0\xCF\x11\xE0", b"text"] {
        assert!(Editor::open(no.into()).is_err());
    }
    let mut parts = Parts::new();
    let pack = Pack::open(pack::new().into()).unwrap();
    for no in [
        "",
        "<w:document>",
        "<a:document><a:body/></a:document>",
        "<w:document><w:body><w:p></w:body></w:document>",
    ] {
        parts.insert(pack.main.clone(), no.as_bytes().into());
        assert!(
            Editor::open(pack.write(&parts).unwrap().into()).is_err(),
            "{no}"
        );
    }
}

#[test]
fn typing_takes_the_look_of_what_is_before_it() {
    let bold = "<w:r><w:rPr><w:b/></w:rPr><w:t>粗</w:t></w:r>";
    let mut editor = open(&format!("<w:p>{bold}<w:r><w:t>细</w:t></w:r></w:p>"));
    editor.go(Pos::new(&[0], 1), false);
    editor.insert("一");
    editor.insert("二");
    let new = format!(
        "<w:p>{}<w:r><w:t>细</w:t></w:r></w:p>",
        bold.replace('粗', "粗一二")
    );
    assert_eq!(body(&editor), new);
    // Typed without a pause it is one step.
    editor.back(false);
    assert!(!body(&editor).contains('一'));
    // A look that is chosen first.
    editor.go(Pos::new(&[0], 2), false);
    editor.bold();
    editor.insert("三");
    let last = "<w:r><w:rPr><w:b/><w:bCs/></w:rPr><w:t>三</w:t></w:r></w:p>";
    assert!(body(&editor).ends_with(last), "{}", body(&editor));
}

#[test]
fn a_link_ends_where_it_ends() {
    let link = "<w:hyperlink r:id=\"rId5\"><w:r><w:t>链接</w:t></w:r></w:hyperlink>";
    let mut editor = open(&format!("<w:p>{link}</w:p>"));
    editor.go(Pos::new(&[0], 1), false);
    editor.insert("中");
    editor.go(Pos::new(&[0], 3), false);
    editor.insert("后");
    assert_eq!(
        body(&editor),
        "<w:p><w:hyperlink r:id=\"rId5\"><w:r><w:t>链中接</w:t></w:r></w:hyperlink><w:r><w:t>后</w:t></w:r></w:p>"
    );
}

#[test]
fn failed_relationship_edits_preserve_parts_selection_and_redo() {
    let name = "word/_rels/document.xml.rels";
    let pack = Pack::open(file(&p("old"))).unwrap();
    for bad in [&b"\x80"[..], b"<Relationships>", b"<Relationships/>garbage"] {
        let parts = Parts::from([(name.into(), bad.into())]);
        let mut editor = Editor::open(pack.write(&parts).unwrap().into()).unwrap();
        editor.insert("x");
        assert!(editor.back(false));
        for end in [0, 2] {
            at(&mut editor, &[0], 0, end);
            let selection = editor.selection();
            assert!(!editor.set_link("example.com"));
            assert!(!editor.picture(b"image", "png", (100, 100)));
            assert_eq!(editor.selection(), selection);
            assert_eq!(editor.revision(), 0);
            assert_eq!(body(&editor), p("old"));
            let written = Pack::open(editor.write().unwrap().into()).unwrap();
            assert_eq!(&*pack::bytes(&written, &Parts::new(), name).unwrap(), bad);
            assert!(!written.has("word/media/image1.png"));
        }
        assert!(editor.back(true));
        assert_eq!(editor.text(), "xold\n");
    }
}

#[test]
fn a_failed_automatic_list_keeps_the_typed_prefix() {
    let pack = Pack::open(file(&p(""))).unwrap();
    let parts = Parts::from([("word/numbering.xml".into(), (&b"\x80"[..]).into())]);
    let mut editor = Editor::open(pack.write(&parts).unwrap().into()).unwrap();
    editor.insert("-");
    let revision = editor.revision();
    assert!(!editor.begin_list());
    assert_eq!(editor.revision(), revision);
    assert_eq!(editor.text(), "-\n");
    assert!(!editor.in_list());
}

#[test]
fn links_are_made_changed_and_taken_away() {
    let mut editor = open(&p("去看看这里"));
    at(&mut editor, &[0], 3, 5);
    assert!(!editor.set_link("不是 地址"));
    assert!(editor.set_link("example.com/?a=1&b=2"));
    editor.go(Pos::new(&[0], 4), false);
    assert_eq!(
        editor.link().unwrap(),
        ((3, 5), "https://example.com/?a=1&b=2".into())
    );
    let rels = part(&editor, "word/_rels/document.xml.rels");
    assert!(
        rels.contains("Target=\"https://example.com/?a=1&amp;b=2\" TargetMode=\"External\""),
        "{rels}"
    );
    assert!(editor.set_link(""));
    assert_eq!(body(&editor), p("去看看这里"));
    editor.go(Pos::new(&[0], 0), false);
    assert!(editor.set_link("a@b.c"));
    assert!(editor
        .par(&[0])
        .unwrap()
        .text()
        .starts_with("mailto:a@b.c去"));
}

#[test]
fn enter_and_backspace() {
    let center = "<w:pPr><w:jc w:val=\"center\"/></w:pPr>";
    let old = format!("<w:p>{center}<w:r><w:t>一二</w:t></w:r></w:p>{}", p("三"));
    let mut editor = open(&old);
    editor.go(Pos::new(&[0], 1), false);
    editor.enter();
    assert_eq!(editor.caret, Pos::new(&[1], 0));
    let two = format!(
        "<w:p>{center}<w:r><w:t>一</w:t></w:r></w:p><w:p>{center}<w:r><w:t>二</w:t></w:r></w:p>"
    );
    assert_eq!(body(&editor), format!("{two}{}", p("三")));
    editor.delete(false, false);
    assert_eq!(body(&editor), old);
    editor.edge(true, false);
    editor.sideways(false, false, false);
    editor.delete(false, false);
    assert_eq!(editor.par(&[0]).unwrap().text(), "一二三");
    assert_eq!(editor.caret, Pos::new(&[0], 2));
}

#[test]
fn text_of_several_lines_makes_paragraphs() {
    let mut editor = open(&p("头尾"));
    editor.go(Pos::new(&[0], 1), false);
    editor.insert("一\r\n二\t三\n");
    assert_eq!(editor.text(), "头一\n二\t三\n尾\n");
    editor.back(false);
    assert_eq!(editor.text(), "头尾\n");
}

#[test]
fn halves_of_marks_stay_together() {
    let mark = |kind: &str| format!("<w:bookmark{kind} w:id=\"1\" w:name=\"b\"/>");
    let one = format!(
        "<w:p><w:r><w:t>一二</w:t></w:r>{}<w:r><w:t>三</w:t></w:r></w:p>",
        mark("Start")
    );
    let two = format!(
        "<w:p><w:r><w:t>四</w:t></w:r>{}<w:r><w:t>五六</w:t></w:r></w:p>",
        mark("End")
    );
    let old = format!("{one}{two}");
    let mut editor = open(&old);
    // Its beginning is taken out with the words, and its end is not.
    editor.go(Pos::new(&[0], 1), false);
    editor.go(Pos::new(&[0], 3), true);
    editor.delete(true, false);
    let new = body(&editor);
    assert!(
        new.contains(&mark("Start")) && new.contains(&mark("End")),
        "{new}"
    );
    editor.back(false);
    // Both.
    editor.go(Pos::new(&[0], 1), false);
    editor.go(Pos::new(&[1], 2), true);
    editor.delete(true, false);
    assert_eq!(body(&editor), p("一六"));
}

#[test]
fn a_field_goes_with_what_it_shows() {
    let char = |kind: &str| format!("<w:fldChar w:fldCharType=\"{kind}\"/>");
    let field = format!(
        "<w:r>{}</w:r><w:r><w:instrText> DATE </w:instrText></w:r><w:r>{}</w:r><w:r><w:t>今天</w:t></w:r><w:r>{}</w:r>",
        char("begin"), char("separate"), char("end")
    );
    let old = format!("<w:p><w:r><w:t>前</w:t></w:r>{field}<w:r><w:t>后</w:t></w:r></w:p>");
    let mut editor = open(&old);
    at(&mut editor, &[0], 1, 3);
    editor.delete(true, false);
    assert_eq!(body(&editor), p("前后"));
    editor.back(false);
    // Typed at its end is after it.
    editor.go(Pos::new(&[0], 3), false);
    editor.insert("！");
    let new = body(&editor);
    assert!(new.find("！") > new.find("\"end\""), "{new}");
    // One that goes over several paragraphs keeps its other half.
    let toc = format!(
        "<w:p><w:r>{}<w:instrText>TOC</w:instrText>{}</w:r><w:r><w:t>一章</w:t></w:r></w:p><w:p><w:r><w:t>二章</w:t></w:r><w:r>{}</w:r></w:p>{}",
        char("begin"), char("separate"), char("end"), p("后")
    );
    let mut editor = open(&toc);
    editor.go(Pos::new(&[1], 0), false);
    editor.go(Pos::new(&[2], 0), true);
    editor.delete(true, false);
    let new = body(&editor);
    assert!(
        new.contains("\"begin\"") && new.contains("\"end\""),
        "{new}"
    );
}

#[test]
fn a_section_keeps_its_page() {
    let section = "<w:sectPr><w:pgSz w:w=\"16838\" w:h=\"11906\"/></w:sectPr>";
    let old = format!(
        "{}<w:p><w:pPr>{section}</w:pPr><w:r><w:t>横</w:t></w:r></w:p>{}",
        p("一"),
        p("二")
    );
    let mut editor = open(&old);
    editor.go(Pos::new(&[1], 0), false);
    editor.delete(false, false);
    assert!(body(&editor).contains(section));
    editor.enter();
    let new = body(&editor);
    assert_eq!(new.matches(section).count(), 1);
    assert!(new.find(section) > new.find('一'), "{new}");
}

#[test]
fn deleted_text_that_is_tracked_is_kept() {
    let gone = "<w:del w:id=\"3\" w:author=\"甲\"><w:r><w:delText>旧</w:delText></w:r></w:del>";
    let old = format!("<w:p><w:r><w:t>一</w:t></w:r>{gone}<w:ins w:id=\"4\"><w:r><w:t>新</w:t></w:r></w:ins></w:p>");
    let mut editor = open(&old);
    assert_eq!(editor.text(), "一新\n");
    editor.edge(true, false);
    editor.insert("。");
    let new = body(&editor);
    assert!(
        new.contains(gone) && new.contains("<w:ins w:id=\"4\"><w:r><w:t>新</w:t></w:r></w:ins>"),
        "{new}"
    );
}

#[test]
fn a_content_control_stays_around_its_text() {
    let control = |text: &str| {
        format!("<w:sdt><w:sdtPr><w:alias w:val=\"名\"/></w:sdtPr><w:sdtContent><w:r><w:t>{text}</w:t></w:r></w:sdtContent></w:sdt>")
    };
    let mut editor = open(&format!(
        "<w:p>{}</w:p><w:sdt><w:sdtPr/><w:sdtContent>{}</w:sdtContent></w:sdt>",
        control("张三"),
        p("块")
    ));
    editor.go(Pos::new(&[0], 1), false);
    editor.insert("小");
    editor.go(Pos::new(&[1, 0], 1), false);
    editor.insert("儿");
    assert_eq!(
        body(&editor),
        format!(
            "<w:p>{}</w:p><w:sdt><w:sdtPr/><w:sdtContent>{}</w:sdtContent></w:sdt>",
            control("张小三"),
            p("块儿")
        )
    );
}

#[test]
fn the_look_of_a_part_of_a_run() {
    let mut editor = open(&p("一二三"));
    at(&mut editor, &[0], 1, 2);
    editor.bold();
    editor.size(32);
    editor.color(Some(0xC00000));
    let run = |look: &str, text: &str| format!("<w:r>{look}<w:t>{text}</w:t></w:r>");
    let look = "<w:rPr><w:b/><w:bCs/><w:color w:val=\"C00000\"/><w:sz w:val=\"32\"/><w:szCs w:val=\"32\"/></w:rPr>";
    assert_eq!(
        body(&editor),
        format!(
            "<w:p>{}{}{}</w:p>",
            run("", "一"),
            run(look, "二"),
            run("", "三")
        )
    );
    assert!(editor.here().look.bold);
    editor.bold();
    assert!(!editor.here().look.bold);
    editor.plain();
    assert_eq!(body(&editor), p("一二三"));
    editor.select_all();
    editor.font("微软雅黑");
    assert_eq!(editor.here().look.east, "微软雅黑");
    editor.font("Arial");
    let look = editor.here().look;
    assert_eq!((&*look.latin, &*look.east), ("Arial", "微软雅黑"));
}

#[test]
fn styles_show_and_are_added_when_they_lack() {
    let mut editor = open("<w:p><w:r><w:rPr><w:rFonts w:ascii=\"宋体\"/><w:i/><w:sz w:val=\"21\"/></w:rPr><w:t>题</w:t></w:r></w:p>");
    editor.heading(Heading::Level(1));
    let here = editor.here();
    assert_eq!(
        (
            &*here.style,
            here.look.size,
            here.look.bold,
            here.look.italic
        ),
        ("标题 1", 36, true, true)
    );
    editor.edge(true, false);
    editor.enter();
    assert_eq!(editor.here().style, "正文");
    // A file without that style.
    let bytes = file(&p("题"));
    let pack = Pack::open(bytes).unwrap();
    let mut parts = Parts::new();
    parts.insert("word/styles.xml".into(), b"<w:styles xmlns:w=\"x\"><w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"a\"><w:name w:val=\"Normal\"/></w:style></w:styles>"[..].into());
    let mut editor = Editor::open(pack.write(&parts).unwrap().into()).unwrap();
    editor.heading(Heading::Level(2));
    assert_eq!(
        (&*editor.here().style, editor.here().look.size),
        ("标题 2", 30)
    );
    assert!(part(&editor, "word/styles.xml").contains("<w:basedOn w:val=\"a\"/>"));
    editor.back(false);
    assert_eq!(editor.here().style, "正文");
    assert!(!part(&editor, "word/styles.xml").contains("heading 2"));
}

#[test]
fn compound_edits_keep_all_five_hundred_undo_steps() {
    for picture in [true, false] {
        let mut editor = open("<w:p/>");
        for _ in 0..498 {
            editor.line_break();
        }
        if picture {
            editor.line_break();
            assert!(!editor.picture(b"bad", "unknown", (1, 1)));
            assert_eq!(editor.revision(), 499);
            assert!(editor.picture(b"img", "png", (1, 1)));
            assert_eq!(editor.revision(), 500);
        } else {
            editor.enter();
            editor.insert("-");
            assert!(editor.begin_list());
            assert_eq!(editor.revision(), 502);
            assert!(editor.back(false));
            assert_eq!(editor.par(&[1]).unwrap().text(), "- ");
            assert!(editor.back(true));
        }
        for _ in 0..500 {
            assert!(editor.back(false));
        }
        assert!(!editor.back(false));
        assert_eq!(editor.revision(), if picture { 0 } else { 1 });
    }
}

#[test]
fn ordinary_list_changes_each_get_one_undo_step() {
    let mut editor = open(&p("item"));
    editor.set_list(Some(true));
    assert_eq!(editor.here().list, Some(true));
    editor.set_list(None);
    assert_eq!(editor.here().list, None);
    assert!(editor.back(false));
    assert_eq!(editor.here().list, Some(true));
    assert!(editor.back(false));
    assert_eq!(editor.revision(), 0);
    assert!(!editor.back(false));
}

#[test]
fn lists_begin_go_on_and_end() {
    let mut editor = open("<w:p/>");
    editor.insert("-");
    assert!(editor.begin_list());
    editor.insert("甲");
    editor.enter();
    editor.insert("乙");
    assert_eq!(editor.here().list, Some(true));
    editor.indent(true);
    assert_eq!(editor.here().set.list.unwrap().1, 1);
    let kinds = part(&editor, "word/numbering.xml");
    assert_eq!(kinds.matches("<w:num ").count(), 1);
    assert!(part(&editor, "[Content_Types].xml").contains("/word/numbering.xml"));
    editor.enter();
    editor.enter();
    assert_eq!(editor.here().list, None, "an empty item ends it");
    editor.insert("1.");
    assert!(editor.begin_list());
    assert_eq!(editor.here().list, Some(false));
    assert_eq!(editor.text(), "甲\n乙\n\n");
    let marks = super::styles::markers(editor.blocks(), editor.styles(), editor.lists());
    let of = |n: usize| (&*marks[&vec![n]].text, marks[&vec![n]].number);
    assert_eq!(
        [of(0), of(1), of(2)],
        [("•", None), ("◦", None), ("1.", Some(1))]
    );
    editor.back(false);
    assert_eq!(editor.text(), "甲\n乙\n1. \n");
}

fn table(rows: &[&[&str]]) -> String {
    let cell = |c: &&str| {
        let (props, text) = c.split_once('|').unwrap_or(("", c));
        format!("<w:tc><w:tcPr>{props}</w:tcPr>{}</w:tc>", p(text))
    };
    let row = |r: &&[&str]| format!("<w:tr>{}</w:tr>", r.iter().map(cell).collect::<String>());
    format!(
        "<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"1000\"/><w:gridCol w:w=\"2000\"/><w:gridCol w:w=\"3000\"/></w:tblGrid>{}</w:tbl>",
        rows.iter().map(row).collect::<String>()
    )
}

/// The words of the cells, `^` for one that is part of the cell above and `+` for each more column.
fn shape(editor: &Editor, block: usize) -> String {
    let Block::Table(table) = &*editor.blocks()[block] else {
        panic!("no table");
    };
    let grid = super::edit::grid(table);
    let rows = table.rows.iter().zip(grid).map(|(row, places)| {
        let cells = row.cells.iter().zip(places).map(|(cell, (_, n))| {
            let text = cell.blocks.iter().map(|b| match &**b {
                Block::Par(par) => par.text(),
                _ => String::new(),
            });
            let on = super::edit::merge(cell) == super::edit::Merge::On;
            let text: String = if on { "^".into() } else { text.collect() };
            text + &"+".repeat(n - 1)
        });
        cells.collect::<Vec<_>>().join(",")
    });
    rows.collect::<Vec<_>>().join("/")
}

#[test]
fn next_cell_selects_the_whole_cell_in_reading_order() {
    let inside = table(&[&["x", "yz"]]);
    let mixed = format!(
        "<w:sdt><w:sdtContent>{}</w:sdtContent></w:sdt>{inside}{}",
        p("甲"),
        p("乙丙")
    );
    let outer = table(&[&["a", "middle", "b"]]).replace(&p("middle"), &mixed);
    let mut editor = open(&(p("前") + &outer + &p("后")));
    // A selection across cells moves from its caret, even when it points back.
    editor.go(Pos::new(&[1, 0, 2, 0], 1), false);
    editor.go(Pos::new(&[1, 0, 0, 0], 0), true);
    editor.next_cell(true);
    assert_eq!(editor.anchor, Pos::new(&[1, 0, 1, 0, 0], 0));
    assert_eq!(editor.caret, Pos::new(&[1, 0, 1, 2], 2));
    assert_eq!(editor.selected_text(), "甲\nx\tyz\n乙丙");

    editor.go(Pos::new(&[1, 0, 1, 1, 0, 0, 0], 1), false);
    editor.next_cell(true);
    assert_eq!(editor.selected_text(), "yz");
    assert_eq!(editor.caret, Pos::new(&[1, 0, 1, 1, 0, 1, 0], 2));
    editor.next_cell(false);
    assert_eq!(editor.selected_text(), "x");
    assert_eq!(editor.revision(), 0);
}

#[test]
fn next_cell_crosses_rows_by_cell_and_stops_at_the_first() {
    let mut editor = open(&table(&[
        &["a", "<w:gridSpan w:val=\"2\"/>|bc"],
        &["d", "e", "f"],
    ]));
    editor.go(Pos::new(&[0, 1, 0, 0], 0), false);
    editor.next_cell(false);
    assert_eq!(editor.selected_text(), "bc");
    editor.next_cell(true);
    assert_eq!(editor.selected_text(), "d");
    editor.next_cell(false);
    editor.next_cell(false);
    assert_eq!(editor.selected_text(), "a");
    editor.next_cell(false);
    assert_eq!(editor.anchor, Pos::new(&[0, 0, 0, 0], 0));
    assert_eq!(editor.caret, Pos::new(&[0, 0, 0, 0], 1));
}

#[test]
fn rows_and_columns() {
    let span = "<w:gridSpan w:val=\"2\"/>|";
    let (begin, on) = ("<w:vMerge w:val=\"restart\"/>|", "<w:vMerge/>|");
    let old = table(&[
        &["a", &format!("{span}b")],
        &[&format!("{begin}c"), "d", "e"],
        &[on, "f", "g"],
    ]) + &p("后");
    let mut editor = open(&old);
    assert_eq!(shape(&editor, 0), "a,b+/c,d,e/^,f,g");
    editor.go(Pos::new(&[0, 1, 1, 0], 0), false);
    editor.add_line(Line::Below);
    assert_eq!(shape(&editor, 0), "a,b+/c,d,e/^,,/^,f,g");
    editor.back(false);
    editor.add_line(Line::Right);
    assert_eq!(shape(&editor, 0), "a,b++/c,d,,e/^,f,,g");
    let new = body(&editor);
    let widths: i32 = new
        .split("<w:gridCol w:w=\"")
        .skip(1)
        .map(|w| w.split('"').next().unwrap().parse::<i32>().unwrap())
        .sum();
    assert!(
        (5990..=6000).contains(&widths),
        "as wide as before: {widths}"
    );
    editor.back(false);
    editor.remove_line(false);
    assert_eq!(shape(&editor, 0), "a,b/c,e/^,g");
    editor.back(false);
    // The row in which cells that are one begin.
    editor.remove_line(true);
    assert_eq!(shape(&editor, 0), "a,b+/c,f,g");
    editor.back(false);
    assert_eq!(body(&editor), old);
    // Tab crosses the row boundary and skips the continuation of the vertical merge.
    editor.go(Pos::new(&[0, 1, 2, 0], 1), false);
    editor.next_cell(true);
    assert_eq!(editor.anchor, Pos::new(&[0, 2, 1, 0], 0));
    assert_eq!(editor.caret, Pos::new(&[0, 2, 1, 0], 1));
    assert_eq!(editor.selected_text(), "f");
    // Tab in the last cell.
    editor.go(Pos::new(&[0, 2, 2, 0], 0), false);
    editor.next_cell(true);
    assert_eq!(shape(&editor, 0), "a,b+/c,d,e/^,f,g/,,");
    assert_eq!(editor.caret, Pos::new(&[0, 3, 0, 0], 0));
    assert!(!editor.selected());
    editor.next_cell(false);
    assert_eq!(editor.caret.path, [0, 2, 2, 0]);
    assert_eq!(editor.selected_text(), "g");
    editor.remove_table();
    assert_eq!(body(&editor), p("后"));
}

#[test]
fn replacing_in_a_nested_cell_keeps_its_look_and_closes_the_outer_cell() {
    let inner = table(&[
        &[
            "<w:gridSpan w:val=\"2\"/>|甲",
            "<w:vMerge w:val=\"restart\"/>|乙",
        ],
        &["<w:gridSpan w:val=\"2\"/>|丙", "<w:vMerge/>|Open"],
    ]);
    let rich = "<w:p><w:r><w:rPr><w:b/><w:vanish/></w:rPr><w:t>Op</w:t></w:r><w:r><w:t>en</w:t></w:r></w:p>";
    let inner = inner.replace(&p("Open"), rich);
    let old = format!(
        "<w:tbl><w:tblPr/><w:tblGrid/><w:tr><w:tc>{}{inner}</w:tc></w:tr></w:tbl><w:p/>",
        p("前")
    );
    let mut editor = open(&old);
    assert!(editor.par(&[0, 0, 0, 2]).is_none());
    assert_eq!(editor.replace_all("open", "完成"), 1);
    assert_eq!(editor.caret, Pos::new(&[0, 0, 0, 1, 1, 1, 0], 2));
    assert_eq!(editor.par(&[0, 0, 0, 2]).unwrap().len(), 0);
    let new = old
        .replace("Op</w:t></w:r><w:r><w:t>en", "完成")
        .replace("</w:tbl></w:tc>", "</w:tbl><w:p></w:p></w:tc>");
    assert_eq!(body(&editor), new);
    assert!(editor.back(false));
    assert_eq!(body(&editor), old);
    assert!(editor.back(true));
    assert_eq!(body(&editor), new);
}

#[test]
fn removing_between_paragraphs_in_one_cell_and_across_cells() {
    let old = table(&[&["甲乙", "丙丁", "戊己"]]).replace(&p("甲乙"), &(p("甲乙") + &p("一二")));
    let mut editor = open(&(old + &p("后")));
    editor.go(Pos::new(&[0, 0, 0, 1], 1), false);
    editor.go(Pos::new(&[0, 0, 0, 0], 1), true);
    editor.delete(true, false);
    assert_eq!(editor.text(), "甲二\n丙丁\n戊己\n后\n");
    editor.go(Pos::new(&[0, 0, 2, 0], 1), true);
    editor.delete(true, false);
    assert_eq!(editor.text(), "甲\n\n己\n后\n");
}

#[test]
fn removing_in_a_missing_cell_leaves_the_table_source_intact() {
    let editor = open(&table(&[&["甲"]]));
    let mut blocks = editor.blocks().as_ref().clone();
    for path in [[0, 1, 0, 0], [0, 0, 1, 0]] {
        let mut gone = Vec::new();
        cut::remove(&mut blocks, (&path, 0), (&path, 1), &mut gone);
        assert!(gone.is_empty());
        assert_eq!(&blocks, editor.blocks().as_ref());
    }
}

#[test]
fn a_new_table_and_what_is_deleted_around_it() {
    let mut editor = open(&(p("前") + &p("后")));
    editor.go(Pos::new(&[0], 1), false);
    editor.insert_table(2, 2, 8000);
    editor.insert("甲");
    editor.next_cell(true);
    editor.insert("乙");
    assert_eq!(shape(&editor, 1), "甲,乙/,");
    // One key does not take a table away.
    let before = body(&editor);
    editor.go(Pos::new(&[2], 0), false);
    editor.delete(false, false);
    assert!(body(&editor).contains("<w:tbl>"));
    // In the middle of cells their words go and the cells stay.
    editor.go(Pos::new(&[0], 0), false);
    editor.go(Pos::new(&[1, 0, 0, 0], 1), true);
    editor.delete(true, false);
    assert_eq!(shape(&editor, 1), ",乙/,");
    editor.back(false);
    assert!(body(&editor).contains("<w:t>甲</w:t>"), "{before}");
    editor.select_all();
    editor.delete(true, false);
    assert!(!body(&editor).contains("<w:tbl>"));
    assert_eq!(editor.text(), "\n");
}

#[test]
fn copying_keeps_looks_and_tables() {
    let bold = "<w:p><w:r><w:rPr><w:b/></w:rPr><w:t>粗的</w:t></w:r></w:p>";
    let mut editor = open(&format!("{bold}{}{}", table(&[&["a", "b", "c"]]), p("尾")));
    at(&mut editor, &[0], 0, 1);
    let one = editor.copy().unwrap();
    editor.edge(true, false);
    editor.paste(&one);
    assert!(body(&editor).ends_with(
        "<w:p><w:r><w:t>尾</w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>粗</w:t></w:r></w:p>"
    ));
    editor.back(false);
    editor.select_all();
    let all = editor.copy().unwrap();
    assert_eq!(all.text, "粗的\na\tb\tc\n尾");
    editor.edge(true, false);
    editor.paste(&all);
    assert_eq!(editor.text(), "粗的\na\nb\nc\n尾粗的\na\nb\nc\n尾\n");
    assert_eq!(editor.caret, Pos::new(&[4], 1));
    // In another document only the words.
    let mut other = open(&p(""));
    other.paste(&all);
    assert_eq!(other.text(), "粗的\na\tb\tc\n尾\n");
}

#[test]
fn finding_and_replacing() {
    let split =
        "<w:p><w:r><w:rPr><w:b/></w:rPr><w:t>合</w:t></w:r><w:r><w:t>同 Hello</w:t></w:r></w:p>";
    let mut editor = open(&format!("{split}{}", table(&[&["合同", "x", "合同合同"]])));
    assert_eq!(editor.find("合同", true), Some((1, 4)));
    assert_eq!(editor.find("合同", true), Some((2, 4)));
    assert_eq!(editor.find("合同", false), Some((1, 4)));
    assert_eq!(editor.find("hELLO", true), Some((1, 1)));
    assert_eq!(editor.find("没有", true), None);
    editor.edge(false, false);
    assert!(!editor.replace("合同", "协议"));
    assert!(editor.replace("合同", "协议"));
    assert_eq!(editor.replace_all("合同", "合同书"), 3);
    assert_eq!(editor.text(), "协议 Hello\n合同书\nx\n合同书合同书\n");
    assert!(body(&editor).contains("<w:rPr><w:b/></w:rPr><w:t>协议</w:t>"));
    editor.back(false);
    editor.back(false);
    assert_eq!(editor.find_all("合同").len(), 4);
}

#[test]
fn pictures_go_into_the_file() {
    let mut editor = open(&p("图"));
    editor.edge(true, false);
    assert!(editor.picture(b"\x89PNG", "png", (914400, 457200)));
    let picture = editor.picture_at(&Pos::new(&[0], 1)).unwrap();
    assert_eq!(editor.media_reader()(&picture.rel).unwrap(), b"\x89PNG");
    let (name, bytes) = editor.media(&picture.rel).unwrap();
    assert_eq!(
        (&*name, &bytes[..]),
        ("word/media/image1.png", &b"\x89PNG"[..])
    );
    editor.resize(&Pos::new(&[0], 1), (100, 50));
    let again = Editor::open(editor.write().unwrap().into()).unwrap();
    let found = again.picture_at(&Pos::new(&[0], 1)).unwrap();
    assert_eq!(found.size, (100, 50));
    assert_eq!(&again.media(&found.rel).unwrap().1[..], b"\x89PNG");
    assert!(part(&editor, "[Content_Types].xml").contains("Extension=\"png\""));
    editor.back(false);
    editor.back(false);
    assert_eq!(body(&editor), p("图"));
}

#[test]
fn words_are_counted_as_word_does() {
    assert_eq!(count("你好，world and 2026 年"), 7);
}

/// Any edits: what is written is read as what was there, and undo leads back.
#[test]
fn any_edits_can_be_written_and_undone() {
    let seed = std::env::var("FT_SEED").ok().and_then(|s| s.parse().ok());
    let rounds = std::env::var("FT_ROUNDS").ok().and_then(|s| s.parse().ok());
    let mut state: u64 = seed.unwrap_or(11);
    let mut random = |n: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % n.max(1) as u64) as usize
    };
    let char = |kind: &str| format!("<w:r><w:fldChar w:fldCharType=\"{kind}\"/></w:r>");
    let mixed = format!(
        "<w:p><w:bookmarkStart w:id=\"1\"/><w:r><w:t>书签</w:t></w:r>{}{}<w:r><w:t>域的内容</w:t></w:r></w:p><w:p><w:r><w:t>里</w:t></w:r>{}<w:bookmarkEnd w:id=\"1\"/><w:hyperlink w:anchor=\"b\"><w:r><w:t>链接文字</w:t></w:r></w:hyperlink></w:p>",
        char("begin"), char("separate"), char("end")
    );
    let held = format!(
        "<w:sdt><w:sdtPr/><w:sdtContent>{}{}</w:sdtContent></w:sdt>",
        p("控件一"),
        p("控件二")
    );
    let old = format!(
        "{mixed}{}{held}{}",
        table(&[&["a", "b", "c"], &["d", "e", "f"]]),
        p("结束")
    );
    let bytes = file(&old);
    for round in 0..rounds.unwrap_or(150) {
        let mut editor = Editor::open(bytes.clone()).unwrap();
        let mut steps = Vec::new();
        for _ in 0..12 {
            let paths = cut::paths(editor.blocks());
            for extend in [false, random(2) == 0] {
                let path = &paths[random(paths.len())];
                let len = editor.par(path).map_or(0, Par::len);
                editor.go(Pos::new(path, random(len + 1)), extend);
            }
            let what = random(20);
            steps.push((what, editor.anchor.clone(), editor.caret.clone()));
            match what {
                0 | 1 => editor.insert("新"),
                2 => editor.insert("两\n行"),
                3 | 4 => editor.delete(true, false),
                5 => editor.delete(false, true),
                6 => editor.enter(),
                7 => editor.bold(),
                8 => editor.align(Align::Center),
                9 => editor.set_list(Some(random(2) == 0)),
                10 => {
                    editor.add_line([Line::Above, Line::Below, Line::Left, Line::Right][random(4)])
                }
                11 => editor.remove_line(random(2) == 0),
                12 => editor.insert_table(2, 2, 5000),
                13 => {
                    if let Some(clip) = editor.copy() {
                        let path = &paths[random(paths.len())];
                        editor.go(Pos::new(path, 0), false);
                        editor.paste(&clip);
                    }
                }
                14 => editor.heading(Heading::Level(1)),
                15 => {
                    editor.back(false);
                }
                16 => editor.indent(true),
                17 => {
                    editor.replace_all("文", "闻闻");
                }
                18 => editor.next_cell(true),
                _ => editor.page_break(),
            }
            let there = editor.par(&editor.caret.path).map(Par::len);
            let ok = there.is_some_and(|len| editor.caret.at <= len);
            assert!(ok, "round {round}: the caret is nowhere after {steps:?}");
        }
        let new = body(&editor);
        let again = open(&new);
        assert_eq!(again.text(), editor.text(), "round {round}: {steps:?}");
        for (one, two) in [("\"begin\"", "\"end\""), ("bookmarkStart", "bookmarkEnd")] {
            assert_eq!(
                new.matches(one).count(),
                new.matches(two).count(),
                "round {round}: {steps:?}\n{new}"
            );
        }
        while editor.back(false) {}
        assert_eq!(body(&editor), old, "round {round}: {steps:?}");
    }
}

/// Real files, when there is a folder of them: `FT_DOCX=<folder>`.
#[test]
fn real_files_are_written_as_they_were() {
    let Ok(folder) = std::env::var("FT_DOCX") else {
        return;
    };
    let mut seen = 0;
    for entry in fs::read_dir(folder).unwrap().flatten() {
        if entry.path().extension().is_none_or(|e| e != "docx") {
            continue;
        }
        let name = entry.file_name();
        let bytes: Rc<[u8]> = fs::read(entry.path()).unwrap().into();
        let mut editor = match Editor::open(bytes.clone()) {
            Ok(editor) => editor,
            Err(why) => {
                println!("{name:?}: {why}");
                continue;
            }
        };
        let part = |bytes: Rc<[u8]>| {
            let pack = Pack::open(bytes).unwrap();
            pack::text(&pack, &Parts::new(), &pack.main).unwrap()
        };
        let old = part(bytes);
        assert_eq!(part(editor.write().unwrap().into()), old, "{name:?}");
        // Every paragraph written anew says the same.
        let text = editor.text();
        for path in cut::paths(editor.blocks()) {
            let len = editor.par(&path).unwrap().len();
            editor.go(Pos::new(&path, len), false);
            editor.insert("改");
            editor.delete(false, false);
        }
        assert_eq!(editor.text(), text, "{name:?}");
        let new = part(editor.write().unwrap().into());
        for tag in [
            "<w:tab/>",
            "<w:br",
            "<w:drawing",
            "<w:tbl>",
            "<w:sectPr",
            "<w:bookmarkStart",
            "<w:fldChar",
            "<w:footnoteReference",
            "<w:ins ",
            "<w:del ",
            "<w:commentRangeStart",
            "<w:commentReference",
            "<w:hyperlink",
            "<w:sdt>",
            "<m:oMath>",
            "<w:instrText",
        ] {
            assert_eq!(
                new.matches(tag).count(),
                old.matches(tag).count(),
                "{name:?} {tag}"
            );
        }
        seen += 1;
    }
    println!("{seen} files");
}

#[test]
fn a_bullet_of_a_font_of_symbols_is_drawn_with_another() {
    let kinds = "<w:numbering><w:abstractNum w:abstractNumId=\"0\"><w:lvl w:ilvl=\"0\"><w:numFmt w:val=\"bullet\"/>\
        <w:lvlText w:val=\"\u{F0B7}\"/><w:rPr><w:rFonts w:ascii=\"Symbol\"/><w:b/></w:rPr></w:lvl></w:abstractNum>\
        <w:num w:numId=\"1\"><w:abstractNumId w:val=\"0\"/></w:num></w:numbering>";
    let lists = super::styles::Lists::read(Some(kinds));
    let look = &lists.level((1, 0)).unwrap().look;
    assert!(look.find("w:rFonts").is_none() && look.find("w:b").is_some());
}

fn run(text: &str) -> String {
    format!("<w:r><w:t>{text}</w:t></w:r>")
}

#[test]
fn rows_and_cells_in_a_content_control_can_be_edited() {
    let cell = |text: &str| format!("<w:tc>{}</w:tc>", p(text));
    let held = |inside: &str| {
        format!("<w:sdt><w:sdtPr><w:id w:val=\"7\"/></w:sdtPr><w:sdtContent>{inside}</w:sdtContent></w:sdt>")
    };
    let row = |inside: &str| format!("<w:tr>{inside}</w:tr>");
    let table = |rows: &str| {
        format!("<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"9\"/><w:gridCol w:w=\"9\"/></w:tblGrid>{rows}</w:tbl>{}", p("后"))
    };
    let first = row(&(cell("甲") + &held(&cell("乙"))));
    let second = held(&row(&(cell("丙") + &cell("丁"))));
    let old = table(&(first.clone() + &second));
    let mut editor = open(&old);
    assert_eq!(editor.text(), "甲\n乙\n丙\n丁\n后\n");
    editor.go(Pos::new(&[0, 1, 0, 0], 1), false);
    editor.insert("字");
    assert_eq!(body(&editor), old.replace('丙', "丙字"));
    editor.back(false);
    // The control stays, with nothing in it.
    editor.go(Pos::new(&[0, 1, 0, 0], 0), false);
    editor.remove_line(true);
    assert_eq!(body(&editor), table(&(first + &held(""))));
    editor.go(Pos::new(&[0, 0, 1, 0], 0), false);
    editor.remove_line(false);
    assert!(body(&editor).contains(&row(&(cell("甲") + &held("")))));
}

#[test]
fn a_control_with_nothing_to_see_stays() {
    let control = "<w:sdt><w:sdtPr><w:id w:val=\"7\"/></w:sdtPr><w:sdtContent><w:r><w:t/></w:r></w:sdtContent></w:sdt>";
    let mut editor = open(&format!("<w:p>{control}{}</w:p>", run("字")));
    editor.go(Pos::new(&[0], 1), false);
    editor.insert("后");
    assert_eq!(
        body(&editor),
        format!("<w:p>{control}{}</w:p>", run("字后"))
    );
}

#[test]
fn names_declared_on_a_run_still_mean_something() {
    let old = "<w:p><w:r xmlns:q=\"urn:q\"><w:t>字</w:t><q:x/></w:r></w:p>";
    let mut editor = open(old);
    assert_eq!(body(&editor), old);
    editor.go(Pos::new(&[0], 1), false);
    editor.insert("后");
    assert!(body(&editor).contains("<q:x xmlns:q=\"urn:q\"/>"));
}

#[test]
fn a_field_that_shows_nothing_yet_stays() {
    let char = |kind: &str| format!("<w:r><w:fldChar w:fldCharType=\"{kind}\"/></w:r>");
    let field = |shows: &str| {
        format!(
            "{}<w:r><w:instrText>PAGE</w:instrText></w:r>{}{shows}{}",
            char("begin"),
            char("separate"),
            char("end")
        )
    };
    let mut editor = open(&format!("<w:p>{}{}</w:p>", run("字"), field("")));
    editor.go(Pos::new(&[0], 0), false);
    editor.insert("前");
    assert!(body(&editor).contains("PAGE"));
    // One whose words are deleted goes with them.
    let mut editor = open(&format!("<w:p>{}{}</w:p>", run("字"), field(&run("3"))));
    at(&mut editor, &[0], 1, 2);
    editor.delete(true, false);
    assert_eq!(body(&editor), format!("<w:p>{}</w:p>", run("字")));
    // Also when what is deleted begins or ends beside it.
    let mark = "<w:bookmarkStart w:id=\"1\" w:name=\"a\"/>";
    for shows in [run("3"), format!("{mark}{}", run("3"))] {
        let other = shows.replace(&run("3"), "");
        for (from, to, left) in [(1, 3, "字"), (0, 2, "后")] {
            let text = format!("<w:p>{}{}{}</w:p>", run("字"), field(&shows), run("后"));
            let mut editor = open(&text);
            at(&mut editor, &[0], from, to);
            editor.delete(true, false);
            let new = body(&editor);
            assert!(!new.contains("PAGE") && !new.contains("fldChar"), "{new}");
            assert!(new.contains(&run(left)) && new.contains(&other), "{new}");
        }
    }
    // One that shows another one only.
    for (from, to, left) in [(1, 2, "字后"), (1, 3, "字"), (0, 2, "后")] {
        let text = run("字") + &field(&field(&run("3"))) + &run("后");
        let mut editor = open(&format!("<w:p>{text}</w:p>"));
        at(&mut editor, &[0], from, to);
        editor.delete(true, false);
        assert_eq!(body(&editor).replace("</w:t></w:r><w:r><w:t>", ""), p(left));
    }
    // One that showed nothing before stays, whatever goes beside it.
    let mut editor = open(&format!(
        "<w:p>{}{}{}</w:p>",
        run("字"),
        field(""),
        run("后")
    ));
    at(&mut editor, &[0], 1, 2);
    editor.delete(true, false);
    assert!(body(&editor).contains("PAGE"));
}

#[test]
fn halves_of_a_bookmark_keep_their_order() {
    let mark = |end: &str| format!("<w:bookmark{end} w:id=\"1\"/>");
    let old = format!(
        "<w:p>{}{}{}{}</w:p>",
        mark("Start"),
        run("甲"),
        mark("End"),
        run("乙")
    );
    let mut editor = open(&old);
    at(&mut editor, &[0], 0, 2);
    editor.delete(true, false);
    let new = format!("<w:p>{}{}</w:p>", mark("Start"), mark("End"));
    assert_eq!(body(&editor), new);
    // Both in what goes from the beginning of a cell to a later paragraph.
    let cell = format!(
        "<w:p>{}{}</w:p><w:p>{}{}{}</w:p>",
        mark("Start"),
        run("甲"),
        run("乙"),
        mark("End"),
        run("丙丁")
    );
    let table = format!("<w:tbl><w:tblPr/><w:tblGrid/><w:tr><w:tc>{cell}</w:tc></w:tr></w:tbl>");
    let mut editor = open(&(p("前") + &table + &p("后")));
    editor.go(Pos::new(&[0], 1), false);
    editor.go(Pos::new(&[1, 0, 0, 1], 2), true);
    editor.delete(true, false);
    let text = body(&editor);
    assert!(!text.contains("bookmark") && text.contains('丁'), "{text}");
}

#[test]
fn only_what_is_selected_of_a_table_is_copied() {
    let cells = ["甲乙", "丙丁", "戊己"].map(|t| format!("<w:tc>{}</w:tc>", p(t)));
    let table = format!(
        "<w:tbl><w:tblPr/><w:tblGrid/><w:tr>{}</w:tr></w:tbl>",
        cells.concat()
    );
    let mut editor = open(&(table + &p("后")));
    editor.go(Pos::new(&[0, 0, 0, 0], 1), false);
    editor.go(Pos::new(&[0, 0, 1, 0], 1), true);
    let clip = editor.copy().unwrap();
    assert_eq!(clip.text, "乙\t丙");
    editor.go(Pos::new(&[1], 1), false);
    editor.paste(&clip);
    assert_eq!(editor.text(), "甲乙\n丙丁\n戊己\n后\n乙\n丙\n\n\n");
}

#[test]
fn a_section_ends_where_it_did_after_a_heading() {
    let section = "<w:sectPr><w:pgSz w:w=\"9\" w:h=\"9\"/></w:sectPr>";
    let mut editor = open(&p("题"));
    editor.go(Pos::new(&[0], 1), false);
    editor.heading(Heading::Level(1));
    let old = body(&editor).replace("</w:pPr>", &format!("{section}</w:pPr>"));
    let bytes = file(&old);
    let pack = Pack::open(bytes).unwrap();
    let mut parts = Parts::new();
    parts.insert(
        "word/styles.xml".into(),
        part(&editor, "word/styles.xml").into_bytes().into(),
    );
    let mut editor = Editor::open(pack.write(&parts).unwrap().into()).unwrap();
    editor.go(Pos::new(&[0], 1), false);
    editor.enter();
    let text = body(&editor);
    assert_eq!(text.matches(section).count(), 1, "{text}");
    assert!(text.find(section) > text.find('题'), "{text}");
}

#[test]
fn a_key_that_does_nothing_keeps_redo() {
    let mut editor = open(&(p("一") + "<w:p/>"));
    editor.go(Pos::new(&[0], 1), false);
    editor.insert("二");
    editor.back(false);
    editor.go(Pos::new(&[1], 0), false);
    let before = editor.revision();
    editor.delete(true, false);
    assert_eq!(editor.revision(), before);
    assert!(editor.back(true));
    assert_eq!(editor.text(), "一二\n\n");
}

#[test]
fn a_copied_link_is_another_link() {
    let mut editor = open(&p("甲乙"));
    at(&mut editor, &[0], 0, 1);
    assert!(editor.set_link("https://a.example"));
    at(&mut editor, &[0], 0, 1);
    let clip = editor.copy().unwrap();
    editor.go(Pos::new(&[0], 2), false);
    editor.paste(&clip);
    editor.go(Pos::new(&[0], 3), false);
    assert_eq!(editor.link().unwrap().0, (2, 3));
    editor.go(Pos::new(&[0], 0), false);
    assert_eq!(editor.link().unwrap().0, (0, 1));
    // Put in after the link itself was undone, with another one in its place.
    editor.back(false);
    editor.back(false);
    assert!(editor.link().is_none());
    at(&mut editor, &[0], 1, 2);
    assert!(editor.set_link("https://b.example"));
    editor.go(Pos::new(&[0], 0), false);
    editor.paste(&clip);
    editor.go(Pos::new(&[0], 0), false);
    assert_eq!(editor.link().unwrap().1, "https://a.example");
    editor.go(Pos::new(&[0], 3), false);
    assert_eq!(editor.link().unwrap().1, "https://b.example");
}

#[test]
fn a_copied_picture_is_another_drawing() {
    let mut editor = open(&p("甲"));
    editor.go(Pos::new(&[0], 1), false);
    assert!(editor.picture(b"one", "png", (9, 9)));
    at(&mut editor, &[0], 1, 2);
    let clip = editor.copy().unwrap();
    editor.go(Pos::new(&[0], 2), false);
    editor.paste(&clip);
    let ids = |text: &str| -> Vec<String> {
        let all = text.split("<wp:docPr id=\"").skip(1);
        all.map(|t| t.split('"').next().unwrap().into()).collect()
    };
    assert_eq!(ids(&body(&editor)), ["1", "2"]);
    // The part of the picture went with the undo, and another took its name.
    while editor.back(false) {}
    editor.go(Pos::new(&[0], 0), false);
    assert!(editor.picture(b"two", "png", (9, 9)));
    editor.go(Pos::new(&[0], 2), false);
    editor.paste(&clip);
    let shown = |at| {
        let rel = editor.picture_at(&Pos::new(&[0], at)).unwrap().rel;
        editor.media(&rel).unwrap().1.to_vec()
    };
    assert_eq!((shown(0), shown(2)), (b"two".to_vec(), b"one".to_vec()));
}

#[test]
fn a_column_goes_from_rows_that_begin_later() {
    let cell = |text: &str| format!("<w:tc>{}</w:tc>", p(text));
    let old = format!(
        "<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"9\"/><w:gridCol w:w=\"9\"/></w:tblGrid><w:tr>{}{}</w:tr><w:tr><w:trPr><w:gridBefore w:val=\"1\"/><w:wBefore w:w=\"9\"/></w:trPr>{}</w:tr></w:tbl><w:p/>",
        cell("甲"),
        cell("乙"),
        cell("丙")
    );
    let mut editor = open(&old);
    editor.go(Pos::new(&[0, 0, 0, 0], 0), false);
    editor.remove_line(false);
    let text = body(&editor);
    assert!(!text.contains("Before") && text.contains('丙'), "{text}");
    editor.back(false);
    editor.go(Pos::new(&[0, 0, 0, 0], 0), false);
    editor.add_line(Line::Left);
    let text = body(&editor);
    assert!(text.contains("<w:gridBefore w:val=\"2\"/>"), "{text}");
    assert_eq!(text.matches("<w:tc>").count(), 4);
}

#[test]
fn a_picture_beside_what_is_found_is_not_replaced() {
    let mut editor = open(&p("abc"));
    editor.go(Pos::new(&[0], 3), false);
    assert!(editor.picture(b"one", "png", (9, 9)));
    at(&mut editor, &[0], 0, 4);
    assert!(!editor.replace("abc", "d"));
    assert!(editor.replace("abc", "d"));
    assert!(body(&editor).contains("<w:drawing>"));
}

#[test]
fn an_address_is_known_in_capitals_too() {
    let mut editor = open(&p("去看看"));
    at(&mut editor, &[0], 0, 3);
    assert!(editor.set_link("HTTPS://Example.com"));
    editor.go(Pos::new(&[0], 1), false);
    assert_eq!(editor.link().unwrap().1, "HTTPS://Example.com");
}

#[test]
fn links_go_from_a_selection_that_begins_before_them() {
    let blue = "<w:r><w:rPr><w:color w:val=\"FF0000\"/></w:rPr><w:t>先</w:t></w:r>";
    let old = format!("<w:p>{blue}{}</w:p>", run("看看这里"));
    let mut editor = open(&old);
    let revision = editor.revision();
    at(&mut editor, &[0], 0, 5);
    assert!(editor.set_link(""));
    assert_eq!(editor.revision(), revision);
    at(&mut editor, &[0], 3, 5);
    assert!(editor.set_link("a.example"));
    at(&mut editor, &[0], 0, 5);
    assert!(editor.set_link(""));
    // What was in no link keeps its colour.
    assert_eq!(body(&editor), old);
}

#[test]
fn drawings_get_numbers_that_are_free() {
    let mut editor = open(&p("图"));
    let png = b"none";
    for _ in 0..2 {
        assert!(editor.picture(png, "png", (9525, 9525)));
    }
    let high = body(&editor).replacen("docPr id=\"2\"", "docPr id=\"2147483647\"", 1);
    let mut editor = open(&high);
    assert!(editor.picture(png, "png", (9525, 9525)));
    assert!(editor.picture(png, "png", (9525, 9525)));
    let text = body(&editor);
    let mut ids: Vec<&str> = text
        .split("docPr id=\"")
        .skip(1)
        .map(|t| t.split('"').next().unwrap())
        .collect();
    ids.sort_unstable();
    assert_eq!(ids, ["1", "2", "2147483647", "3"]);
}

#[test]
fn a_new_row_puts_the_caret_where_it_is_seen() {
    let (begin, on) = ("<w:vMerge w:val=\"restart\"/>|", "<w:vMerge/>|");
    let mut editor = open(&table(&[&[&format!("{begin}a"), "b"], &[on, "c"]]));
    editor.go(Pos::new(&[0, 0, 0, 0], 0), false);
    editor.add_line(Line::Below);
    assert_eq!(shape(&editor, 0), "a,b/^,/^,c");
    assert_eq!(editor.caret.path, [0, 1, 1, 0]);
    // All of the new row is of the cells above.
    let mut editor = open(&table(&[&[&format!("{begin}a")], &[on]]));
    editor.go(Pos::new(&[0, 0, 0, 0], 0), false);
    editor.add_line(Line::Below);
    assert_eq!(shape(&editor, 0), "a/^/^");
    assert_eq!(editor.caret.path, [0, 0, 0, 0]);
}

#[test]
fn a_column_goes_with_the_only_cell_of_a_row() {
    let row = "<w:tr><w:trPr><w:gridAfter w:val=\"1\"/></w:trPr>";
    let whole = table(&[&["a", "b"], &["c"]]) + &p("后");
    let at = whole.rfind("<w:tr>").unwrap();
    let old = format!("{}{row}{}", &whole[..at], &whole[at + 6..]);
    let mut editor = open(&old);
    editor.go(Pos::new(&[0, 0, 0, 0], 0), false);
    editor.remove_line(false);
    assert_eq!(shape(&editor, 0), "b/");
    assert!(!body(&editor).contains("gridAfter"), "{}", body(&editor));
    editor.back(false);
    assert_eq!(body(&editor), old);
}

#[test]
fn halves_of_a_bookmark_stay_around_what_is_left_of_a_table() {
    let mark = |end: &str| format!("<w:bookmark{end} w:id=\"1\"/>");
    let (start, end) = (mark("Start"), mark("End"));
    // `a` is in a paragraph before its words, and `b` after them.
    let par =
        |a: &str, text: &str, b: &str| format!("<w:p>{a}<w:r><w:t>{text}</w:t></w:r>{b}</w:p>");
    let whole = |cells: [String; 4]| {
        let [a, b, c, d] = cells.map(|c| format!("<w:tc>{c}</w:tc>"));
        format!("<w:tbl><w:tr>{a}{b}</w:tr><w:tr>{c}{d}</w:tr></w:tbl>")
    };
    let order = |text: &str| {
        let of = |what: &str| text.find(what).unwrap_or_else(|| panic!("{what} {text}"));
        (of("bookmarkStart"), of("bookmarkEnd"))
    };
    let old = whole([par(&start, "甲", ""), par("", "乙", &end), p("丙"), p("丁")]) + &p("后");
    let mut editor = open(&old);
    editor.go(Pos::new(&[0, 1, 0, 0], 0), false);
    editor.remove_line(false);
    let text = body(&editor);
    let (a, b) = order(&text);
    assert!(a < text.find('乙').unwrap() && a < b, "{text}");
    assert!(b < text.find('丁').unwrap(), "{text}");
    editor.back(false);
    assert_eq!(body(&editor), old);
    // The end goes back to the words before.
    editor.go(Pos::new(&[0, 1, 1, 0], 0), false);
    editor.remove_line(false);
    let text = body(&editor);
    let (a, b) = order(&text);
    assert!(a < b && b < text.find('丙').unwrap(), "{text}");
    editor.back(false);
    // With the row both go.
    editor.go(Pos::new(&[0, 0, 1, 0], 0), false);
    editor.remove_line(true);
    assert!(!body(&editor).contains("bookmark"), "{}", body(&editor));
    // From before the table into it, and from it to what is after.
    for (old, one) in [
        (
            par(&start, "前", "") + &whole([p("甲"), par("", "乙", &end), p("丙"), p("丁")]),
            1,
        ),
        (
            whole([p("甲"), par(&start, "乙", ""), p("丙"), p("丁")]) + &par("", "后", &end),
            0,
        ),
    ] {
        for row in [true, false] {
            let mut editor = open(&old);
            editor.go(Pos::new(&[one, 0, 1, 0], 0), false);
            editor.remove_line(row);
            let (a, b) = order(&body(&editor));
            assert!(a < b, "{}", body(&editor));
        }
        let mut editor = open(&old);
        editor.go(Pos::new(&[one, 0, 1, 0], 0), false);
        editor.remove_table();
        let (a, b) = order(&body(&editor));
        assert!(a < b, "{}", body(&editor));
    }
}

#[test]
fn a_mark_follows_words_that_go_on_below() {
    let mark = |end: &str| format!("<w:bookmark{end} w:id=\"1\"/>");
    let merge = |val: &str| format!("<w:tcPr><w:vMerge{val}/></w:tcPr>");
    let old = format!(
        "<w:tbl><w:tr><w:tc>{}</w:tc><w:tc>{}<w:p>{}<w:r><w:t>甲</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>乙</w:t></w:r>{}</w:p></w:tc></w:tr><w:tr><w:tc>{}</w:tc><w:tc>{}<w:p/></w:tc><w:tc>{}</w:tc></w:tr></w:tbl><w:p/>",
        p("一"),
        merge(" w:val=\"restart\""),
        mark("Start"),
        mark("End"),
        p("二"),
        merge(""),
        p("丙")
    );
    let mut editor = open(&old);
    editor.go(Pos::new(&[0, 0, 0, 0], 0), false);
    editor.remove_line(true);
    let text = body(&editor);
    let of = |what: &str| text.find(what).unwrap();
    assert!(
        of("二") < of("bookmarkStart") && of("bookmarkStart") < of("甲"),
        "{text}"
    );
    assert!(
        of("甲") < of("bookmarkEnd") && of("bookmarkEnd") < of("丙"),
        "{text}"
    );
}

#[test]
fn halves_keep_their_order_when_words_go_past_others() {
    let char = |kind: &str| format!("<w:r><w:fldChar w:fldCharType=\"{kind}\"/></w:r>");
    let mark = |end: &str| format!("<w:bookmark{end} w:id=\"1\"/>");
    let merge = |val: &str| format!("<w:tcPr><w:vMerge{val}/></w:tcPr>");
    let par =
        |a: &str, text: &str, b: &str| format!("<w:p>{a}<w:r><w:t>{text}</w:t></w:r>{b}</w:p>");
    // The words of the cell on the right go below, past those on the left.
    let whole = |left: String, right: String, below: String| {
        format!(
            "<w:tbl><w:tr><w:tc>{left}</w:tc><w:tc>{}{right}</w:tc></w:tr><w:tr><w:tc>{below}</w:tc><w:tc>{}<w:p/></w:tc></w:tr></w:tbl>{}",
            merge(" w:val=\"restart\""),
            merge(""),
            p("后")
        )
    };
    let field = ["begin", "separate", "end"].map(char);
    for (start, end) in [
        (vec![mark("Start")], vec![mark("End")]),
        (field[..2].to_vec(), field[2..].to_vec()),
        (field[..1].to_vec(), field[1..].to_vec()),
    ] {
        let (first, last) = (start.concat(), end.concat());
        for old in [
            whole(par(&first, "甲", ""), p("乙"), par("", "丙", &last)),
            whole(p("甲"), par(&first, "乙", ""), par("", "丙", &last)),
            whole(par(&first, "甲", &last), p("乙"), p("丙")),
        ] {
            let mut editor = open(&old);
            editor.go(Pos::new(&[0, 0, 0, 0], 0), false);
            editor.remove_line(true);
            let text = body(&editor);
            let names = start.iter().chain(&end);
            let names = names.map(|x| x.trim_start_matches("<w:r>").trim_end_matches("</w:r>"));
            let found: Vec<_> = names.map(|n| (text.find(n), text.rfind(n))).collect();
            // Each is there once, or none of them.
            let gone = found.iter().all(|f| f.0.is_none());
            assert_eq!(gone, old.contains(&format!("甲</w:t></w:r>{last}")));
            assert!(found.iter().all(|f| f.0 == f.1), "{text}");
            assert!(gone || found.windows(2).all(|f| f[0] < f[1]), "{text}");
            editor.back(false);
            assert_eq!(body(&editor), old);
        }
    }
    // A field in a field: the inner one ends first.
    let [begin, separate, end] = field;
    let old = whole(
        p("甲"),
        par(&[&*begin, &begin, &separate].concat(), "乙", ""),
        par("", "丙", &[&*end, &separate, &end].concat()),
    );
    let kinds = |text: &str| -> Vec<String> {
        let all = text.split("fldCharType=\"").skip(1);
        all.map(|t| t.split('"').next().unwrap().into()).collect()
    };
    let mut editor = open(&old);
    editor.go(Pos::new(&[0, 0, 0, 0], 0), false);
    editor.remove_line(true);
    assert_eq!(kinds(&body(&editor)), kinds(&old));
}

#[test]
fn the_caret_is_not_in_a_cell_that_is_not_seen() {
    let (begin, on) = ("<w:vMerge w:val=\"restart\"/>|", "<w:vMerge/>|");
    let mut editor = open(&table(&[&["a", &format!("{begin}b")], &["c", on]]));
    editor.go(Pos::new(&[0, 1, 0, 0], 0), false);
    editor.remove_line(false);
    assert_eq!(shape(&editor, 0), "b/^");
    assert_eq!(editor.caret.path, [0, 0, 0, 0]);
}

#[test]
fn a_table_of_nothing_is_none() {
    let mut editor = open(&p("甲乙"));
    let old = body(&editor);
    at(&mut editor, &[0], 0, 1);
    editor.insert_table(0, 2, 5000);
    editor.insert_table(2, 0, 5000);
    assert_eq!(body(&editor), old);
    assert!(editor.selected());
}

#[test]
fn controls_in_controls_are_copied() {
    let control = |inside: &str| format!("<w:sdt><w:sdtContent>{inside}</w:sdtContent></w:sdt>");
    let inner = control(&format!("{}{}", p("乙"), p("丙")));
    // A table that a control begins with stays one.
    let cell = control(&control(&table(&[&["乙"]])));
    for (old, all, tables) in [
        (control(&(inner + &p("丁"))), "甲乙丙丁戊", 0),
        (cell, "甲乙戊", 2),
    ] {
        let mut editor = open(&format!("{}{old}{}", p("甲"), p("戊")));
        editor.select_all();
        let clip = editor.copy().unwrap();
        editor.go(Pos::new(&[2], 1), false);
        editor.paste(&clip);
        let text: String = editor.text().split_whitespace().collect();
        assert_eq!(text, all.repeat(2));
        let made = body(&editor);
        assert_eq!(made.matches("<w:tbl>").count(), tables, "{made}");
    }
}

#[test]
fn what_is_said_is_in_english_too() {
    use super::edit::style_name;
    use super::model::What;
    lang::with(lang::Lang::En, || {
        let names = [
            "Normal",
            "Title",
            "Subtitle",
            "List Paragraph",
            "No Spacing",
            "Quote",
            "Caption",
            "Body Text",
            "Header",
            "Footer",
            "Heading 2",
            "TOC 1",
        ];
        for name in names {
            assert_eq!(style_name(&name.to_lowercase()), name);
        }
        let long = "a:b".repeat(20);
        let editor = open(&format!(
            "<w:p><m:oMath><m:r><m:t>{long}</m:t></m:r></m:oMath></w:p>{}",
            p("x")
        ));
        assert_eq!(editor.here().style, "Normal");
        let par = editor.par(&[0]).unwrap();
        let shown = par.items.iter().find_map(|i| match &i.what {
            What::Object(object) => Some(object.short()),
            _ => None,
        });
        // The room is for the text, whatever the kind before it is called.
        let shown = shown.unwrap();
        assert!(shown.starts_with("Equation: a:ba:b") && shown.ends_with('…'));
        assert!(shown.chars().count() < 40, "{shown}");
        // The space after the kind takes no room either.
        for (long, end) in [(24, 'x'), (25, '…')] {
            let text = "x".repeat(long);
            let editor = open(&format!(
                "<w:p><m:oMath><m:r><m:t>{text}</m:t></m:r></m:oMath></w:p>"
            ));
            let par = editor.par(&[0]).unwrap();
            let shown = par.items.iter().find_map(|i| match &i.what {
                What::Object(object) => Some(object.short()),
                _ => None,
            });
            assert_eq!(shown.unwrap().chars().last(), Some(end));
        }
        // Regression: in a document that is open it stayed in the language that was in use when it was read.
        lang::with(lang::Lang::Zh, || {
            let shown = par.items.iter().find_map(|i| match &i.what {
                What::Object(object) => Some(object.short()),
                _ => None,
            });
            assert!(shown.unwrap().starts_with("公式：a:ba:b"));
        });
        for bytes in [&b"\xD0\xCF\x11\xE0"[..], b"x"] {
            let why = Editor::open(bytes.into()).err().unwrap();
            assert!(!lang::has_chinese(&why), "{why}");
            lang::with(lang::Lang::Zh, || assert!(lang::has_chinese(&why)));
        }
    });
}
