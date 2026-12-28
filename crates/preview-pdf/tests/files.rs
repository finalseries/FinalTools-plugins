//! Files of every kind, as they are seen.
#![cfg(windows)]

mod common;

use common::make::{mark, plain, Doc, Lock, CHINESE, OWNER, PASSWORD};
use common::{open, show, Folder, Not, SOON};
use preview_pdf::part::{unlock, Draw, Lost, Page, Said};
use safe_read::{Reason, State, Why};

#[test]
fn pages_come_in_their_order_with_their_size() {
    let folder = Folder::new();
    for packed in [None, Some(7), Some(100)] {
        let mut doc = Doc::new();
        doc.packed = packed;
        let root = doc.marked(40);
        let pdf = open(&folder.file("a.pdf", doc.save(root)));
        assert_eq!(pdf.page(33).unwrap().number(), 33);
        assert_eq!(pdf.page(1).unwrap().number(), 1);
        assert_eq!(pdf.all(), vec![Page::Size(600.0, 800.0); 40]);
        let about = pdf.about();
        assert_eq!((about.total, about.is_damaged), (Some(40), false));
        assert_eq!(pdf.page(40).unwrap().number(), 40);
        assert!(matches!(pdf.page(41), Err(Not::Lost(Lost::Damaged))));
    }
}

#[test]
fn a_page_is_turned_and_cut_as_it_says_or_as_those_it_is_in_say() {
    let folder = Folder::new();
    let mut doc = Doc::new();
    // The upper left corner is red, and the lower right one blue.
    let content = |x: i32, y: i32| {
        let red = format!("1 0 0 rg {x} {} 50 50 re f ", y + 350);
        format!("{red} 0 0 1 rg {} {y} 50 50 re f", x + 250).into_bytes()
    };
    let plain = content(0, 0);
    let all = [
        (plain.clone(), "/MediaBox [0 0 300 400]", ""),
        (plain.clone(), "/MediaBox [0 0 300 400] /Rotate 90", ""),
        (plain.clone(), "/MediaBox [300 400 0 0] /Rotate 180", ""),
        (plain.clone(), "/MediaBox [0 0 300 400] /Rotate -90", ""),
        (
            content(100, 200),
            "/MediaBox [0 0 900 900] /CropBox [100 200 400 600]",
            "",
        ),
        (plain.clone(), "/MediaBox [0 0 300 400] /UserUnit 2", ""),
        (
            content(-50, -60),
            "/MediaBox [-50 -60 250 340] /CropBox [-500 -600 900 900]",
            "",
        ),
    ];
    let (kids, root) = doc.pages(&all, "");
    // One that has everything from two others above it.
    let content = doc.stream("", &plain);
    let (upper, lower, page) = (doc.add(""), doc.add(""), doc.add(""));
    doc.set(
        page,
        format!("<</Type /Page /Parent {lower} 0 R /Contents {content} 0 R>>"),
    );
    let level = "/Type /Pages /Count 1";
    doc.set(
        lower,
        format!("<<{level} /Parent {upper} 0 R /Kids [{page} 0 R] /Rotate 90>>"),
    );
    let own = "/MediaBox [0 0 300 400] /Resources <<>> /Rotate 180";
    doc.set(
        upper,
        format!("<<{level} /Parent 1 0 R /Kids [{lower} 0 R] {own}>>"),
    );
    let list: String = kids.iter().map(|k| format!("{k} 0 R ")).collect();
    doc.set(
        1,
        format!("<</Type /Pages /Count 8 /Kids [{list} {upper} 0 R]>>"),
    );
    let pdf = open(&folder.file("turned.pdf", doc.save(root)));
    let (high, wide) = (Page::Size(300.0, 400.0), Page::Size(400.0, 300.0));
    let large = Page::Size(600.0, 800.0);
    assert_eq!(pdf.all(), [high, wide, high, wide, high, large, high, wide]);
    // Where the red corner is then, clockwise from the upper left one.
    for (n, corner) in [0, 1, 2, 3, 0, 0, 0, 1].into_iter().enumerate() {
        let is_high = [0, 2].contains(&corner);
        let size = if is_high { (150, 200) } else { (200, 150) };
        let sheet = pdf.draw(Draw::all(n as u32, size)).unwrap();
        let (right, bottom) = (size.0 - 10, size.1 - 10);
        let mut corners = [(10, 10), (right, 10), (right, bottom), (10, bottom)];
        corners.rotate_left(corner);
        let dots = corners.map(|(x, y)| sheet.at(x, y));
        assert_eq!(dots, [[0, 0, 255], [255; 3], [255, 0, 0], [255; 3]], "{n}");
    }
}

