use std::path::PathBuf;

use hayro::kurbo::{Point, Rect, Vec2};
use lopdf::{Dictionary, Document, Object, Stream};

use super::notes::{Kind, Look};
use super::paper::{Paper, Source};
use super::read::Text;

fn name(text: &str) -> Object {
    Object::Name(text.into())
}

/// A file with some pages, whose size and way up are on the node above them.
pub(crate) fn sample(pages: &[&str], turned: i64) -> Vec<u8> {
    let mut doc = Document::with_version("1.5");
    let root = doc.new_object_id();
    let mut font = Dictionary::new();
    font.set("Type", name("Font"));
    font.set("Subtype", name("Type1"));
    font.set("BaseFont", name("Helvetica"));
    let font = doc.add_object(font);
    let mut fonts = Dictionary::new();
    fonts.set("F1", font);
    let mut with = Dictionary::new();
    with.set("Font", fonts);
    let mut kids = Vec::new();
    for text in pages {
        let content = doc.add_object(Stream::new(Dictionary::new(), text.as_bytes().to_vec()));
        let mut page = Dictionary::new();
        page.set("Type", name("Page"));
        page.set("Parent", root);
        page.set("Contents", content);
        kids.push(Object::Reference(doc.add_object(page)));
    }
    let mut node = Dictionary::new();
    node.set("Type", name("Pages"));
    node.set("Count", kids.len() as i64);
    node.set("Kids", kids);
    node.set("Resources", with);
    node.set("Rotate", turned);
    node.set("MediaBox", [0, 0, 400, 300].map(Object::Integer).to_vec());
    doc.objects.insert(root, node.into());
    let mut catalog = Dictionary::new();
    catalog.set("Type", name("Catalog"));
    catalog.set("Pages", root);
    let catalog = doc.add_object(catalog);
    doc.trailer.set("Root", catalog);
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).unwrap();
    bytes
}

fn text(paper: &Paper, page: usize) -> Text {
    match paper.leaves()[page].source() {
        Source::File(n) => Text::of(&paper.file().pages()[n]),
        Source::Own(pdf) => Text::of(&pdf.pages()[0]),
    }
}

pub(crate) fn says(paper: &Paper, page: usize) -> String {
    let text = text(paper, page);
    text.words(0..text.letters.len())
}

fn again(paper: &Paper) -> Paper {
    Paper::open(paper.write().unwrap()).unwrap()
}

impl super::PdfView {
    /// Where words are in the window.
    pub(crate) fn place_of(
        &mut self,
        page: usize,
        words: &str,
    ) -> Option<gpui::Bounds<gpui::Pixels>> {
        let text = self.text(page);
        let (from, to) = *text.index().find(&words.to_lowercase()).first()?;
        Some(self.boxed(page, text.boxes(from..to)[0]))
    }
}

pub(crate) const HELLO: &str =
    "BT /F1 12 Tf 50 200 Td (Hello wide world) Tj 0 -20 Td [(Se) -20 (cond) -300 (line)] TJ ET \
    BT /F1 10 Tf 2 Tc 1 0 0 1 50 100 Tm (Third) Tj (and more) Tj ET";

#[test]
fn letters_lines_and_what_is_found() {
    let paper = Paper::open(sample(&[HELLO], 0)).unwrap();
    assert!(paper.locked.is_none());
    let text = text(&paper, 0);
    assert_eq!(
        says(&paper, 0),
        "Hello wide world\nSecond line\nThirdand more"
    );
    assert_eq!(text.lines.len(), 3);
    let l = &text.letters[0];
    assert!((l.origin - Point::new(50., 100.)).hypot() < 0.01 && l.size == 12.);
    assert!((l.wide - 722.).abs() < 1., "{}", l.wide);
    assert_eq!(text.index().find("wide world"), [(6, 16)]);
    assert_eq!(text.index().find("world  second"), [(11, 22)]);
    assert_eq!(text.index().find("nothing"), []);
    assert_eq!(text.at(Point::new(0., 98.)), 0);
    assert_eq!(text.at(Point::new(390., 98.)), 16);
    let at = text.under(Point::new(85., 97.)).unwrap();
    let (a, b) = text.word(at);
    assert_eq!(text.words(a..b), "wide");
}

