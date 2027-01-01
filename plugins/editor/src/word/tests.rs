//! Documents that are edited and laid out.

use std::rc::Rc;

use super::cut::Pos;
use super::edit::Editor;
use super::model::Block;
use super::pack::{self, Pack, Parts};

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

fn p(text: &str) -> String {
    format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>")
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

#[gpui::test]
fn justified_lines_draw_each_moved_character_separately(cx: &mut gpui::TestAppContext) {
    let text = "甲乙".repeat(100);
    let editor = open(&format!(
        r#"<w:p><w:pPr><w:jc w:val="both"/></w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>"#
    ));
    let mut layout = super::layout::Layouter::default();
    layout.reset(1.);
    let sheet = cx
        .add_empty_window()
        .update(|window, _| layout.document(&editor, None, window));
    let lines = &sheet.pars[0].par.lines;
    assert!(lines.len() > 1);
    let (last, rest) = lines.split_last().unwrap();
    for line in rest {
        assert_eq!(line.pieces.len(), line.end - line.start);
        for (i, piece) in line.pieces.iter().enumerate() {
            assert_eq!(piece.x, line.xs[i]);
        }
    }
    assert_eq!(last.pieces.len(), 1);
    assert_eq!(
        last.pieces[0].line.text.chars().count(),
        last.end - last.start
    );
}

#[gpui::test]
fn nested_bottom_aligned_cells_move_the_hit_area_with_the_picture(cx: &mut gpui::TestAppContext) {
    let bottom = r#"<w:vAlign w:val="bottom"/>|"#;
    let tall = |height: u32, contents: &str| {
        table(&[&[&format!("{bottom}cell")]])
            .replace(
                "<w:tr>",
                &format!(r#"<w:tr><w:trPr><w:trHeight w:val="{height}"/></w:trPr>"#),
            )
            .replace(&p("cell"), contents)
    };
    let inner = tall(3000, &(p("") + &p("two")));
    let mut editor = open(&tall(6000, &(inner + "<w:p/>")));
    let path = [0, 0, 0, 0, 0, 0, 0];
    editor.go(Pos::new(&path, 0), false);
    assert!(editor.picture(b"png", "png", (91440, 91440)));
    let mut layout = super::layout::Layouter::default();
    layout.reset(1.);
    let sheet = cx
        .add_empty_window()
        .update(|window, _| layout.document(&editor, None, window));
    let first = sheet.find(&path).unwrap();
    assert!(first.y > 200.);
    assert!((first.span.0 - first.y).abs() < 0.01);
    assert!((first.span.1 - first.y - first.par.h).abs() < 0.01);
    let y = first.y + first.par.h / 2.;
    assert_eq!(sheet.hit(first.x + 1., y).unwrap().0.path, path);
}

#[gpui::test]
fn tab_skips_merged_cells_in_both_directions_and_appends_after_them(cx: &mut gpui::TestAppContext) {
    let begin = r#"<w:vMerge w:val="restart"/>|c"#;
    let on = "<w:vMerge/>|";
    let mut editor = open(&table(&[&[begin, "d", "e"], &[on, "f", "g"]]));
    let cx = cx.add_empty_window();
    let mut layout = super::layout::Layouter::default();
    layout.reset(1.);
    let sheet = cx.update(|window, _| layout.document(&editor, None, window));
    editor.go(Pos::new(&[0, 0, 2, 0], 0), false);
    for (forward, expected) in [(true, [0, 1, 1, 0]), (false, [0, 0, 2, 0])] {
        editor.next_cell(forward);
        assert_eq!(editor.caret.path, expected);
        assert!(sheet.caret(&editor.caret, false).is_some());
    }
    let mut editor = open(&table(&[&[begin], &[on], &[on]]));
    editor.next_cell(true);
    assert_eq!(shape(&editor, 0), "c/^/^/");
    assert_eq!(editor.caret.path, [0, 3, 0, 0]);
    let sheet = cx.update(|window, _| layout.document(&editor, None, window));
    assert!(sheet.caret(&editor.caret, false).is_some());
    editor.next_cell(false);
    assert_eq!(editor.caret.path, [0, 0, 0, 0]);
    assert!(editor.back(false));
    assert_eq!(shape(&editor, 0), "c/^/^");
}