#[test]
fn a_part_of_a_page_is_the_same_as_in_the_whole_of_it() {
    let folder = Folder::new();
    let pdf = open(&folder.file("a.pdf", plain(200)));
    let size = (3_000, 4_000);
    // More than one band of it.
    let whole = pdf.draw(Draw::all(172, size)).unwrap();
    assert_eq!(whole.number(), 173);
    for at in [(0, 0), (290, 480), (1_000, 3_700)] {
        let area = (700, 290);
        let page = 172;
        let part = pdf
            .draw(Draw {
                page,
                size,
                at,
                area,
            })
            .unwrap();
        for (x, y) in (0..700)
            .step_by(7)
            .flat_map(|x| (0..290).step_by(7).map(move |y| (x, y)))
        {
            let (is, was) = (part.at(x, y), whole.at(x + at.0, y + at.1));
            let near = is.iter().zip(was).all(|(a, b)| a.abs_diff(b) <= 40);
            assert!(near, "{at:?} {x} {y}: {is:?} {was:?}");
        }
    }
    let far = Draw {
        page: 172,
        size: (76_800, 102_400),
        at: (5_100, 97_300),
        area: (2_600, 1_600),
    };
    assert!(pdf.draw(far).unwrap().dark() > 100_000);
}

#[test]
fn a_locked_file_opens_with_either_password_and_says_nothing_before() {
    let folder = Folder::new();
    std::thread::scope(|scope| {
        for (n, lock) in [
            Lock::Rc4,
            Lock::Aes128,
            Lock::Old256,
            Lock::New256,
            Lock::Chinese,
        ]
        .into_iter()
        .enumerate()
        {
            let folder = &folder;
            scope.spawn(move || {
                let mut doc = Doc::new();
                doc.lock = Some(lock);
                // What is in others is locked with them.
                doc.packed = (n % 2 == 1).then_some(5);
                let root = doc.marked(12);
                let path = folder.file(&format!("{n}.pdf"), doc.save(root));
                let password = if lock == Lock::Chinese {
                    CHINESE
                } else {
                    PASSWORD
                };
                for right in [password, OWNER] {
                    let pdf = open(&path);
                    let State::Content(content) = &pdf.shown.view.state else {
                        unreachable!()
                    };
                    let first = Said::from_bytes(&content.parts[0]).unwrap();
                    let most = if n < 2 { 32 } else { 127 };
                    assert_eq!(first, Said::Locked { most }, "{n}");
                    for wrong in ["", "aT0+", "at0+b", "中文密码"] {
                        let said = pdf.ask(unlock(wrong), SOON).unwrap().unwrap().1;
                        assert_eq!(said, Said::Wrong, "{n} {wrong}");
                    }
                    let draw = Draw::all(0, (300, 400));
                    assert_eq!(pdf.draw(draw).err(), Some(Not::Lost(Lost::Damaged)));
                    let said = pdf.ask(unlock(right), SOON).unwrap().unwrap().1;
                    assert!(matches!(said, Said::Pages { .. }), "{n} {right}: {said:?}");
                    assert_eq!(pdf.page(11).unwrap().number(), 11, "{n} {right}");
                    assert_eq!(pdf.all().len(), 12);
                }
            });
        }
    });
}

#[test]
fn a_file_that_takes_more_than_a_password_is_not_opened() {
    let folder = Folder::new();
    for (n, dict) in [
        "/Filter /Some.Certificates /SubFilter /some.kind /V 2 /Length 128 /Recipients [<00>]",
        "/Filter /Some.Thing /V 1",
        "/Filter /Standard /V 9 /R 9 /O <00> /U <00> /P 0",
        "/Filter /Standard /V 5 /R 6 /O <00> /U <00> /P 0",
    ]
    .into_iter()
    .enumerate()
    {
        let mut doc = Doc::new();
        doc.trailer = format!("/Encrypt <<{dict}>>");
        let root = doc.marked(1);
        let shown = show(&folder.file(&format!("{n}.pdf"), doc.save(root)));
        assert_eq!(shown.why(), Some(Why::Protected), "{dict}");
    }
}