#[test]
fn notes_are_put_moved_and_taken_away() {
    for turned in [0, 90, 180, 270] {
        let bytes = sample(&[HELLO, HELLO], turned);
        let mut paper = Paper::open(bytes.clone()).unwrap();
        let boxes = text(&paper, 0).boxes(0..5);
        paper.highlight(0, &boxes, [1., 0.9, 0.3]).unwrap();
        let look = Look {
            text: "写在上面 and more\n第二行".into(),
            ..Look::default()
        };
        paper.write_words(0, Point::new(30., 40.), &look).unwrap();
        let mut png = std::io::Cursor::new(Vec::new());
        let dots = image::RgbaImage::from_fn(8, 4, |x, _| image::Rgba([200, 0, 0, x as u8 * 30]));
        dots.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let area = Rect::new(100., 120., 180., 160.);
        paper.stick(0, area, png.get_ref()).unwrap();
        assert!(paper.stick(0, area, b"no picture").is_err());

        let made = paper.write().unwrap();
        assert!(made.starts_with(&bytes), "it only follows what was there");
        let paper = again(&paper);
        let notes = paper.notes(0);
        let kinds: Vec<_> = notes.iter().map(|n| n.kind).collect();
        assert_eq!(kinds, [Kind::Mark, Kind::Words, Kind::Picture]);
        assert!((notes[0].boxes[0].center() - boxes[0].center()).hypot() < 0.1);
        assert_eq!(notes[1].look.as_ref().unwrap().text, look.text);
        assert!((notes[1].rect.origin() - Point::new(30., 40.)).hypot() < 0.1);
        assert!((notes[2].rect.center() - area.center()).hypot() < 0.1);
        assert!((notes[2].rect.width() - 80.).abs() < 0.1);
        assert!(paper.notes(1).is_empty());

        let mut paper = paper;
        paper.place(0, 2, Rect::new(10., 10., 50., 30.)).unwrap();
        paper
            .place(0, 0, notes[0].rect + Vec2::new(5., 6.))
            .unwrap();
        let narrow = Rect::new(30., 40., 80., 90.);
        paper.place(0, 1, narrow).unwrap();
        let after = paper.notes(0);
        assert!((after[2].rect.origin() - Point::new(10., 10.)).hypot() < 0.1);
        assert!((after[0].boxes[0].origin() - notes[0].boxes[0].origin()).hypot() > 7.);
        assert!(after[1].rect.width() < 60. && after[1].rect.height() > notes[1].rect.height());
        paper.unnote(0, 1).unwrap();
        paper.unnote(0, 0).unwrap();
        let left = again(&paper);
        assert_eq!(left.notes(0).len(), 1);
        let gone = |p: &Paper| {
            let free = |o: &Object| o.as_dict().is_ok_and(|d| d.has(b"DA"));
            !p.objects().values().any(free)
        };
        assert!(gone(&left), "what was taken away is not left in the file");
        while paper.back(false).is_some() {}
        assert_eq!(paper.revision(), 0);
        assert_eq!(paper.notes(0).len(), 3);
        assert_eq!(paper.write().unwrap(), made);
    }
}

#[test]
fn words_are_drawn_where_they_are_said_to_be() {
    let mut paper = Paper::open(sample(&[""], 90)).unwrap();
    let look = Look {
        text: "Hx".into(),
        size: 40.,
        color: [1., 0., 0.],
        ..Look::default()
    };
    paper.write_words(0, Point::new(100., 50.), &look).unwrap();
    let area = paper.notes(0)[0].rect;
    let Source::Own(pdf) = paper.leaves()[0].source() else {
        panic!()
    };
    let picture = hayro::render(
        &pdf.pages()[0],
        &hayro::RenderCache::new(),
        &Default::default(),
        &Default::default(),
        &Default::default(),
    );
    assert_eq!((picture.width(), picture.height()), (300, 400));
    let mut ink: Option<Rect> = None;
    for y in 0..picture.height() {
        for x in 0..picture.width() {
            if picture.sample(x, y).a > 100 {
                let dot = Rect::new(x.into(), y.into(), f64::from(x) + 1., f64::from(y) + 1.);
                ink = Some(ink.map_or(dot, |i| i.union(dot)));
            }
        }
    }
    let ink = ink.unwrap();
    assert!(area.contains_rect(ink), "{area:?} {ink:?}");
    assert!(ink.width() > 35. && ink.height() > 25., "upright: {ink:?}");
}

