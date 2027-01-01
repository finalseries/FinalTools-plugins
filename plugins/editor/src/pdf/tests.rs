use std::path::PathBuf;

use hayro::kurbo::{Point, Rect, Vec2};
use lopdf::{Dictionary, Document, Object, Stream};

use super::notes::{Kind, Look};
use super::paper::{Paper, Source};
use super::read::Text;
use lang::Spoken;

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

    /// Of how many pages the letters are kept.
    pub(crate) fn known(&self) -> usize {
        self.texts.len()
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
fn widest_page_tracks_edits_within_a_step_and_after_rollback() {
    let mut paper = Paper::open(sample(&[""], 0)).unwrap();
    assert_eq!(paper.widest(), 400.);
    let rotate = |p: &mut Paper| {
        assert_eq!(p.widest(), 400.);
        p.page(0, |d| d.set("Rotate", 90));
        p.renew(0)?;
        assert_eq!(p.widest(), 300.);
        Ok(())
    };
    let failed = paper.change(0, |p| {
        rotate(p)?;
        Err::<(), _>(Spoken::default())
    });
    assert!(failed.is_err());
    assert_eq!(paper.widest(), 400.);
    paper.change(0, rotate).unwrap();
    assert_eq!(paper.widest(), 300.);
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

#[gpui::test]
fn fit_follows_the_widest_page_of_the_current_paper(cx: &mut gpui::TestAppContext) {
    use gpui::{point, px, size, AppContext, Bounds};

    let paper = Paper::open(sample(&["", ""], 90)).unwrap();
    let view = cx.new(|cx| super::PdfView::new(paper, cx));
    view.update(cx, |v, cx| {
        v.bounds = Bounds::new(point(px(12.), px(8.)), size(px(332.), px(240.)));
        v.lay();
        assert_eq!(v.scale(), 1.);
        v.paper.turn(1, 1).unwrap();
        assert_eq!(v.scale(), 0.75);
        v.paper.remove(1).unwrap();
        assert_eq!(v.scale(), 1.);
        for (redo, scale) in [(false, 0.75), (false, 1.), (true, 0.75), (true, 1.)] {
            v.back(redo, cx);
            assert_eq!(v.scale(), scale);
        }
        v.back(false, cx);
        v.back(false, cx);
        assert_eq!(v.paper.revision(), 0);
        assert_eq!(v.scale(), 1.);
        v.paper = Paper::open(sample(&["", ""], 0)).unwrap();
        assert_eq!(v.paper.revision(), 0);
        v.lay();
        assert_eq!(v.scale(), 0.75);

        let mouse = point(px(120.), px(108.));
        v.mouse = Some(mouse);
        let (page, at) = v.spot(mouse).unwrap();
        for (zoom, scale) in [(Some(1.5), 2.), (None, 0.75)] {
            v.set_zoom(zoom, cx);
            v.lay();
            assert_eq!(v.scale(), scale);
            let (now, p) = v.spot(mouse).unwrap();
            assert_eq!(now, page);
            assert!(p.distance(at) < 0.001);
        }
    });
}

#[test]
fn a_step_keeps_the_first_version_of_each_page_even_if_pages_move() {
    let mut paper = Paper::open(sample(&[HELLO, "", HELLO], 0)).unwrap();
    paper.turn(0, 1).unwrap();
    let state = |p: &Paper| {
        let pages: Vec<_> = p
            .leaves()
            .iter()
            .map(|l| (l.id, l.rev, l.size, l.view))
            .collect();
        (p.revision(), pages, p.write().unwrap())
    };
    let before = state(&paper);
    for (another_page, move_page) in [(false, false), (true, false), (false, true)] {
        let edit = |p: &mut Paper| {
            for angle in [180, 270] {
                p.page(0, |d| d.set("Rotate", angle));
                p.renew(0)?;
            }
            if another_page {
                p.page(1, |d| d.set("Rotate", 90));
                p.renew(1)?;
            }
            if move_page {
                let root = p.flatten()?;
                let leaf = p.leaves_mut().remove(0);
                p.leaves_mut().push(leaf);
                p.arrange(root);
                p.page(0, |d| d.set("Rotate", 180));
                p.renew(0)?;
            }
            Ok(())
        };
        paper.change(1, edit).unwrap();
        let after = state(&paper);
        assert_ne!(before, after);
        assert_eq!(paper.back(false), Some(1));
        assert_eq!(state(&paper), before);
        let failed = paper.change(1, |p| {
            edit(p)?;
            Err::<(), _>(Spoken::default())
        });
        assert!(failed.is_err());
        assert_eq!(state(&paper), before);
        assert_eq!(paper.back(true), Some(1));
        assert_eq!(state(&paper), after);
        assert_eq!(paper.back(false), Some(1));
    }
    paper.turn(1, -1).unwrap();
    assert!(!paper.can(true));
}

#[test]
fn turning_a_page_does_not_double_the_output_buffer() {
    let bytes = sample(&[&" ".repeat(16 * 1024)], 0);
    let mut paper = Paper::open(bytes.clone()).unwrap();
    paper.turn(0, 1).unwrap();
    let written = paper.write().unwrap();
    assert!(written.starts_with(&bytes));
    assert!(written.capacity() < 2 * bytes.len());
    assert_eq!(Paper::open(written).unwrap().leaves()[0].size, (300., 400.));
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
    assert!(!paper.can(false) && paper.can(true));
    assert_eq!(
        (order(&paper), paper.write().unwrap()),
        ("1234".into(), bytes)
    );
    while paper.back(true).is_some() {}
    assert!(paper.can(false) && !paper.can(true));
    assert_eq!(order(&paper), "1");
}

fn retype(paper: &mut Paper, find: &str, new: &str) -> Result<(), Spoken> {
    let plan = paper.plan(0)?;
    let at = plan
        .text
        .index()
        .find(&find.to_lowercase())
        .first()
        .ok_or(lang::Text::new("没有找到", "Not found"))?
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

fn dict<const N: usize>(all: [(&str, Object); N]) -> Dictionary {
    let mut out = Dictionary::new();
    all.into_iter().for_each(|(key, value)| out.set(key, value));
    out
}

fn list<const N: usize>(all: [Object; N]) -> Object {
    Object::Array(all.into())
}

fn said(text: &str) -> Object {
    Object::string_literal(text)
}

/// [`sample`] with something else in it. `change` is given the pages, too.
fn with(pages: &[&str], change: impl FnOnce(&mut Document, &[lopdf::ObjectId])) -> Vec<u8> {
    let mut doc = Document::load_mem(&sample(pages, 0)).unwrap();
    let pages: Vec<_> = doc.page_iter().collect();
    change(&mut doc, &pages);
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).unwrap();
    bytes
}

fn on_page(doc: &mut Document, page: lopdf::ObjectId, key: &str, value: impl Into<Object>) {
    doc.get_dictionary_mut(page).unwrap().set(key, value);
}

fn in_root(doc: &mut Document, key: &str, value: impl Into<Object>) {
    doc.catalog_mut().unwrap().set(key, value);
}

/// Whether an object of a file has some value.
fn any(paper: &Paper, key: &[u8], value: &Object) -> bool {
    let has = |o: &Object| {
        o.as_dict()
            .is_ok_and(|d| d.get(key).is_ok_and(|v| v == value))
    };
    paper.objects().values().any(has)
}

fn note(kind: &str, more: Dictionary) -> Dictionary {
    let mut out = dict([
        ("Type", name("Annot")),
        ("Subtype", name(kind)),
        ("Rect", list([20, 20, 120, 60].map(Object::Integer))),
        ("Contents", said("words")),
        ("DA", said("0 0 0 rg /Helv 12 Tf")),
    ]);
    more.iter().for_each(|(k, v)| out.set(k.clone(), v.clone()));
    out
}

#[test]
fn notes_of_other_programs_keep_what_is_not_known_here() {
    let bytes = with(&[HELLO], |doc, pages| {
        let mut face = |called: &str| {
            let font = dict([("Type", name("Font")), ("BaseFont", name(called))]);
            let with = dict([("Font", dict([("F", font.into())]).into())]);
            let mut face = Stream::new(dict([("Resources", with.into())]), Vec::new());
            face.dict
                .set("BBox", list([0, 0, 100, 40].map(Object::Integer)));
            dict([("N", doc.add_object(face).into())])
        };
        let (known, odd) = (face("Helvetica-Bold"), face("Curlz"));
        let far = doc.add_object(list([20, 20, 5, 5].map(Object::Integer)));
        let frame = dict([("W", 1.into())]);
        let notes = [
            note("FreeText", dict([("F", 64.into())])),
            note("FreeText", dict([("F", 512.into())])),
            note("FreeText", dict([("CL", far.into())])),
            note("FreeText", dict([("BS", frame.into())])),
            note("FreeText", dict([("Q", 1.into())])),
            note("FreeText", dict([("AP", known.into())])),
            note("FreeText", dict([("AP", odd.into())])),
            note("FreeText", Dictionary::new()),
            note("Ink", dict([("InkList", list([far.into()]))])),
        ];
        let notes = notes.map(|n| doc.add_object(n).into());
        on_page(doc, pages[0], "Annots", list(notes));
    });
    let mut paper = Paper::open(bytes).unwrap();
    let notes = paper.notes(0);
    let own: Vec<_> = notes.iter().map(|n| (n.nth, n.look.is_some())).collect();
    let words: Vec<_> = own.into_iter().filter(|n| n.0 < 8).collect();
    assert_eq!(
        words,
        [
            (1, false),
            (2, false),
            (3, false),
            (4, false),
            (5, true),
            (6, false),
            (7, false)
        ]
    );
    let look = notes.iter().find(|n| n.nth == 5).unwrap().look.as_ref();
    assert!(look.unwrap().style.bold);
    // It goes elsewhere with its line, but gets no other size.
    let area = notes.iter().find(|n| n.nth == 2).unwrap().rect;
    let wider = Rect::new(area.x0, area.y0, area.x1 + 30., area.y1);
    assert!(paper.place(0, 2, wider).is_err());
    paper.place(0, 2, area + Vec2::new(10., 0.)).unwrap();
    let real = |all: [f64; 4]| list(all.map(Object::Real));
    assert!(any(&paper, b"CL", &real([30., 20., 15., 5.])));
    // Lists that are objects of their own go along.
    let ink = notes.iter().find(|n| n.nth == 8).expect("a drawing");
    paper.place(0, 8, ink.rect + Vec2::new(10., 0.)).unwrap();
    let there = list([real([30., 20., 15., 5.])]);
    assert!(any(&paper, b"InkList", &there));
}

#[test]
fn the_font_of_words_on_a_page_is_known_again() {
    let mut paper = Paper::open(sample(&[HELLO], 0)).unwrap();
    let style = super::fonts::Style::from_code("11SimSun").unwrap();
    let look = Look {
        text: "x".into(),
        style,
        ..Look::default()
    };
    paper.write_words(0, Point::new(20., 20.), &look).unwrap();
    let paper = again(&paper);
    assert_eq!(paper.notes(0)[0].look.as_ref().unwrap().style, style);
}

#[test]
fn a_note_goes_with_all_that_belongs_to_it() {
    let bytes = with(&[HELLO], |doc, pages| {
        let on = |id: lopdf::ObjectId| dict([("IRT", id.into())]);
        let first = doc.add_object(note("Text", Dictionary::new()));
        let window = doc.add_object(note("Popup", dict([("Parent", first.into())])));
        let answer = doc.add_object(note("Text", on(first)));
        let its = doc.add_object(note("Popup", dict([("Parent", answer.into())])));
        let more = doc.add_object(note("Text", on(answer)));
        let other = doc.add_object(note("Text", dict([("Contents", said("other"))])));
        // An answer may come before what it is to.
        let all = [more, its, first, window, answer, other];
        on_page(doc, pages[0], "Annots", list(all.map(Object::from)));
    });
    let mut paper = Paper::open(bytes).unwrap();
    paper.unnote(0, 2).unwrap();
    let left = again(&paper);
    assert!(any(&left, b"Contents", &said("other")));
    assert!(!any(&left, b"Contents", &said("words")));
}

#[gpui::test]
fn recoloring_a_mark_keeps_its_identity_and_replies(cx: &mut gpui::TestAppContext) {
    use gpui::AppContext;
    for subtype in ["Highlight", "Underline", "StrikeOut", "Squiggly"] {
        let mut mark = (0, 0);
        let bytes = with(&[HELLO], |doc, pages| {
            let quad = list([20, 60, 120, 60, 20, 20, 120, 20].map(Object::Integer));
            let quad = if subtype == "Highlight" {
                quad
            } else {
                doc.add_object(quad).into()
            };
            let more = dict([("NM", said("original")), ("QuadPoints", quad)]);
            mark = doc.add_object(note(subtype, more));
            let reply = doc.add_object(note("Text", dict([("IRT", mark.into())])));
            let popup = doc.add_object(note("Popup", dict([("Parent", mark.into())])));
            on_page(
                doc,
                pages[0],
                "Annots",
                list([mark, reply, popup].map(Object::from)),
            );
        });
        let paper = Paper::open(bytes.clone()).unwrap();
        let annots = |paper: &Paper| {
            paper
                .dict(paper.leaves()[0].id)
                .unwrap()
                .get(b"Annots")
                .unwrap()
                .clone()
        };
        let before = annots(&paper);
        let view = cx.new(|cx| super::PdfView::new(paper, cx));
        view.update(cx, |v, cx| {
            v.chosen = Some((0, 0));
            v.mark([0., 1., 0.], cx);
            let saved = again(&v.paper);
            assert_eq!(annots(&saved), before);
            let note = saved.dict(mark).expect("the same mark");
            assert_eq!(note.get(b"Subtype").unwrap(), &name(subtype));
            assert_eq!(note.get(b"NM").unwrap(), &said("original"));
            assert_eq!(note.get(b"Contents").unwrap(), &said("words"));
            let face = saved
                .dict_in(note, b"AP")
                .unwrap()
                .get_deref(b"N", &saved.doc)
                .unwrap();
            let stream = face.as_stream().unwrap().get_plain_content().unwrap();
            let ink = if subtype == "Highlight" { "rg" } else { "RG" };
            assert!(String::from_utf8(stream)
                .unwrap()
                .contains(&format!("0.000 1.000 0.000 {ink}")));
            assert_eq!(
                super::paper::numbers(&saved.doc, note.get(b"C").unwrap()),
                Some([0., 1., 0.])
            );
            assert!(any(&saved, b"IRT", &mark.into()) && any(&saved, b"Parent", &mark.into()));
            assert_eq!(v.chosen, Some((0, 0)));
            v.back(false, cx);
            assert_eq!(v.paper.write().unwrap(), bytes);
        });
    }
}

#[gpui::test]
fn recoloring_a_mark_without_geometry_changes_nothing(cx: &mut gpui::TestAppContext) {
    use gpui::AppContext;
    let bytes = with(&[HELLO], |doc, pages| {
        let mark = doc.add_object(note("Highlight", Dictionary::new()));
        let partial = list([20, 60, 120, 60, 20, 20, 120, 20, 80].map(Object::Integer));
        let broken = doc.add_object(note("Highlight", dict([("QuadPoints", partial)])));
        on_page(doc, pages[0], "Annots", list([mark.into(), broken.into()]));
    });
    let paper = Paper::open(bytes.clone()).unwrap();
    let view = cx.new(|cx| super::PdfView::new(paper, cx));
    view.update(cx, |v, cx| {
        let marker = v.marker;
        for nth in 0..2 {
            v.chosen = Some((0, nth));
            v.mark([0., 1., 0.], cx);
            assert_eq!(v.paper.revision(), 0);
            assert_eq!(v.paper.write().unwrap(), bytes);
            assert_eq!(v.marker, marker);
        }
    });
}

#[test]
fn what_others_still_need_is_not_taken_away() {
    let mut paper = Paper::open(sample(&[HELLO], 0)).unwrap();
    let ids = paper.change(0, |p| {
        let shared = p.add(said("shared"));
        let alone = p.add(said("alone"));
        let a = p.add(dict([("A", shared.into()), ("B", alone.into())]));
        let b = p.add(dict([("A", shared.into())]));
        p.page(0, |d| d.set("X", list([a.into(), b.into()])));
        Ok([shared, alone, a, b])
    });
    let [shared, alone, a, b] = ids.unwrap();
    let gone = |paper: &mut Paper, id, left: Object| {
        paper
            .change(0, |p| {
                p.page(0, |d| d.set("X", left));
                p.drop(id);
                Ok(())
            })
            .unwrap()
    };
    gone(&mut paper, a, list([b.into()]));
    let has = |p: &Paper, id| p.objects().contains_key(&id);
    assert!(has(&paper, shared) && !has(&paper, alone));
    gone(&mut paper, b, list([]));
    assert!(!has(&paper, shared));
    paper.back(false);
    paper.back(false);
    assert!(has(&paper, shared) && has(&paper, alone) && has(&paper, a));
}

/// A form with a field on the first page.
fn form(doc: &mut Document, page: lopdf::ObjectId, called: &str, more: Dictionary) {
    let mut field = note("Widget", more);
    field.set("FT", name("Tx"));
    field.set("T", said(called));
    field.set("V", said("filled"));
    let font = doc.add_object(dict([("Type", name("Font")), ("BaseFont", name(called))]));
    let above = doc.add_object(dict([("T", said("above")), ("V", said("of them all"))]));
    field.set("Parent", above);
    field.remove(b"DA");
    let field = doc.add_object(field);
    let node = doc.get_dictionary_mut(above).unwrap();
    node.set("Kids", list([field.into()]));
    on_page(doc, page, "Annots", list([field.into()]));
    let fonts = dict([(&*format!("F{called}"), font.into())]);
    let form = dict([
        ("Fields", list([above.into()])),
        ("DA", said(&format!("/F{called} 9 Tf"))),
        ("DR", dict([("Font", fonts.into())]).into()),
    ]);
    let form = doc.add_object(form);
    in_root(doc, "AcroForm", form);
}

#[test]
fn forms_go_and_come_with_their_pages() {
    let one = with(&[HELLO, HELLO], |doc, pages| {
        form(doc, pages[0], "One", Dictionary::new())
    });
    let two = with(&[HELLO], |doc, pages| {
        form(doc, pages[0], "Two", Dictionary::new())
    });
    let mut paper = Paper::open(one).unwrap();
    paper.insert(2, &two).unwrap();
    let form = |p: &Paper| {
        let doc = Document::load_mem(&p.write().unwrap()).unwrap();
        let form = doc.catalog().unwrap().get_deref(b"AcroForm", &doc);
        let form = form.unwrap().as_dict().unwrap().clone();
        let fields = form.get_deref(b"Fields", &doc).unwrap();
        let fields = fields.as_array().unwrap().iter().map(|f| {
            let field = doc.dereference(f).unwrap().1.as_dict().unwrap();
            assert!(field.has(b"Kids"));
            super::fonts::text_of(field.get(b"T").unwrap().as_str().unwrap())
        });
        let fonts = form.get_deref(b"DR", &doc).unwrap().as_dict().unwrap();
        let fonts = fonts.get_deref(b"Font", &doc).unwrap().as_dict().unwrap();
        (fields.collect::<Vec<_>>(), fonts.len())
    };
    // Two of one name would be one field.
    assert_eq!(form(&paper), (vec!["above".into(), "above_2".into()], 2));
    // The page goes, and with it what the field above its own says.
    paper.remove(0).unwrap();
    assert_eq!(form(&paper).0, ["above_2"]);
    paper.remove(1).unwrap();
    assert!(!any(&again(&paper), b"V", &said("of them all")));

    // Where there was no form.
    let mut paper = Paper::open(sample(&[HELLO], 0)).unwrap();
    paper.insert(0, &two).unwrap();
    assert_eq!(form(&paper), (vec!["above".into()], 1));
}

#[test]
fn two_forms_keep_their_fonts_and_what_they_work_out() {
    let made = |font: &str| {
        with(&[HELLO], |doc, pages| {
            let mut field = note("Widget", dict([("FT", name("Tx")), ("T", said("a"))]));
            // Several may have one text for their look, and a note that is no field has a font of its own.
            let look = doc.add_object(said("0 g /F1 9 Tf"));
            field.set("DA", look);
            let field = doc.add_object(field);
            let words = note("FreeText", dict([("DA", look.into())]));
            let words = doc.add_object(words);
            on_page(doc, pages[0], "Annots", list([field.into(), words.into()]));
            let own = dict([("Type", name("Font")), ("BaseFont", name(font))]);
            let same = dict([("Type", name("Font")), ("BaseFont", name("Same"))]);
            let fonts = dict([("F1", own.into()), ("F2", same.into())]);
            let form = dict([
                ("Fields", list([field.into()])),
                ("CO", list([field.into()])),
                ("DR", dict([("Font", fonts.into())]).into()),
            ]);
            in_root(doc, "AcroForm", form);
        })
    };
    let mut paper = Paper::open(made("One")).unwrap();
    paper.insert(1, &made("Two")).unwrap();
    let doc = Document::load_mem(&paper.write().unwrap()).unwrap();
    let form = doc.catalog().unwrap().get_deref(b"AcroForm", &doc).unwrap();
    let form = form.as_dict().unwrap();
    let all = |key: &[u8]| {
        form.get_deref(key, &doc)
            .unwrap()
            .as_array()
            .unwrap()
            .clone()
    };
    assert_eq!((all(b"CO").len(), all(b"CO")), (2, all(b"Fields")));
    let fonts = form.get_deref(b"DR", &doc).unwrap().as_dict().unwrap();
    let fonts = fonts.get_deref(b"Font", &doc).unwrap().as_dict().unwrap();
    assert_eq!(fonts.len(), 3, "the same one is not there twice");
    let looks = all(b"Fields").into_iter().map(|f| {
        let field = doc.dereference(&f).unwrap().1.as_dict().unwrap();
        let look = field.get_deref(b"DA", &doc).unwrap().as_str().unwrap();
        let look = super::tokens::read(look);
        assert_eq!((&*look[0].name, look[1].numbers()), (&b"g"[..], Some([9.])));
        let super::tokens::Value::Name(font) = &look[1].given[0] else {
            panic!("{look:?}")
        };
        let font = fonts.get(font).unwrap().as_dict().unwrap();
        font.get(b"BaseFont").unwrap().clone()
    });
    assert_eq!(looks.collect::<Vec<_>>(), [name("One"), name("Two")]);
    for page in doc.page_iter() {
        let page = doc.get_dictionary(page).unwrap();
        let words = &page.get_deref(b"Annots", &doc).unwrap().as_array().unwrap()[1];
        let words = doc.dereference(words).unwrap().1.as_dict().unwrap();
        let look = words.get_deref(b"DA", &doc).unwrap().as_str().unwrap();
        assert_eq!(look, b"0 g /F1 9 Tf");
    }
}

#[test]
fn an_older_sort_of_form_is_not_lost() {
    let made = |old: bool| {
        with(&[HELLO], |doc, pages| {
            form(doc, pages[0], "One", Dictionary::new());
            let id = doc.catalog().unwrap().get(b"AcroForm").unwrap();
            let id = id.as_reference().unwrap();
            if old {
                doc.get_dictionary_mut(id).unwrap().set("XFA", said("data"));
            }
        })
    };
    for (to, from) in [(true, false), (false, true)] {
        let mut paper = Paper::open(made(to)).unwrap();
        let why = paper.insert(0, &made(from)).unwrap_err();
        assert!(why.contains("XFA") && paper.leaves().len() == 1, "{why}");
    }
    // Pages without a form do it no harm.
    let mut paper = Paper::open(made(true)).unwrap();
    paper.insert(0, &sample(&[HELLO], 0)).unwrap();
    assert!(any(&again(&paper), b"XFA", &said("data")));
}

#[test]
fn links_lead_where_they_led_in_the_other_file() {
    let other = with(&[HELLO, HELLO], |doc, pages| {
        let to = |n: usize| list([pages[n].into(), name("Fit")]);
        let go = |to: Object| dict([("S", name("GoTo")), ("D", to)]);
        let names = list([said("here"), dict([("D", to(1))]).into()]);
        let leaf = doc.add_object(dict([("Names", names)]));
        let tree = dict([("Dests", dict([("Kids", list([leaf.into()]))]).into())]);
        in_root(doc, "Names", tree);
        // One of each sort may have the same name.
        in_root(doc, "Dests", dict([("old", to(0)), ("here", to(0))]));
        let links = [
            note("Link", dict([("A", go(said("here")).into())])),
            note("Link", dict([("Dest", name("old"))])),
            note("Link", dict([("Dest", said("nowhere"))])),
        ];
        let links = links.map(|l| doc.add_object(l).into());
        on_page(doc, pages[0], "Annots", list(links));
    });
    let mut paper = Paper::open(sample(&[HELLO], 0)).unwrap();
    paper.insert(1, &other).unwrap();
    let paper = again(&paper);
    let leads = |n: usize| list([paper.leaves()[n].id.into(), name("Fit")]);
    let go = dict([("S", name("GoTo")), ("D", leads(2))]).into();
    assert!(any(&paper, b"A", &go) && any(&paper, b"Dest", &leads(1)));
    assert!(!any(&paper, b"Dest", &said("nowhere")));
}

#[test]
fn a_place_for_a_signature_is_none_yet() {
    let signed = |value: Object| {
        with(&[HELLO], |doc, pages| {
            let field = note("Widget", dict([("FT", name("Sig")), ("V", value)]));
            let field = doc.add_object(field);
            on_page(doc, pages[0], "Annots", list([field.into()]));
            in_root(doc, "AcroForm", dict([("Fields", list([field.into()]))]));
        })
    };
    assert!(Paper::open(signed(Object::Null)).unwrap().locked.is_none());
    let done = signed(dict([("Type", name("Sig"))]).into());
    assert!(Paper::open(done.clone()).unwrap().locked.is_some());
    let mut paper = Paper::open(sample(&[HELLO], 0)).unwrap();
    let why = paper.insert(0, &done).unwrap_err();
    assert!(why.contains("签名"), "{why}");
}

#[test]
fn letters_with_an_outline_wide_ones_and_many_spaces() {
    let page = "BT /F1 20 Tf 50 200 Td (A) Tj 1 Tr 0 0 Td (B) Tj \
        0 Tr 0 -30 Td (C) Tj 1 Tr 0 0 Td (C) Tj \
        0 Tr 0 -30 Td 200 Tz (HH) Tj 100 Tz 0 -30 Td (foo  bar) Tj ET";
    let mut paper = Paper::open(sample(&[page], 0)).unwrap();
    let says = says(&paper, 0);
    let lines: Vec<_> = says.lines().collect();
    assert_eq!(lines[1..], ["C", "HH", "foo  bar"]);
    assert!(lines[0].contains('A') && lines[0].contains('B'));
    let index = text(&paper, 0).index();
    let (a, b) = index.find("foo  bar")[0];
    assert_eq!((index.find("foo bar"), b - a), (vec![(a, b)], 8));
    assert_eq!(index.find("bar").len(), 1);
    // Wide letters are changed as well.
    retype(&mut paper, "HH", "HHH").unwrap();
    assert!(super::tests::says(&paper, 0).contains("HHH"));
}

#[test]
fn a_space_that_is_a_gap_can_go() {
    let page = "BT /F1 12 Tf 50 200 Td [(one) -400 (two) -400 (six)] TJ ET";
    let mut paper = Paper::open(sample(&[page], 0)).unwrap();
    assert_eq!(says(&paper, 0), "one two six");
    let place = |p: &Paper| text(p, 0).letters.last().unwrap().origin.x;
    let was = place(&paper);
    retype(&mut paper, "one two", "onetwo").unwrap();
    assert_eq!(says(&paper, 0), "onetwo six");
    assert!((was - place(&paper) - 4.8).abs() < 0.05);
}

#[test]
fn what_is_read_aloud_is_changed_only_where_the_text_is() {
    let page = "BT /F1 12 Tf 50 200 Td \
        /P <</MCID 0 /ActualText (Hello) /Lang (en)>> BDC (Hello) Tj EMC \
        0 -20 Td /P /P1 BDC (Second) Tj EMC 0 -20 Td /P /P1 BDC (Third) Tj EMC \
        0 -20 Td /P <</MCID 3>> BDC (Fourth) Tj EMC ET";
    let bytes = with(&[page], |doc, pages| {
        let said_of = |n: i64| dict([("MCID", n.into()), ("ActualText", said("Named"))]);
        let props = dict([("P1", said_of(1).into())]);
        let font = dict([
            ("Type", name("Font")),
            ("Subtype", name("Type1")),
            ("BaseFont", name("Helvetica")),
        ]);
        let fonts = dict([("F1", font.into())]);
        let with = dict([("Properties", props.into()), ("Font", fonts.into())]);
        on_page(doc, pages[0], "Resources", with);
        let part = |kid: Object, says: &str, above: Option<lopdf::ObjectId>| {
            let mut part = dict([
                ("S", name("P")),
                ("Pg", pages[0].into()),
                ("K", kid),
                ("ActualText", said(says)),
                ("Alt", said(says)),
            ]);
            above.into_iter().for_each(|a| part.set("P", a));
            part
        };
        let above = doc.add_object(part(Object::Null, "above", None));
        let zero = doc.add_object(0);
        let mark = dict([("Type", name("MCR")), ("MCID", zero.into())]);
        let parts = [
            part(mark.into(), "zero", Some(above)),
            part(list([1.into()]), "one", None),
            part(3.into(), "three", None),
        ];
        let parts = parts.map(|p| doc.add_object(p).into());
        in_root(doc, "StructTreeRoot", dict([("K", list(parts))]));
    });
    let mut paper = Paper::open(bytes).unwrap();
    let content = |p: &Paper| {
        let doc = Document::load_mem(&p.write().unwrap()).unwrap();
        let page = doc.page_iter().next().unwrap();
        String::from_utf8_lossy(&doc.get_page_content(page)).into_owned()
    };
    let has = |p: &Paper, says: &str| {
        (
            any(p, b"ActualText", &said(says)),
            any(p, b"Alt", &said(says)),
        )
    };
    retype(&mut paper, "Hello", "Hullo").unwrap();
    let now = content(&paper);
    assert!(now.contains("MCID 0") && now.contains("Lang"), "{now}");
    assert!(!now.contains("ActualText"), "{now}");
    let left = again(&paper);
    let all = ["zero", "above", "one", "three"].map(|w| has(&left, w));
    let (no, yes) = ((false, false), (true, true));
    // What is said of all of a table is not the words of one of its cells.
    assert_eq!(all, [no, (false, true), yes, yes]);

    // One that is named: the other part of that name keeps its words.
    retype(&mut paper, "Second", "Seconds").unwrap();
    let now = content(&paper);
    assert_eq!(now.matches("/P1 BDC").count(), 1, "{now}");
    let left = again(&paper);
    assert_eq!((has(&left, "one"), has(&left, "three")), (no, yes));
    assert_eq!(says(&left, 0), "Hullo\nSeconds\nThird\nFourth");
}

#[test]
fn letters_that_look_the_same_are_copied_as_what_they_are() {
    let mut paper = Paper::open(sample(&[HELLO], 0)).unwrap();
    let look = Look {
        text: "a\u{a0}b\u{2010}c-".into(),
        ..Look::default()
    };
    paper.write_words(0, Point::new(20., 20.), &look).unwrap();
    retype(&mut paper, "world", "wörld 一 ①").unwrap();
    retype(&mut paper, "line", "二").unwrap();
    assert!(says(&again(&paper), 0).contains("wörld 一 ①\nSecond 二"));
    // Each part of a font has a name of its own.
    let objects = paper.objects().values();
    let names = objects.filter_map(|o| o.as_dict().ok()?.get(b"FontName").ok()?.as_name().ok());
    let names: Vec<_> = names.map(|n| &n[..6]).collect();
    let different: std::collections::HashSet<_> = names.iter().collect();
    assert!(names.len() > 2 && different.len() == names.len());
    let why = retype(&mut paper, "Third", "שלום").unwrap_err();
    assert!(why.contains("方向"), "{why}");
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