#[test]
fn a_page_that_is_broken_is_broken_for_itself() {
    let folder = Folder::new();
    let mut doc = Doc::new();
    let all: Vec<_> = (1..=10).map(|n| (mark(n), "", "")).collect();
    let (kids, root) = doc.pages(&all, "");
    let own = "<</Type /Page /Parent 1 0 R /MediaBox [0 0 600 800]";
    doc.set(kids[2], "(no page at all)");
    doc.set(kids[3], format!("{own} /Contents 999 0 R>>"));
    // Nothing on it, which is no fault.
    doc.set(kids[4], format!("{own}>>"));
    let bad = doc.raw("/Filter /FlateDecode", b"this was never packed");
    doc.set(kids[5], format!("{own} /Contents {bad} 0 R>>"));
    let mut half = common::make::pack(&mark(7).repeat(50));
    half.truncate(half.len() / 2);
    let half = doc.raw("/Filter /FlateDecode", &half);
    doc.set(
        kids[6],
        format!("{own} /Contents {half} 0 R /Resources <<>>>>"),
    );
    let list: String = kids.iter().map(|k| format!("{k} 0 R ")).collect();
    // One that is not there, and one that is there twice.
    let more = format!("888 0 R {} 0 R", kids[0]);
    doc.set(
        1,
        format!("<</Type /Pages /Count 12 /Kids [{list} {more}]>>"),
    );
    let pdf = open(&folder.file("a.pdf", doc.save(root)));
    let pages = pdf.all();
    assert_eq!(pages.len(), 12);
    assert!(pdf.about().is_damaged && pdf.about().total == Some(12));
    for n in 1..=12 {
        let is_lost = [3, 4, 6, 11, 12].contains(&n);
        let known = matches!(pages[n - 1], Page::Lost(_));
        assert_eq!(known, [3, 11, 12].contains(&n), "{n}");
        match pdf.page(n as u32) {
            Ok(sheet) => {
                assert!(!is_lost, "{n}");
                assert_eq!(sheet.drawn.is_unsure, n == 7, "{n}");
                assert!(n == 7 || sheet.number() == if n == 5 { 0 } else { n as u32 });
            }
            Err(not) => assert!(is_lost && not == Not::Lost(Lost::Damaged), "{n}: {not:?}"),
        }
    }
}

#[test]
fn a_file_that_was_cut_off_or_says_wrong_where_things_are_shows_what_is_there() {
    let folder = Folder::new();
    let whole = plain(60);
    // Its end is gone, and with that the way to the pages.
    let cut = open(&folder.file("cut.pdf", &whole[..whole.len() / 2]));
    let pages = cut.all().len() as u32;
    assert!((20..40).contains(&pages), "{pages}");
    assert!(cut.about().is_damaged && cut.about().total.is_none());
    assert_eq!(cut.page(pages).unwrap().number(), pages);
    // Every place is wrong, but all is there.
    let at = memchr::memmem::rfind(&whole, b"xref\n0").unwrap();
    let mut wrong = whole.clone();
    for line in wrong[at + 9 + 20..].chunks_mut(20).take(100) {
        line[..10].copy_from_slice(b"0000000123");
    }
    let wrong = open(&folder.file("wrong.pdf", wrong));
    assert_eq!(wrong.all().len(), 60);
    assert!(!wrong.about().is_damaged && wrong.about().total == Some(60));
    assert_eq!(wrong.page(60).unwrap().number(), 60);
    // Something before it, and something after.
    let around = [&b"HTTP/1.1 200 OK\r\n\r\n"[..], &whole, &[0; 5_000]].concat();
    let around = open(&folder.file("around.pdf", around));
    assert_eq!(around.page(59).unwrap().number(), 59);
    // What is in streams is found there, locked or not.
    for lock in [None, Some(Lock::New256)] {
        let mut doc = Doc::new();
        (doc.packed, doc.lock) = (Some(20), lock);
        let root = doc.marked(30);
        let mut file = doc.save(root);
        let at = memchr::memmem::rfind(&file, b"startxref").unwrap();
        file.truncate(at);
        let pdf = open(&folder.file("streams.pdf", file));
        if lock.is_some() {
            pdf.ask(unlock(PASSWORD), SOON).unwrap().unwrap();
        }
        assert_eq!(pdf.page(29).unwrap().number(), 29);
        assert_eq!(pdf.all().len(), 30);
        assert!(!pdf.about().is_damaged);
    }
}

#[test]
fn a_file_without_any_page_is_damaged() {
    let folder = Folder::new();
    let mut doc = Doc::new();
    let (_, root) = doc.pages(&[], "");
    let none = doc.save(root);
    let mut doc = Doc::new();
    let (kids, root) = doc.pages(&[(mark(1), "", ""), (mark(2), "", "")], "");
    kids.iter().for_each(|k| doc.set(*k, "null"));
    let all = doc.save(root);
    let junk = [b"%PDF-1.7\n", &plain(30)[2_000..2_100]].concat();
    for (n, file) in [none, all, junk, b"%PDF-1.7\n".to_vec()]
        .into_iter()
        .enumerate()
    {
        let shown = show(&folder.file(&format!("{n}.pdf"), file));
        assert_eq!(shown.why(), Some(Why::Failed(Reason::Damaged)), "{n}");
    }
}