#[test]
fn pages_are_turned_moved_removed_and_added() {
    let page = |n: usize| format!("BT /F1 12 Tf 50 200 Td (Page {n}) Tj ET");
    let all: Vec<_> = (1..=4).map(page).collect();
    let all: Vec<_> = all.iter().map(|s| &**s).collect();
    let bytes = sample(&all, 0);
    let mut paper = Paper::open(bytes.clone()).unwrap();
    let order = |p: &Paper| -> String {
        (0..p.leaves().len())
            .map(|n| says(p, n).trim_start_matches("Page ").to_owned())
            .collect()
    };
    paper.turn(1, 1).unwrap();
    assert_eq!(paper.leaves()[1].size, (300., 400.));
    paper.shift(0, 3).unwrap();
    assert_eq!(order(&paper), "2314");
    assert!(paper.write().unwrap().starts_with(&bytes));
    paper.shift(3, 0).unwrap();
    assert_eq!(order(&paper), "4231");
    paper.remove(1).unwrap();
    let left = again(&paper);
    assert_eq!(order(&left), "431");
    assert_eq!(left.leaves()[0].size, (400., 300.));
    let secret = |p: &Paper| {
        let has = |o: &Object| {
            let text = o
                .as_stream()
                .map(|s| s.get_plain_content().unwrap_or(s.content.clone()));
            text.is_ok_and(|t| t.windows(6).any(|w| w == b"Page 2"))
        };
        p.objects().values().any(has)
    };
    assert!(
        secret(&paper) && !secret(&left),
        "a page that was removed is gone"
    );
    let other = sample(&["BT /F1 12 Tf 50 200 Td (Page 9) Tj ET"], 270);
    assert_eq!(paper.insert(1, &other).unwrap(), 1);
    assert_eq!(order(&again(&paper)), "4931");
    assert_eq!(again(&paper).leaves()[1].size, (300., 400.));
    assert!(paper.insert(0, b"nothing").is_err());
    for _ in 0..3 {
        paper.remove(0).unwrap();
    }
    assert!(paper.remove(0).is_err());
    while paper.back(false).is_some() {}
    assert_eq!(
        (order(&paper), paper.write().unwrap()),
        ("1234".into(), bytes)
    );
    while paper.back(true).is_some() {}
    assert_eq!(order(&paper), "1");
}

fn retype(paper: &mut Paper, find: &str, new: &str) -> Result<(), String> {
    let plan = paper.plan(0)?;
    let at = plan
        .text
        .index()
        .find(&find.to_lowercase())
        .first()
        .ok_or("not found")?
        .0;
    let piece = paper.piece(0, &plan, at)?;
    let new = piece.text.replacen(find, new, 1);
    paper.retype(0, &plan, &piece, &new)
}

#[test]
fn text_is_changed_where_it_is() {
    let bytes = sample(&[HELLO], 0);
    let mut paper = Paper::open(bytes).unwrap();
    let before = text(&paper, 0);
    retype(&mut paper, "wide", "wild and old").unwrap();
    assert_eq!(
        says(&paper, 0),
        "Hello wild and old world\nSecond line\nThirdand more"
    );
    let after = text(&paper, 0);
    // The space between two letters is as it was.
    let gap = |t: &Text, find: &str| {
        let (a, _) = t.index().find(find)[0];
        t.letters[a + 2].along() - t.letters[a].along()
    };
    assert!((gap(&before, "o w") - gap(&after, "o w")).abs() < 0.01);
    assert!((gap(&before, "wor") - gap(&after, "wor")).abs() < 0.01);
    // A letter the page does not have in this font.
    retype(&mut paper, "Second", "第2个").unwrap();
    assert_eq!(
        says(&paper, 0),
        "Hello wild and old world\n第2个 line\nThirdand more"
    );
    retype(&mut paper, "and more", "x").unwrap();
    assert_eq!(
        says(&paper, 0),
        "Hello wild and old world\n第2个 line\nThirdx"
    );
    retype(&mut paper, "Hello ", "").unwrap();
    retype(&mut paper, "world", "world!").unwrap();
    let left = again(&paper);
    assert_eq!(says(&left, 0), "wild and old world!\n第2个 line\nThirdx");
    let old = left.objects().values().any(|o| {
        let text = o.as_stream().ok().and_then(|s| s.get_plain_content().ok());
        text.is_some_and(|t| t.windows(5).any(|w| w == b"Hello"))
    });
    assert!(!old, "what was written over is gone");
    for _ in 0..5 {
        paper.back(false);
    }
    assert_eq!(
        says(&paper, 0),
        "Hello wide world\nSecond line\nThirdand more"
    );
}

#[test]
fn a_whole_line_can_go() {
    let mut paper = Paper::open(sample(&[HELLO], 0)).unwrap();
    let plan = paper.plan(0).unwrap();
    let piece = paper.piece(0, &plan, 3).unwrap();
    assert_eq!(piece.text, "Hello wide world");
    paper.retype(0, &plan, &piece, "").unwrap();
    assert_eq!(says(&paper, 0), "Second line\nThirdand more");
}

/// Every file of a folder: opened, drawn on, its text changed, written and read again.
#[test]
fn real_files_survive() {
    let Some(folder) = std::env::var_os("FT_PDF").map(PathBuf::from) else {
        return;
    };
    let (mut tried, mut done) = (0, 0);
    for file in std::fs::read_dir(folder).unwrap().flatten() {
        let path = file.path();
        let called = path.file_name().unwrap().to_string_lossy().into_owned();
        let bytes = std::fs::read(&path).unwrap();
        let began = std::time::Instant::now();
        let mut paper = match Paper::open(bytes.clone()) {
            Ok(paper) => paper,
            Err(why) => {
                println!("{called}: {why}");
                continue;
            }
        };
        let opened = began.elapsed();
        let pages = paper.leaves().len();
        println!(
            "{called}: {pages} pages, {:?}, opened in {opened:?}",
            paper.locked
        );
        assert_eq!(paper.write().unwrap(), bytes);
        if paper.locked.is_some() {
            continue;
        }
        let before: Vec<_> = (0..pages).map(|n| says(&paper, n)).collect();
        for n in 0..pages.min(4) {
            let look = Look {
                text: "批注 note".into(),
                ..Look::default()
            };
            paper
                .write_words(n, Point::new(20., 20.), &look)
                .unwrap_or_else(|e| panic!("{called} {n}: {e}"));
        }
        let made = paper.write().unwrap_or_else(|e| panic!("{called}: {e}"));
        assert!(
            made.starts_with(&bytes) || called.starts_with("damaged"),
            "{called}"
        );
        let made = Paper::open(made).unwrap();
        assert!(made.locked.is_none(), "{called}");
        for (n, text) in before.iter().enumerate() {
            assert_eq!(&says(&made, n), text, "{called} {n}");
        }
        assert!(lopdf::Document::load_mem(&made.write().unwrap()).is_ok());

        // Every tenth line gets one more word.
        for n in 0..pages.min(6) {
            let Ok(plan) = paper.plan(n) else { continue };
            for line in (0..plan.text.lines.len()).step_by(10) {
                let Ok(plan) = paper.plan(n) else { break };
                let Some(&(at, _)) = plan.text.lines.get(line) else {
                    break;
                };
                let Ok(piece) = paper.piece(n, &plan, at) else {
                    continue;
                };
                tried += 1;
                let mid = piece
                    .text
                    .char_indices()
                    .nth(piece.text.chars().count() / 2);
                let mid = mid.map_or(0, |m| m.0);
                let new = format!("{}改e{}", &piece.text[..mid], &piece.text[mid..]);
                match paper.retype(n, &plan, &piece, &new) {
                    Ok(()) => done += 1,
                    Err(why) => println!("  {called} {n}: {:?}: {why}", piece.text),
                }
            }
        }
        if paper.leaves().len() > 1 {
            paper.remove(0).unwrap();
            paper.shift(0, paper.leaves().len()).unwrap();
        }
        let made = paper.write().unwrap_or_else(|e| panic!("{called}: {e}"));
        println!(
            "  {} -> {} bytes, {:?}",
            bytes.len(),
            made.len(),
            began.elapsed()
        );
        let made = Paper::open(made).unwrap();
        for n in 0..made.leaves().len() {
            assert_eq!(says(&made, n), says(&paper, n), "{called} {n}");
        }
        while paper.back(false).is_some() {}
        assert_eq!(paper.write().unwrap(), bytes);
    }
    println!("{done} of {tried} lines were changed");
    assert!(done * 10 >= tried * 8);
}