#[test]
fn a_page_that_is_too_large_says_how_large_and_so_does_a_picture() {
    let folder = Folder::new();
    let mut doc = Doc::new();
    let row = vec![90; 20_000 * 3];
    let mut packed = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    (0..5_000).for_each(|_| std::io::Write::write_all(&mut packed, &row).unwrap());
    let what = "/Type /XObject /Subtype /Image /Width 20000 /Height 5000 /BitsPerComponent 8 \
                /ColorSpace /DeviceRGB /Filter /FlateDecode";
    let picture = doc.raw(what, &packed.finish().unwrap());
    let used = format!("/XObject <</X {picture} 0 R>>");
    let colors = "[/DeviceN [/A /B /C /D] /DeviceCMYK 9 0 R]";
    let four = doc.raw(
        &format!(
            "/Type /XObject /Subtype /Image /Width 8000 /Height 8000 /BitsPerComponent 8 \
             /ColorSpace {colors} /Filter /FlateDecode"
        ),
        b"",
    );
    let draws = b"q 500 0 0 500 50 50 cm /X Do Q".to_vec();
    let four = format!("/XObject <</X {four} 0 R>>");
    let endless = format!("/MediaBox [0 0 {} 10]", "9".repeat(400));
    let many: Vec<_> = (0..50_001).map(|_| doc.add("0")).collect();
    let many: String = many.iter().map(|n| format!("{n} 0 R ")).collect();
    let all = [
        (mark(1), "/MediaBox [0 0 14400 10]", ""),
        (mark(2), "/MediaBox [0 0 14401 10]", ""),
        (mark(3), "/MediaBox [0 0 10 9000] /UserUnit 2", ""),
        (draws.clone(), "", &used[..]),
        // It could, and does not.
        ([mark(5), b" % /X Do".to_vec()].concat(), "", &used[..]),
        (draws.clone(), "", &four[..]),
        (mark(7), &endless[..], ""),
        (mark(8), "", &format!("/Properties <</P [{many}]>>")[..]),
        (
            b"0 0 1 rg 0 0 100 100 re f".to_vec(),
            "/MediaBox [0 0 50 10000]",
            "",
        ),
    ];
    let (_, root) = doc.pages(&all, "");
    let pdf = open(&folder.file("large.pdf", doc.save(root)));
    let pages = pdf.all();
    assert_eq!(pages[0], Page::Size(14_400.0, 10.0));
    assert_eq!(pages[1], Page::Lost(Lost::Large(14_401.0, 10.0)));
    assert_eq!(pages[2], Page::Lost(Lost::Large(20.0, 18_000.0)));
    assert!(pdf.draw(Draw::all(0, (14_400, 10))).is_ok());
    assert_eq!(pdf.page(4).err(), Some(Not::Lost(Lost::Memory)));
    assert_eq!(pdf.page(5).unwrap().number(), 5);
    assert_eq!(pdf.page(6).err(), Some(Not::Lost(Lost::Memory)));
    assert_eq!(pages[6], Page::Lost(Lost::Damaged));
    // It would be drawn without some of what it needs.
    assert_eq!(pdf.page(8).err(), Some(Not::Lost(Lost::Memory)));
    // Longer than Windows has a sheet for.
    let long = pdf.draw(Draw::all(8, (100, 20_000))).unwrap();
    assert_eq!(long.dots.len(), 100 * 20_000 * 4);
    assert_eq!(long.at(50, 19_900), [255, 0, 0]);
    assert_eq!(long.at(50, 100), [255; 3]);
}

#[test]
fn no_more_than_five_thousand_pages_are_looked_for() {
    let folder = Folder::new();
    for count in [5_000, 5_001] {
        let pdf = open(&folder.file(&format!("{count}.pdf"), plain(count)));
        let began = std::time::Instant::now();
        assert_eq!(pdf.page(5_000).unwrap().number(), 5_000);
        eprintln!("the last one after {:?}", began.elapsed());
        assert_eq!(pdf.all().len(), 5_000);
        assert_eq!(pdf.about().total, Some(count.into()));
        assert!(!pdf.about().is_damaged);
        assert!(pdf.page(5_001).is_err());
    }
}

#[test]
fn notes_and_forms_are_seen_as_they_are_in_the_file() {
    for lock in [
        None,
        Some(Lock::Rc4),
        Some(Lock::Aes128),
        Some(Lock::New256),
    ] {
        notes_and_forms(lock);
    }
}

fn notes_and_forms(lock: Option<Lock>) {
    let folder = Folder::new();
    let mut doc = Doc::new();
    doc.lock = lock;
    let red = doc.stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 100 40]",
        b"1 0 0 rg 0 0 100 40 re f",
    );
    let note = doc.add(format!(
        "<</Type /Annot /Subtype /Square /Rect [60 600 160 640] /AP <</N {red} 0 R>> /F 4>>"
    ));
    let file = doc.add("<</Type /Filespec>>");
    let attached = doc.add(format!(
        "<</Type /Annot /Subtype /FileAttachment /Rect [300 600 330 640] /FS {file} 0 R>>"
    ));
    let number = doc.objects.len() as u32 + 1;
    let field = doc.add(format!(
        "<</Type /Annot /Subtype /Widget /FT /Tx /T {} /V {} /DA {} /Rect [60 500 260 524] /F 4>>",
        doc.text(number, "b"),
        doc.text(number, "SEEN"),
        doc.text(number, "/Helv 20 Tf 0 g"),
    ));
    let mut layer = |name: &str| {
        let name = doc.text(doc.objects.len() as u32 + 1, name);
        doc.add(format!("<</Type /OCG /Name {name}>>"))
    };
    let (on, off) = (layer("On"), layer("Off"));
    let layers = b"/OC /A BDC 0 0 1 rg 300 300 80 40 re f EMC \
                   /OC /B BDC 0 1 0 rg 400 300 80 40 re f EMC";
    let notes = format!("/Annots [{note} 0 R {attached} 0 R {field} 0 R]");
    let layered = format!("/Properties <</A {on} 0 R /B {off} 0 R>>");
    let helvetica = "<</Type /Font /Subtype /Type1 /BaseFont /Helvetica>>";
    let all = [
        (mark(1), "", ""),
        (layers.to_vec(), &notes[..], &layered[..]),
    ];
    // The tree, the font, and two for each page come before the catalog.
    let catalog = doc.objects.len() as u32 + 7;
    let catalog = format!(
        "/AcroForm <</Fields [{field} 0 R] /NeedAppearances true /DA {} \
         /DR <</Font <</Helv {helvetica}>>>>>> /OCProperties <</OCGs [{on} 0 R {off} 0 R] \
         /D <</OFF [{off} 0 R] /ON [{on} 0 R]>>>>",
        doc.text(catalog, "/Helv 0 Tf 0 g")
    );
    let (_, root) = doc.pages(&all, &catalog);
    let pdf = open(&folder.file("notes.pdf", doc.save(root)));
    if lock.is_some() {
        pdf.ask(unlock(PASSWORD), SOON).unwrap().unwrap();
    }
    let sheet = pdf.draw(Draw::all(1, (600, 800))).unwrap();
    assert_eq!(sheet.at(110, 180), [0, 0, 255], "a note");
    assert_eq!(sheet.at(340, 480), [255, 0, 0], "a layer");
    assert_eq!(sheet.at(440, 480), [255; 3], "one that is not to be seen");
    let field = (60..260).flat_map(|x| (276..300).map(move |y| (x, y)));
    assert!(field.filter(|(x, y)| sheet.at(*x, *y)[0] < 128).count() > 50);
    assert!(sheet.drawn.has_files && !sheet.drawn.is_unsure);
    assert!(!pdf.page(1).unwrap().drawn.has_files && !pdf.about().has_files);
}

#[test]
fn a_file_with_others_in_it_and_a_form_of_another_kind_say_so() {
    let folder = Folder::new();
    let made = |catalog: &str| {
        let mut doc = Doc::new();
        let (_, root) = doc.pages(&[(mark(1), "", "")], catalog);
        let pdf = open(&folder.file("a.pdf", doc.save(root)));
        assert_eq!(pdf.page(1).unwrap().number(), 1);
        (pdf.about().has_files, pdf.about().is_dynamic)
    };
    assert_eq!(made(""), (false, false));
    assert_eq!(
        made("/Names <</EmbeddedFiles <</Names [(a) 99 0 R]>>>>"),
        (true, false)
    );
    assert_eq!(
        made("/NeedsRendering true /AcroForm <</Fields [] /XFA (x)>>"),
        (false, true)
    );
    assert_eq!(
        made("/AcroForm <</Fields [9 0 R] /XFA (x)>>"),
        (false, false)
    );
}
