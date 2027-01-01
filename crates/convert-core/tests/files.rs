//! Each kind of file into each other, read again by something else than what made it.
#![cfg(windows)]

#[allow(dead_code)]
#[path = "../../preview-image/tests/common/make.rs"]
mod make;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

use convert_core::{convert, Failed, To, Told};
use lopdf::{dictionary, Dictionary, Document, Object, ObjectId, Stream};
use make::{Dots, Png, BLUE, GREEN, RED, YELLOW};

/// A folder of its own that is gone in the end.
struct Room(PathBuf);

impl Room {
    fn new() -> Room {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("convert-core-{}-{n}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Room(path)
    }

    fn put(&self, name: &str, bytes: impl AsRef<[u8]>) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, bytes).unwrap();
        path
    }

    fn names(&self) -> Vec<String> {
        names(&self.0)
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn names(folder: &Path) -> Vec<String> {
    let all = fs::read_dir(folder).unwrap();
    let mut all: Vec<_> = all
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    all.sort();
    all
}

fn all(files: &[PathBuf], to: To) -> Vec<(usize, Result<PathBuf, Failed>)> {
    let done = Mutex::new(Vec::new());
    convert(files, to, None, &AtomicBool::new(false), &|told| {
        if let Told::Done(d) = told {
            done.lock().unwrap().push((d.file, d.result));
        }
    });
    let mut done = done.into_inner().unwrap();
    done.sort_by_key(|d| d.0);
    done
}

fn made(file: &Path, to: To) -> PathBuf {
    all(&[file.to_owned()], to).remove(0).1.unwrap()
}

fn failed(file: &Path, to: To) -> Failed {
    all(&[file.to_owned()], to).remove(0).1.unwrap_err()
}

fn seen(path: &Path) -> image::RgbaImage {
    image::open(path).unwrap().into_rgba8()
}

fn near(a: [u8; 4], b: [u8; 4]) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 12)
}

/// The four colours of [`Dots::corners`], wherever the middle is.
#[track_caller]
fn has_corners(path: &Path, about: &str) {
    let seen = seen(path);
    let (w, h) = seen.dimensions();
    let at = |x: u32, y: u32| seen.get_pixel(w * x / 8, h * y / 8).0;
    let four = [at(1, 1), at(7, 1), at(1, 7), at(7, 7)];
    let right = four.iter().zip([RED, GREEN, BLUE, YELLOW]);
    assert!(
        right.into_iter().all(|(a, b)| near(*a, b)),
        "{about}: {four:?}"
    );
}

const SIZE: (u32, u32) = (96, 64);

#[test]
fn every_kind_of_picture_becomes_every_other() {
    let room = Room::new();
    let dots = Dots::corners(SIZE);
    let clear = Png {
        clear: true,
        ..Png::default()
    };
    let files = [
        ("a.jpg", make::jpeg(&dots, None)),
        ("b.jpg", make::jpeg_so(&dots, None, None, true)),
        ("c.png", make::png(&dots, Png::default())),
        ("d.png", make::png(&dots, clear)),
        ("e.webp", make::webp(&dots, false, None, None)),
        ("f.webp", make::webp(&dots, true, None, None)),
        ("g.gif", make::gif(&dots, 3, false)),
        ("h.bmp", make::bmp(&dots)),
        ("i.tif", make::tiff(std::slice::from_ref(&dots), None)),
        // By what it is, not by what it says.
        ("j.jpg", make::png(&dots, Png::default())),
    ];
    let files = files.map(|(name, bytes)| room.put(name, bytes));
    for to in [To::Png, To::Jpg, To::Pdf] {
        for (n, result) in all(&files, to) {
            let about = format!("{} to {to:?}", files[n].display());
            let mut result = result.unwrap_or_else(|e| panic!("{about}: {e}"));
            if to == To::Pdf {
                result = made(&result, To::Png);
            } else {
                assert_eq!(seen(&result).dimensions(), SIZE, "{about}");
            }
            has_corners(&result, &about);
        }
    }
}

#[test]
fn the_right_way_up_whichever_way_it_was_held() {
    let room = Room::new();
    let dots = Dots::corners(SIZE);
    for turn in 1..=8 {
        let (stored, notes) = (dots.stored(turn.into()), make::notes(turn));
        let noted = Png {
            notes: Some(&notes),
            ..Png::default()
        };
        let files = [
            ("a.jpg", make::jpeg(&stored, Some(&notes))),
            ("b.png", make::png(&stored, noted)),
            ("c.webp", make::webp(&stored, false, Some(&notes), None)),
            (
                "d.tif",
                make::tiff(std::slice::from_ref(&stored), Some(turn)),
            ),
        ];
        let files = files.map(|(name, bytes)| room.put(&format!("{turn}{name}"), bytes));
        for to in [To::Png, To::Jpg, To::Pdf] {
            for (n, result) in all(&files, to) {
                let about = format!("{turn}, {} to {to:?}", files[n].display());
                let mut result = result.unwrap();
                if to == To::Jpg {
                    // Not turned once more by who looks at it.
                    let again = made(&result, To::Png);
                    assert_eq!(seen(&again).dimensions(), SIZE, "{about}, again");
                }
                if to == To::Pdf {
                    result = made(&result, To::Png);
                    let (w, h) = seen(&result).dimensions();
                    assert!(w > h, "{about}");
                } else {
                    assert_eq!(seen(&result).dimensions(), SIZE, "{about}");
                }
                has_corners(&result, &about);
            }
        }
    }
}

#[test]
fn what_is_seen_through_stays_so_or_is_white() {
    let room = Room::new();
    let dots = Dots::new(SIZE, |x, _| match x / 32 {
        0 => [220, 30, 40, 0],
        1 => [200, 0, 0, 128],
        _ => RED,
    });
    let how = Png {
        clear: true,
        ..Png::default()
    };
    let file = room.put("a.png", make::png(&dots, how));
    let webp = room.put("b.webp", make::webp(&dots, true, None, None));
    let kept = seen(&made(&webp, To::Png));
    assert_eq!(kept.get_pixel(5, 5).0[3], 0);
    assert!(near(kept.get_pixel(40, 5).0, [200, 0, 0, 128]));
    let on_white = [[255; 4], [227, 127, 127, 255], RED];
    let jpg = seen(&made(&file, To::Jpg));
    let pdf = seen(&made(&made(&file, To::Pdf), To::Png));
    for (what, seen) in [("jpg", jpg), ("pdf", pdf)] {
        for (n, right) in on_white.into_iter().enumerate() {
            let x = (2 * n as u32 + 1) * seen.width() / 6;
            let is = seen.get_pixel(x, seen.height() / 2).0;
            assert!(near(is, right), "{what} {n}: {is:?}");
        }
    }
}

#[test]
fn several_pages_become_a_folder() {
    let room = Room::new();
    let pages = vec![
        Dots::corners(SIZE),
        Dots::new(SIZE, |_, _| BLUE),
        Dots::corners(SIZE),
    ];
    let file = room.put("scan.tif", make::tiff(&pages, None));
    fs::create_dir(room.0.join("scan")).unwrap();
    let folder = made(&file, To::Png);
    assert_eq!(folder, room.0.join("scan (1)"));
    assert_eq!(names(&folder), ["scan-1.png", "scan-2.png", "scan-3.png"]);
    assert!(near(
        seen(&folder.join("scan-2.png")).get_pixel(9, 9).0,
        BLUE
    ));
    let pdf = made(&file, To::Pdf);
    assert_eq!(Document::load(&pdf).unwrap().get_pages().len(), 3);
}

#[test]
fn nothing_that_is_there_is_replaced() {
    let room = Room::new();
    let file = room.put("a.png", make::png(&Dots::corners(SIZE), Png::default()));
    room.put("a.jpg", "mine");
    fs::create_dir(room.0.join("a (1).jpg")).unwrap();
    assert_eq!(made(&file, To::Jpg), room.0.join("a (2).jpg"));
    assert_eq!(made(&file, To::Png), room.0.join("a (1).png"));
    assert_eq!(fs::read(room.0.join("a.jpg")).unwrap(), b"mine");
    assert_eq!(
        room.names(),
        ["a (1).jpg", "a (1).png", "a (2).jpg", "a.jpg", "a.png"]
    );
    // Two at once that come to one name.
    let two = [file, room.put("a.bmp", make::bmp(&Dots::corners(SIZE)))];
    let mut both: Vec<_> = all(&two, To::Pdf)
        .into_iter()
        .map(|(_, r)| r.unwrap())
        .collect();
    both.sort();
    assert_eq!(both, [room.0.join("a (1).pdf"), room.0.join("a.pdf")]);
}

#[test]
fn what_is_from_the_internet_stays_so() {
    let room = Room::new();
    let file = room.put("a.png", make::png(&Dots::corners(SIZE), Png::default()));
    let zone = |p: &Path| PathBuf::from(format!("{}:Zone.Identifier", p.display()));
    let said = "[ZoneTransfer]\r\nZoneId=3\r\n";
    if fs::write(zone(&file), said).is_err() {
        return;
    }
    let result = made(&file, To::Jpg);
    assert_eq!(fs::read_to_string(zone(&result)).unwrap(), said);
    // Of many it is enough that one is.
    let own = room.put("0.png", make::png(&Dots::corners(SIZE), Png::default()));
    let near = room.put("1.png", make::png(&Dots::corners(SIZE), Png::default()));
    fs::write(zone(&near), "[ZoneTransfer]\r\nZoneId=1\r\n").unwrap();
    let done = all(&[own, near, file], To::OnePdf);
    let result = done[0].1.as_ref().unwrap();
    assert_eq!(fs::read_to_string(zone(result)).unwrap(), said);
}

#[test]
fn what_has_the_name_of_an_unfinished_one_stays() {
    let room = Room::new();
    let file = room.put("a.png", make::png(&Dots::corners(SIZE), Png::default()));
    let old = format!("~a.{}-0.part", std::process::id());
    room.put(&old, "mine");
    assert_eq!(made(&file, To::Jpg), room.0.join("a.jpg"));
    let bad = room.put("a.webp", "RIFF");
    failed(&bad, To::Jpg);
    assert_eq!(room.names(), ["a.jpg", "a.png", "a.webp", &old]);
    assert_eq!(fs::read(room.0.join(&old)).unwrap(), b"mine");
}

#[test]
fn what_is_not_whole_fails_and_leaves_nothing() {
    let room = Room::new();
    let dots = Dots::corners(SIZE);
    let cut = |mut bytes: Vec<u8>| {
        bytes.truncate(bytes.len() * 2 / 3);
        bytes
    };
    let pages = vec![dots.clone(); 3];
    let files = [
        room.put("a.jpg", cut(make::jpeg(&dots, None))),
        room.put("b.png", cut(make::png(&dots, Png::default()))),
        room.put("c.webp", cut(make::webp(&dots, false, None, None))),
        room.put("d.gif", cut(make::gif(&dots, 1, false))),
        room.put("e.tif", cut(make::tiff(&pages, None))),
        room.put("f.pdf", "%PDF-1.7\nnothing"),
        room.put("g.png", "text"),
        room.put("h.jpg", ""),
    ];
    let before = room.names();
    for to in [To::Jpg, To::Png, To::Pdf, To::Pages] {
        for (n, result) in all(&files, to) {
            let why = result.expect_err(&format!("{} to {to:?}", files[n].display()));
            let right = match n {
                6 | 7 => matches!(why, Failed::Unknown),
                _ => matches!(why, Failed::Damaged),
            };
            assert!(right, "{} to {to:?}: {why:?}", files[n].display());
        }
        assert_eq!(room.names(), before, "{to:?}");
    }
    assert!(matches!(
        failed(&room.0.join("none.png"), To::Jpg),
        Failed::File(_)
    ));
    let good = room.put("i.bmp", make::bmp(&dots));
    let done = all(&[good, files[0].clone()], To::OnePdf);
    assert!(matches!(done[..], [(1, Err(Failed::Damaged))]));
    assert_eq!(room.names().len(), before.len() + 1);
}

#[test]
fn cancelled_in_the_middle_leaves_nothing() {
    let room = Room::new();
    // So many that it is not done before this is awake again on a busy computer.
    let pages = vec![Dots::corners(SIZE); 1000];
    let file = room.put("scan.tif", make::tiff(&pages, None));
    let cancel = AtomicBool::new(false);
    let done = Mutex::new(Vec::new());
    std::thread::scope(|all| {
        all.spawn(|| {
            convert(&[file], To::Png, None, &cancel, &|told| {
                if let Told::Done(d) = told {
                    done.lock().unwrap().push(d);
                }
            });
        });
        let folder = room.0.join("scan");
        while !folder.join("scan-0002.png").exists() {
            assert!(done.lock().unwrap().is_empty(), "it was too fast to see");
            std::hint::spin_loop();
        }
        cancel.store(true, Ordering::Relaxed);
    });
    let done = done.into_inner().unwrap();
    assert!(matches!(done[0].result, Err(Failed::Cancelled)));
    assert_eq!(room.names(), ["scan.tif"]);
}

/// Camera, day, and where it was.
fn notes() -> Vec<u8> {
    let mut notes = b"II\x2A\0\x08\0\0\0\x03\0".to_vec();
    let entry = |to: &mut Vec<u8>, tag: u16, kind: u16, count: u32, value: u32| {
        to.extend(tag.to_le_bytes());
        to.extend(kind.to_le_bytes());
        to.extend(count.to_le_bytes());
        to.extend(value.to_le_bytes());
    };
    let (exif, gps) = (8 + 2 + 36 + 4 + 8, 8 + 2 + 36 + 4 + 8 + 2 + 12 + 4 + 20);
    entry(&mut notes, 271, 2, 8, 50);
    entry(&mut notes, 34_665, 4, 1, exif);
    entry(&mut notes, 34_853, 4, 1, gps);
    notes.extend([0; 4]);
    notes.extend(b"Kamera1\0");
    notes.extend([1, 0]);
    entry(&mut notes, 36_867, 2, 20, exif + 18);
    notes.extend([0; 4]);
    notes.extend(b"2026:12:30 12:00:00\0");
    notes.extend([1, 0]);
    entry(&mut notes, 1, 2, 2, u32::from_le_bytes(*b"N\0\0\0"));
    notes.extend([0; 4]);
    notes
}

#[test]
fn a_photo_keeps_its_day_and_a_pdf_does_not_tell_where_it_was() {
    let room = Room::new();
    let dots = Dots::corners(SIZE);
    let has = |path: &Path, what: &[u8]| {
        let bytes = fs::read(path).unwrap();
        bytes.windows(what.len()).any(|w| w == what)
    };
    let photo = make::jpeg(&dots, Some(&notes()));
    let file = room.put("a.jpg", &photo);
    let again = made(&file, To::Jpg);
    for what in ["Kamera1", "2026:12:30 12:00:00"] {
        assert!(has(&again, what.as_bytes()), "{what}");
    }
    let pdf = made(&file, To::Pdf);
    assert!(!has(&pdf, b"Kamera1"));
    // All that is seen is as it was.
    let start = photo.windows(2).position(|w| w == [0xFF, 0xDB]).unwrap();
    assert!(has(&pdf, &photo[start..]));

    // One for print is made anew, and tells no more.
    let mut photo = Vec::new();
    let mut encoder = jpeg_encoder::Encoder::new(&mut photo, 90);
    let exif = [b"Exif\0\0", &notes()[..]].concat();
    encoder.add_app_segment(1, exif).unwrap();
    let inks = [40_u8, 90, 200, 10].repeat(64 * 64);
    encoder
        .encode(&inks, 64, 64, jpeg_encoder::ColorType::Cmyk)
        .unwrap();
    let file = room.put("print.jpg", &photo);
    assert!(has(&made(&file, To::Jpg), b"Kamera1"));
    let pdf = made(&file, To::Pdf);
    assert!(has(&pdf, b"DCTDecode") && !has(&pdf, b"Kamera1") && !has(&pdf, b"2026:12:30"));
}

#[test]
fn colours_keep_what_says_how_they_are_meant() {
    let room = Room::new();
    let system = std::env::var("SystemRoot").unwrap();
    let srgb = format!("{system}/System32/spool/drivers/color/sRGB Color Space Profile.icm");
    let Ok(icc) = fs::read(srgb) else {
        return;
    };
    let dots = Dots::corners(SIZE);
    let how = Png {
        icc: Some(&icc),
        ..Png::default()
    };
    let files = [
        room.put("a.jpg", make::jpeg_so(&dots, None, Some(&icc), false)),
        room.put("b.png", make::png(&dots, how)),
        room.put("c.webp", make::webp(&dots, false, None, Some(&icc))),
        room.put(
            "d.tif",
            make::tiff_so(std::slice::from_ref(&dots), None, Some(&icc)),
        ),
    ];
    for to in [To::Jpg, To::Png] {
        for (n, result) in all(&files, to) {
            use image::ImageDecoder;
            let file = fs::File::open(result.unwrap()).unwrap();
            let reader = image::ImageReader::new(std::io::BufReader::new(file));
            let reader = reader.with_guessed_format().unwrap();
            let kept = reader.into_decoder().unwrap().icc_profile().unwrap();
            assert!(kept.as_deref() == Some(&icc), "{n} {to:?}");
        }
    }
    for (n, result) in all(&files, To::Pdf) {
        let doc = Document::load(result.unwrap()).unwrap();
        let mut streams = doc.objects.values().filter_map(|o| o.as_stream().ok());
        let kept = streams.find(|s| s.dict.has(b"N")).unwrap();
        assert!(kept.get_plain_content().unwrap() == icc, "{n}");
    }
}

#[test]
fn photos_of_phones_are_read_where_windows_can() {
    let room = Room::new();
    let samples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../preview-image/samples");
    for name in ["small.heic", "small.avif"] {
        let file = room.put(name, fs::read(samples.join(name)).unwrap());
        match all(std::slice::from_ref(&file), To::Jpg).remove(0).1 {
            Ok(path) => {
                assert!(seen(&path).width() > 1);
                made(&made(&file, To::Pdf), To::Png);
                println!("{name} was read");
            }
            Err(Failed::Unknown) => println!("no decoder for {name} on this computer"),
            Err(why) => panic!("{name}: {why}"),
        }
    }
}

/// Pages of a size each, with a number on them, all kinds of things that lead from one to the other, and most of it above
/// them where it is for all.
fn paper(name: &str, count: usize) -> Document {
    let mut doc = Document::new();
    let (root, tree) = (doc.new_object_id(), doc.new_object_id());
    let font = doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
    });
    let ids: Vec<ObjectId> = (0..count).map(|_| doc.new_object_id()).collect();
    let layer = doc.add_object(dictionary! {
        "Type" => "OCG", "Name" => Object::string_literal(name),
    });
    let field = doc.add_object(dictionary! {
        "Type" => "Annot", "Subtype" => "Widget", "FT" => "Tx",
        "T" => Object::string_literal("Name"), "V" => Object::string_literal(name),
        "Rect" => vec![10.into(), 10.into(), 90.into(), 30.into()], "P" => ids[0],
    });
    let signed = doc.add_object(dictionary! {
        "Type" => "Annot", "Subtype" => "Widget", "FT" => "Sig",
        "T" => Object::string_literal(format!("Signed {name}")),
        "V" => dictionary! { "Type" => "Sig" },
        "Rect" => vec![0.into(); 4], "P" => ids[0],
    });
    for (n, id) in ids.iter().enumerate() {
        let text = format!("BT /F 20 Tf 20 50 Td ({name} {}) Tj ET", n + 1);
        let text = doc.add_object(Stream::new(Dictionary::new(), text.into_bytes()));
        // To the next page, by its name and by itself.
        let next = ids[(n + 1) % count];
        let by_name = doc.add_object(dictionary! {
            "Type" => "Annot", "Subtype" => "Link", "Rect" => vec![0.into(); 4],
            "A" => dictionary! { "S" => "GoTo", "D" => Object::string_literal("next") },
        });
        let mut notes = vec![
            by_name.into(),
            dictionary! {
                "Type" => "Annot", "Subtype" => "Link", "Rect" => vec![0.into(); 4],
                "Dest" => vec![next.into(), "Fit".into()],
            }
            .into(),
        ];
        if n == 0 {
            notes.extend([field.into(), signed.into()]);
        }
        doc.set_object(
            *id,
            dictionary! {
                "Type" => "Page", "Parent" => tree, "Contents" => text, "Annots" => notes,
                "StructParents" => n as i64,
            },
        );
    }
    let kids: Vec<Object> = ids.iter().map(|id| (*id).into()).collect();
    doc.set_object(
        tree,
        dictionary! {
            "Type" => "Pages", "Kids" => kids, "Count" => count as i64,
            "MediaBox" => vec![0.into(), 0.into(), 200.into(), 100.into()],
            "Rotate" => 90,
            "Resources" => dictionary! { "Font" => dictionary! { "F" => font } },
        },
    );
    let (marks, one, two) = (
        doc.new_object_id(),
        doc.new_object_id(),
        doc.new_object_id(),
    );
    doc.set_object(
        marks,
        dictionary! { "First" => one, "Last" => one, "Count" => 1 },
    );
    doc.set_object(
        one,
        dictionary! {
            "Title" => Object::string_literal("Part"), "Parent" => marks,
            "Dest" => Object::string_literal("next"), "First" => two, "Last" => two, "Count" => 1,
            // In a circle: whoever follows it for ever, hangs.
            "Next" => one,
        },
    );
    doc.set_object(
        two,
        dictionary! {
            "Title" => Object::string_literal("Below"), "Parent" => one,
            "A" => dictionary! { "S" => "GoTo", "D" => vec![ids[0].into(), "Fit".into()] },
        },
    );
    let last = vec![ids[count - 1].into(), "Fit".into()];
    let names = doc.add_object(dictionary! {
        "Names" => vec![Object::string_literal("next"), dictionary! { "D" => last }.into()],
    });
    doc.set_object(
        root,
        dictionary! {
            "Type" => "Catalog", "Pages" => tree, "Outlines" => marks,
            "Names" => dictionary! { "Dests" => dictionary! { "Kids" => vec![names.into()] } },
            "AcroForm" => dictionary! {
                "Fields" => vec![field.into(), signed.into()],
                "DR" => dictionary! { "Font" => dictionary! { "Helv" => font } },
                "DA" => Object::string_literal("/Helv 0 Tf"), "SigFlags" => 3,
            },
            "OCProperties" => dictionary! {
                "OCGs" => vec![layer.into()],
                "D" => dictionary! { "BaseState" => "OFF" },
            },
        },
    );
    doc.trailer.set("Root", root);
    doc
}

fn save(room: &Room, name: &str, mut doc: Document) -> PathBuf {
    let path = room.0.join(name);
    doc.save(&path).unwrap();
    path
}

fn text(doc: &Document, page: ObjectId) -> String {
    String::from_utf8(doc.get_page_content(page)).unwrap()
}

/// Nothing leads to what is not there.
#[track_caller]
fn is_sound(doc: &Document) {
    fn look(doc: &Document, object: &Object) {
        match object {
            Object::Reference(id) => assert!(doc.has_object(*id), "{id:?} is not there"),
            Object::Array(all) => all.iter().for_each(|o| look(doc, o)),
            Object::Dictionary(d) => d.iter().for_each(|(_, o)| look(doc, o)),
            Object::Stream(s) => s.dict.iter().for_each(|(_, o)| look(doc, o)),
            _ => {}
        }
    }
    doc.objects.values().for_each(|o| look(doc, o));
}

#[test]
fn many_become_one_with_all_that_is_in_them() {
    let room = Room::new();
    let files = [
        save(&room, "One.pdf", paper("One", 2)),
        room.put(
            "Zwei Übersicht.png",
            make::png(&Dots::corners(SIZE), Png::default()),
        ),
        save(&room, "Three.pdf", paper("Three", 3)),
    ];
    let done = all(&files, To::OnePdf);
    assert_eq!(done.len(), 1);
    let path = done[0].1.as_ref().unwrap();
    assert_eq!(path, &room.0.join("One (1).pdf"));
    let doc = Document::load(path).unwrap();
    is_sound(&doc);
    let pages: Vec<_> = doc.page_iter().collect();
    assert_eq!(pages.len(), 6);
    for (n, says) in [(0, "One 1"), (1, "One 2"), (3, "Three 1"), (5, "Three 3")] {
        assert!(text(&doc, pages[n]).contains(says), "{says}");
        let page = doc.get_dictionary(pages[n]).unwrap();
        assert_eq!(page.get(b"Rotate").unwrap().as_i64().unwrap(), 90);
        assert!(page.has(b"Resources") && page.has(b"MediaBox") && !page.has(b"StructParents"));
    }
    // Links lead to where they led, and none by a name both files have.
    for (page, by_name, next) in [(0, 1, 1), (1, 1, 0), (3, 5, 4), (5, 5, 3)] {
        let notes = doc.get_page_annotations(pages[page]).unwrap();
        let first = |o: &Object| o.as_array().unwrap()[0].as_reference().unwrap();
        let action = notes[0].get(b"A").unwrap().as_dict().unwrap();
        assert_eq!(first(action.get(b"D").unwrap()), pages[by_name]);
        assert_eq!(first(notes[1].get(b"Dest").unwrap()), pages[next]);
    }
    let root = doc.catalog().unwrap();
    let at = |d: &Dictionary, key: &str| {
        let value = d.get_deref(key.as_bytes(), &doc).unwrap();
        value.as_dict().unwrap().clone()
    };
    let title = |d: &Dictionary| lopdf::decode_text_string(d.get(b"Title").unwrap()).unwrap();
    let marks = at(root, "Outlines");
    let first = at(&marks, "First");
    let second = at(&first, "Next");
    let third = at(&second, "Next");
    assert_eq!(
        [&first, &second, &third].map(title),
        ["One", "Zwei Übersicht", "Three"]
    );
    let to = second.get(b"Dest").unwrap().as_array().unwrap();
    assert_eq!(to[0].as_reference().unwrap(), pages[2]);
    assert!(!third.has(b"Next") && !second.has(b"First"));
    let part = at(&third, "First");
    assert_eq!(
        (title(&part), title(&at(&part, "First"))),
        ("Part".into(), "Below".into())
    );
    let to = part.get(b"Dest").unwrap().as_array().unwrap();
    assert_eq!(to[0].as_reference().unwrap(), pages[5]);

    let form = at(root, "AcroForm");
    let fields = form.get(b"Fields").unwrap().as_array().unwrap();
    let fields = fields.iter().map(|f| {
        let field = doc.get_dictionary(f.as_reference().unwrap()).unwrap();
        let name = field.get(b"T").unwrap().as_str().unwrap();
        (String::from_utf8_lossy(name).into_owned(), field.has(b"V"))
    });
    let right = [
        ("Name", true),
        ("Signed One", false),
        ("2-Name", true),
        ("Signed Three", false),
    ];
    assert_eq!(
        fields.collect::<Vec<_>>(),
        right.map(|(n, v)| (n.to_string(), v))
    );
    assert!(!form.has(b"SigFlags") && at(&form, "DR").has(b"Font"));
    let layers = at(root, "OCProperties");
    let off = at(&layers, "D")
        .get(b"OFF")
        .unwrap()
        .as_array()
        .unwrap()
        .len();
    assert_eq!(
        (layers.get(b"OCGs").unwrap().as_array().unwrap().len(), off),
        (2, 2)
    );
}

#[test]
fn each_page_becomes_a_file() {
    let room = Room::new();
    let file = save(&room, "Paper.pdf", paper("Paper", 12));
    let folder = made(&file, To::Pages);
    let names = names(&folder);
    assert_eq!((names.len(), names[0].as_str()), (12, "Paper-01.pdf"));
    let doc = Document::load(folder.join("Paper-01.pdf")).unwrap();
    is_sound(&doc);
    let page = doc.page_iter().next().unwrap();
    assert!(text(&doc, page).contains("Paper 1)"));
    let notes = doc.get_page_annotations(page).unwrap();
    // It is not there any more.
    assert!(notes[1].get(b"Dest").unwrap().as_array().unwrap()[0].is_null());
    assert!(doc.catalog().unwrap().has(b"AcroForm"));
    // None of the others came along unseen.
    let of_kind = |kind: &[u8]| {
        let all = doc.objects.values().filter_map(|o| o.as_dict().ok());
        all.filter(|d| d.has_type(kind)).count()
    };
    assert_eq!((of_kind(b"Page"), of_kind(b"Pages")), (1, 1));
}

/// Two pages with one field each, both below one that has no place of its own.
fn form(name: &str) -> Document {
    let mut doc = paper(name, 2);
    let pages: Vec<_> = doc.page_iter().collect();
    let above = doc.new_object_id();
    let group = doc.new_object_id();
    let mut show = |field: Dictionary, n: usize| -> Object {
        let id = doc.add_object(field);
        let page = doc.get_dictionary_mut(pages[n]).unwrap();
        let notes = page.get_mut(b"Annots").unwrap().as_array_mut().unwrap();
        notes.push(id.into());
        id.into()
    };
    let kids: Vec<Object> = (0..2)
        .map(|n| {
            let field = dictionary! {
                "Type" => "Annot", "Subtype" => "Widget", "FT" => "Tx", "Parent" => above,
                "T" => Object::string_literal(format!("part{n}")),
                "V" => Object::string_literal(format!("secret{n}")),
                "Rect" => vec![10.into(), 10.into(), 90.into(), 30.into()], "P" => pages[n],
            };
            show(field, n)
        })
        .collect();
    let buttons: Vec<Object> = (0..2)
        .map(|n| {
            let button = dictionary! {
                "Type" => "Annot", "Subtype" => "Widget", "Parent" => group,
                "Rect" => vec![10.into(), 40.into(), 20.into(), 50.into()], "P" => pages[n],
            };
            show(button, n)
        })
        .collect();
    // Its name is somewhere else.
    let called = doc.add_object(Object::string_literal(format!("Group {name}")));
    let stand_for = ["one", "two"].map(Object::string_literal).to_vec();
    doc.set_object(
        group,
        dictionary! { "FT" => "Btn", "Ff" => 1 << 15, "T" => called, "Kids" => buttons, "Opt" => stand_for },
    );
    doc.set_object(
        above,
        dictionary! { "T" => Object::string_literal("2-Name"), "Kids" => kids },
    );
    // A font may be called anything.
    let root = doc.catalog().unwrap().get(b"Pages").unwrap();
    let root = root.as_reference().unwrap();
    let tree = doc.get_dictionary_mut(root).unwrap();
    let fonts = tree.get_mut(b"Resources").unwrap().as_dict_mut().unwrap();
    let fonts = fonts.get_mut(b"Font").unwrap().as_dict_mut().unwrap();
    let font = fonts.get(b"F").unwrap().clone();
    fonts.set("Dest", font);
    doc
}

#[test]
fn a_page_does_not_tell_what_was_filled_in_on_others() {
    let room = Room::new();
    let folder = made(&save(&room, "Form.pdf", form("Form")), To::Pages);
    for (n, other) in [(0, 1), (1, 0)] {
        let doc = Document::load(folder.join(format!("Form-{}.pdf", n + 1))).unwrap();
        is_sound(&doc);
        let has = |what: String| {
            let mut all = doc.objects.values().filter_map(|o| o.as_dict().ok());
            all.any(|d| {
                d.get(b"V")
                    .is_ok_and(|v| v.as_str().is_ok_and(|v| v == what.as_bytes()))
            })
        };
        assert!(has(format!("secret{n}")) && !has(format!("secret{other}")));
        let mut above = doc.objects.values().filter_map(|o| o.as_dict().ok());
        let above = above.find(|d| d.has(b"T") && d.has(b"Kids") && !d.has(b"Opt"));
        let kids = above.unwrap().get(b"Kids").unwrap();
        assert_eq!(kids.as_array().unwrap().len(), 1);
        let mut group = doc.objects.values().filter_map(|o| o.as_dict().ok());
        let group = group.find(|d| d.has(b"Opt")).unwrap();
        assert_eq!(group.get(b"Kids").unwrap().as_array().unwrap().len(), 1);
        let right = vec![Object::string_literal(["one", "two"][n])];
        assert_eq!(group.get(b"Opt").unwrap().as_array().unwrap(), &right);
        let page = doc.page_iter().next().unwrap();
        let fonts = doc.get_page_fonts(page).unwrap();
        assert!(fonts[&b"Dest"[..]].has(b"BaseFont"));
    }
}

#[test]
fn no_two_fields_have_one_name() {
    let room = Room::new();
    let files = ["a.pdf", "b.pdf"].map(|name| save(&room, name, form(name)));
    let done = all(&files, To::OnePdf);
    let doc = Document::load(done[0].1.as_ref().unwrap()).unwrap();
    is_sound(&doc);
    let form = doc.catalog().unwrap().get_deref(b"AcroForm", &doc).unwrap();
    let fields = form.as_dict().unwrap().get(b"Fields").unwrap();
    let mut names: Vec<_> = fields
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            let field = doc.get_dictionary(f.as_reference().unwrap()).unwrap();
            lopdf::decode_text_string(field.get_deref(b"T", &doc).unwrap()).unwrap()
        })
        .collect();
    assert_eq!(names.len(), 8);
    for name in ["Group a.pdf", "Group b.pdf"] {
        assert!(names.iter().any(|n| n == name), "{names:?}");
    }
    names.sort();
    names.dedup();
    assert_eq!(names.len(), 8, "{names:?}");
}

#[test]
fn pages_are_drawn_large_enough_to_print() {
    let room = Room::new();
    let file = save(&room, "Paper.pdf", paper("Paper", 2));
    let folder = made(&file, To::Png);
    let one = seen(&folder.join("Paper-1.png"));
    // 200 by 100 points, turned, with 200 dots for an inch.
    let is_so = |of: &image::RgbaImage| {
        let (w, h) = of.dimensions();
        // Windows counts in units of the screen, which are not always whole dots.
        assert!(w.abs_diff(278) <= 2 && h.abs_diff(556) <= 2, "{w} {h}");
    };
    is_so(&one);
    assert!(one.pixels().any(|p| p.0[0] < 60));
    assert_eq!(one.get_pixel(0, 0).0, [255; 4]);
    is_so(&seen(&made(&file, To::Jpg).join("Paper-2.jpg")));
}

#[test]
fn a_locked_pdf_says_so() {
    use lopdf::encryption::{EncryptionState, EncryptionVersion, Permissions};
    let room = Room::new();
    let lock = |name: &str, password: &str| {
        let mut doc = paper("Locked", 2);
        let id = || Object::string_literal("0123456789abcdef");
        doc.trailer.set("ID", vec![id(), id()]);
        let version = EncryptionVersion::V2 {
            document: &doc,
            owner_password: "owner",
            user_password: password,
            key_length: 128,
            permissions: Permissions::all(),
        };
        let state = EncryptionState::try_from(version).unwrap();
        doc.encrypt(&state).unwrap();
        save(&room, name, doc)
    };
    let locked = lock("locked.pdf", "secret");
    for to in [To::Png, To::Jpg, To::Pages] {
        let why = failed(&locked, to);
        assert!(matches!(why, Failed::Locked), "{to:?}: {why:?}");
    }
    // It only forbids things, and opens for everyone.
    let open = lock("open.pdf", "");
    let folder = made(&open, To::Pages);
    let doc = Document::load(folder.join("open-2.pdf")).unwrap();
    assert!(!doc.was_encrypted());
    assert!(text(&doc, doc.page_iter().next().unwrap()).contains("Locked 2"));
    made(&open, To::Png);
}

const ZONE: &str = "[ZoneTransfer]\r\nZoneId=3\r\n";
const NOTES: &str = "---\ntitle: x\n---\n\n# 标题\n\n**粗**的一段，[链接](https://a.b/c)。\n\n- 甲\n- 乙\n\n| a | b |\n| - | - |\n| 1 | 2 |\n\n![红](图%201.png)\n";

/// What a Word file says, in words alone.
fn said(path: &Path) -> String {
    let editor = documents::word::Editor::open(fs::read(path).unwrap().into()).unwrap();
    documents::plain::make(&documents::blocks::of_word(&editor))
}

#[test]
fn markdown_becomes_word_a_page_and_text() {
    let room = Room::new();
    room.put("图 1.png", make::png(&Dots::corners(SIZE), Png::default()));
    let notes = room.put("笔记.md", NOTES);
    let word = made(&notes, To::Word);
    assert_eq!(word, room.0.join("笔记.docx"));
    let words = said(&word);
    for part in ["标题", "粗的一段", "- 甲", "1\t2", "[图片]"] {
        assert!(words.contains(part), "{part}\n{words}");
    }
    assert!(!words.contains("title"));
    let page = fs::read_to_string(made(&notes, To::Html)).unwrap();
    assert!(page.contains("<h1>标题</h1>") && page.contains("<title>笔记</title>"));
    // It is one file.
    assert!(page.contains("src=\"data:image/png;base64,"));
    let text = fs::read_to_string(made(&notes, To::Text)).unwrap();
    assert!(text.starts_with("标题\r\n") && text.contains("（https://a.b/c）"));
    assert_eq!(fs::read_to_string(&notes).unwrap(), NOTES);
    let names = ["图 1.png", "笔记.docx", "笔记.html", "笔记.md", "笔记.txt"];
    assert_eq!(room.names(), names);
}

#[test]
fn a_word_file_becomes_markdown_with_its_pictures_beside_it() {
    let room = Room::new();
    let red = room.put("图 1.png", make::png(&Dots::corners(SIZE), Png::default()));
    let word = made(&room.put("笔 记.md", NOTES), To::Word);
    fs::remove_file(red).unwrap();
    fs::remove_file(room.0.join("笔 记.md")).unwrap();
    // Somebody has a folder of that name.
    fs::create_dir(room.0.join("笔 记.files")).unwrap();
    fs::write(format!("{}:Zone.Identifier", word.display()), ZONE).unwrap();
    let text = fs::read_to_string(made(&word, To::Markdown)).unwrap();
    for part in [
        "# 标题\n",
        "**粗**的一段，[链接](https://a.b/c)",
        "- 甲\n- 乙\n",
    ] {
        assert!(text.contains(part), "{part}\n{text}");
    }
    let picture = room.0.join("笔 记.files (1)/1.png");
    assert!(text.contains("](笔%20记.files%20%281%29/1.png)"), "{text}");
    has_corners(&picture, "of the Word file");
    let zone = fs::read_to_string(format!("{}:Zone.Identifier", picture.display())).unwrap();
    assert_eq!(zone, ZONE);
    assert_eq!(names(&room.0.join("笔 记.files")).len(), 0);
    // And back: the picture is found where it leads.
    let page = made(&room.0.join("笔 记.md"), To::Html);
    assert!(fs::read_to_string(page).unwrap().contains("data:image/png"));
}

#[test]
fn text_becomes_word_in_whatever_it_is_written() {
    let room = Room::new();
    let gbk: &[u8] =
        b"\xd6\xd0\xce\xc4\xb5\xc4\xd2\xbb\xb6\xce\xce\xc4\xd7\xd6\r\n\xb5\xda\xb6\xfe\xd0\xd0\r\n";
    let words = said(&made(&room.put("旧.txt", gbk), To::Word));
    assert_eq!(words, "中文的一段文字\n第二行\n");
    assert_eq!(said(&made(&room.put("空.txt", ""), To::Word)), "");
    let page = made(&room.put("a.txt", "a <b>\n"), To::Html);
    assert!(fs::read_to_string(page).unwrap().contains("a &lt;b&gt;"));
}

#[test]
fn what_is_no_document_says_so_and_leaves_nothing() {
    let room = Room::new();
    let no_text = room.put("a.txt", b"\0\x01\x02\0\xff");
    assert!(matches!(failed(&no_text, To::Word), Failed::Unknown));
    let locked = room.put("b.docx", [0xD0, 0xCF, 0x11, 0xE0, 0, 0]);
    match failed(&locked, To::Markdown) {
        Failed::Told(why) => assert!(why.contains("密码"), "{why}"),
        other => panic!("{other:?}"),
    }
    let broken = room.put("c.docx", "PK");
    assert!(matches!(failed(&broken, To::Text), Failed::Told(_)));
    // What it cannot become it does not become.
    let word = room.put("d.docx", "PK");
    assert!(matches!(failed(&word, To::Mp4), Failed::NoFfmpeg));
    assert_eq!(room.names(), ["a.txt", "b.docx", "c.docx", "d.docx"]);
}

#[test]
fn a_picture_in_another_size_is_beside_it_and_of_its_kind() {
    let room = Room::new();
    let dots = Dots::corners(SIZE);
    let clear = Png {
        clear: true,
        ..Png::default()
    };
    let photo = room.put("a.JPG", make::jpeg(&dots, None));
    let drawn = room.put("b.png", make::png(&dots, clear));
    let old = room.put("c.webp", fs::read("../../testdata/photo.webp").unwrap());
    for (file, name) in [(&photo, "a-50%.jpg"), (&drawn, "b-50%.png")] {
        let made = made(file, To::Scaled(50));
        assert_eq!(made.file_name().unwrap(), name);
        assert_eq!(seen(&made).dimensions(), (48, 32));
    }
    has_corners(&room.0.join("a-50%.jpg"), "half of it");
    // Nothing of what cannot be seen comes into the edge of what can.
    let whole = seen(&drawn);
    let half = seen(&room.0.join("b-50%.png"));
    let opaque = |p: &image::RgbaImage| p.pixels().filter(|p| p.0[3] > 127).count();
    assert!(opaque(&whole).abs_diff(opaque(&half) * 4) <= opaque(&whole) / 8);
    assert!(made(&old, To::Scaled(25)).ends_with("c-25%.jpg"));
    // It is never nothing.
    assert_eq!(seen(&made(&photo, To::Scaled(1))).dimensions(), (1, 1));
    assert_eq!(seen(&made(&photo, To::Scaled(150))).dimensions(), (144, 96));
    let huge = To::Sized(65_500, 65_500, true);
    assert!(matches!(failed(&photo, huge), Failed::TooLarge));
}

#[test]
fn a_picture_fits_into_a_size_and_keeps_its_shape() {
    let room = Room::new();
    let photo = room.put("a.jpg", make::jpeg(&Dots::corners(SIZE), None));
    for (to, name, size) in [
        (To::Sized(48, 32, true), "a-48×32.jpg", (48, 32)),
        // The side that is too long says how large it is.
        (To::Sized(48, 20, true), "a-30×20.jpg", (30, 20)),
        (To::Sized(192, 500, true), "a-192×128.jpg", (192, 128)),
        (To::Sized(24, 500, false), "a-24×16.jpg", (24, 16)),
    ] {
        let made = made(&photo, to);
        assert_eq!(made.file_name().unwrap(), name);
        assert_eq!(seen(&made).dimensions(), size);
    }
    // One that fits already is not made larger when it is not wanted.
    assert_eq!(made(&photo, To::Sized(192, 500, false)), photo);
    let film = room.put("d.mp4", "none");
    assert!(matches!(
        failed(&film, To::Sized(9, 9, true)),
        Failed::NoFfmpeg
    ));
}

#[test]
fn a_window_sees_the_dots_of_a_picture_the_right_way_up() {
    let room = Room::new();
    let path = room.put("a.jpg", fs::read("../../testdata/photo.jpg").unwrap());
    let (size, all) = convert_core::seen(&path, None).unwrap();
    assert_eq!(all.size, size);
    assert_eq!(all.rgba.len(), (size.0 * size.1 * 4) as usize);
    let (same, small) = convert_core::seen(&path, Some(40)).unwrap();
    assert_eq!(same, size);
    assert_eq!(small.size.0.max(small.size.1), 40);
    assert_eq!(small.rgba.len(), (small.size.0 * small.size.1 * 4) as usize);
    let none = room.put("b.jpg", "none");
    assert!(convert_core::seen(&none, None).is_err());
}

#[test]
fn what_is_written_in_a_picture_becomes_a_text() {
    let room = Room::new();
    let page = made(&save(&room, "Paper.pdf", paper("Paper", 1)), To::Png);
    // The page lies on its side.
    let page = made(&page, To::Turned(270));
    let text = match all(&[page], To::Read).remove(0).1 {
        Ok(text) => text,
        // Not every Windows has one.
        Err(Failed::NoReader) => return println!("no recognizer here"),
        Err(why) => panic!("{why}"),
    };
    assert_eq!(text.file_name().unwrap(), "Paper-270°.txt");
    // What is in the field of the form comes after it.
    let text = fs::read_to_string(text).unwrap();
    assert!(text.starts_with("Paper 1\r\n"), "{text}");
    let nothing = room.put("none.jpg", make::jpeg(&Dots::corners(SIZE), None));
    assert!(matches!(failed(&nothing, To::Read), Failed::NoWords));
    assert!(!room.names().contains(&"none.txt".into()));
}

#[test]
fn a_background_of_one_colour_goes() {
    let room = Room::new();
    let from = image::RgbaImage::from_fn(90, 60, |x, y| {
        let is_in = |edge| (edge..90 - edge).contains(&x) && (edge..60 - edge).contains(&y);
        // A frame, so that there is some of it inside.
        image::Rgba(if is_in(10) && !is_in(20) {
            RED
        } else {
            [250, 250, 250, 255]
        })
    });
    let path = room.0.join("a.bmp");
    from.save(&path).unwrap();
    for (inside, name) in [(false, "a-去背景.png"), (true, "a-去背景 (1).png")] {
        let made = made(&path, To::Cut(inside));
        assert_eq!(made.file_name().unwrap(), name);
        let seen = seen(&made);
        assert_eq!(seen.dimensions(), (90, 60));
        assert_eq!(seen.get_pixel(0, 0).0[3], 0);
        assert_eq!(seen.get_pixel(10, 10).0, RED);
        assert_eq!(seen.get_pixel(45, 30).0[3], if inside { 0 } else { 255 });
        assert!(matches!(
            failed(&made, To::Cut(inside)),
            Failed::NoBackground
        ));
    }
    let many = room.put("b.png", make::png(&Dots::corners(SIZE), Png::default()));
    assert!(matches!(failed(&many, To::Cut(false)), Failed::NotPlain));
}

#[test]
fn a_turned_picture_has_its_corners_elsewhere() {
    let room = Room::new();
    let photo = room.put("a.jpg", make::jpeg(&Dots::corners(SIZE), None));
    let drawn = room.put("b.png", make::png(&Dots::corners(SIZE), Png::default()));
    let corners = |path: &Path| {
        let seen = seen(path);
        let (w, h) = seen.dimensions();
        let at = |x, y| seen.get_pixel(w * x / 8, h * y / 8).0;
        ((w, h), [at(1, 1), at(7, 1), at(1, 7), at(7, 7)])
    };
    for (degrees, size, wanted) in [
        (90, (64, 96), [BLUE, RED, YELLOW, GREEN]),
        (180, (96, 64), [YELLOW, BLUE, GREEN, RED]),
        (270, (64, 96), [GREEN, YELLOW, RED, BLUE]),
    ] {
        for file in [&photo, &drawn] {
            let (is, four) = corners(&made(file, To::Turned(degrees)));
            assert_eq!(is, size);
            let is_right = four.iter().zip(wanted).all(|(a, b)| near(*a, b));
            assert!(is_right, "{degrees}: {four:?}");
        }
    }
    // As long as wide, with each corner in the middle of a side, and nothing in its own.
    let tilted = made(&drawn, To::Turned(45));
    assert!(tilted.ends_with("b-45°.png"));
    let tilted = seen(&tilted);
    assert_eq!(tilted.dimensions(), (114, 114));
    assert_eq!(tilted.get_pixel(1, 1).0, [0; 4]);
    for ((x, y), colour) in [
        ((50, 20), RED),
        ((92, 62), GREEN),
        ((22, 52), BLUE),
        ((64, 92), YELLOW),
    ] {
        let is = tilted.get_pixel(x, y).0;
        assert!(near(is, colour), "{x} {y}: {is:?}");
    }
    let white = seen(&made(&photo, To::Turned(45)));
    assert!(near(white.get_pixel(1, 1).0, [255; 4]));
}

#[test]
fn a_smaller_one_is_smaller_or_the_same_file() {
    let room = Room::new();
    let photo = room.put("a.jpg", fs::read("../../testdata/photo.jpg").unwrap());
    let shot = room.put("b.png", fs::read("../../testdata/screenshot.png").unwrap());
    let bytes = |p: &Path| fs::metadata(p).unwrap().len();
    let made_of = made(&shot, To::Smaller(None));
    assert!(made_of.ends_with("b-压缩.png") && bytes(&made_of) < bytes(&shot));
    // At some time it does not get any smaller, and then there is no other file.
    let mut last = photo;
    let same = (0..9).find_map(|_| {
        let next = made(&last, To::Smaller(None));
        let is_same = next == last;
        last = next;
        is_same.then_some(())
    });
    assert!(same.is_some());
    let noise = |n: u32| (n.wrapping_mul(2_654_435_761) >> 13) as u8;
    let loud = image::RgbImage::from_fn(1500, 1200, |x, y| {
        image::Rgb([0, 1, 2].map(|c| noise(x * 3 + y * 4801 + c)))
    });
    let large = room.0.join("c.png");
    loud.save(&large).unwrap();
    assert!(bytes(&large) > 4 << 20);
    assert!(bytes(&made(&large, To::Smaller(Some(1 << 10)))) <= 1 << 20);
    assert!(bytes(&made(&large, To::Smaller(Some(300)))) <= 300 << 10);
    // One that came only in part is not taken for a whole one, whatever could be shown of it.
    for (name, from) in [
        ("e.jpg", "photo.jpg"),
        ("f.png", "screenshot.png"),
        ("g.webp", "photo.webp"),
    ] {
        let whole = fs::read(Path::new("../../testdata").join(from)).unwrap();
        let part = room.put(name, &whole[..whole.len() * 3 / 4]);
        assert!(
            matches!(failed(&part, To::Smaller(None)), Failed::Damaged),
            "{name}"
        );
    }
    let film = room.put("d.mp4", "none");
    assert!(matches!(failed(&film, To::Smaller(None)), Failed::NoFfmpeg));
}

#[test]
fn a_photo_without_its_notes_looks_the_same() {
    let room = Room::new();
    let photo = make::jpeg(&Dots::corners(SIZE), Some(&notes()));
    let photo = room.put("a.jpg", photo);
    let made = made(&photo, To::Bare);
    assert!(made.ends_with("a-无信息.jpg"));
    let bytes = fs::read(&made).unwrap();
    assert!(
        !bytes.windows(4).any(|w| w == b"Kame")
            && bytes.len() < fs::metadata(&photo).unwrap().len() as usize
    );
    assert_eq!(seen(&made), seen(&photo));
}

#[test]
fn a_picture_becomes_an_icon_a_bitmap_a_gif_and_a_drawing() {
    let room = Room::new();
    let photo = room.put("a.jpg", make::jpeg(&Dots::corners((600, 400)), None));
    let clear = Png {
        clear: true,
        ..Png::default()
    };
    let drawn = room.put("b.png", make::png(&Dots::corners((40, 30)), clear));

    for to in [To::Bmp, To::GifPicture] {
        let made = made(&photo, to);
        assert_eq!(seen(&made).dimensions(), (600, 400));
        has_corners(&made, &format!("{to:?}"));
    }
    // What is seen in part of a GIF is seen in full or not at all, and in a bitmap it is on white.
    let gif = seen(&made(&drawn, To::GifPicture));
    assert!(gif.pixels().all(|p| matches!(p.0[3], 0 | 255)));
    let (was, is) = (seen(&drawn), seen(&made(&drawn, To::Bmp)));
    for (was, is) in was.pixels().zip(is.pixels()) {
        let on = |c: u8| 255 - ((255 - u32::from(c)) * u32::from(was.0[3]) / 255) as u8;
        assert!(near(is.0, [on(was.0[0]), on(was.0[1]), on(was.0[2]), 255]));
    }

    let bytes = fs::read(made(&photo, To::Ico)).unwrap();
    let sides: Vec<u8> = bytes[6..6 + 16 * 6].chunks(16).map(|e| e[0]).collect();
    assert_eq!((bytes[4], &sides[..]), (6, &[0, 128, 64, 48, 32, 16][..]));
    for (n, side) in [256_u32, 128, 64, 48, 32, 16].into_iter().enumerate() {
        // Each by itself, as a file with no other.
        let entry = &bytes[6 + 16 * n..][..16];
        let number = |at: usize| u32::from_le_bytes(entry[at..at + 4].try_into().unwrap()) as usize;
        let mut one = vec![0, 0, 1, 0, 1, 0];
        one.extend(&entry[..12]);
        one.extend(22_u32.to_le_bytes());
        one.extend(&bytes[number(12)..][..number(8)]);
        let icon = image::load_from_memory_with_format(&one, image::ImageFormat::Ico);
        let icon = icon.unwrap().into_rgba8();
        assert_eq!(icon.dimensions(), (side, side));
        assert_eq!(icon.get_pixel(side / 2, 0).0[3], 0, "{side}");
        let quarter = icon.get_pixel(side / 4, side / 2 - side / 5).0;
        assert!(near(quarter, RED), "{side}: {quarter:?}");
    }
    // It is not made larger than it was.
    let bytes = fs::read(made(&drawn, To::Ico)).unwrap();
    assert_eq!((bytes[4], bytes[6]), (2, 32));

    let svg = fs::read_to_string(made(&photo, To::Svg)).unwrap();
    assert!(svg.contains("viewBox=\"0 0 600 400\"") && svg.contains("data:image/jpeg;base64,/9j/"));
    let svg = fs::read_to_string(made(&drawn, To::Svg)).unwrap();
    assert!(svg.contains("data:image/png;base64,iVBOR"));
}

/// The bytes said in it.
fn base64(text: &str) -> Vec<u8> {
    let six = |c: u8| match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' => 62,
        _ => 63,
    };
    let text: Vec<u8> = text.bytes().filter(|c| *c != b'=').map(six).collect();
    let four = |c: &[u8]| {
        let all = c.iter().fold(0_u32, |all, six| all << 6 | u32::from(*six));
        let all = all << (6 * (4 - c.len()));
        all.to_be_bytes()[1..c.len()].to_vec()
    };
    text.chunks(4).flat_map(four).collect()
}

#[test]
fn colours_of_other_screens_are_those_of_this_one_where_they_cannot_be_said() {
    let room = Room::new();
    // One that every Windows has, in which red is green and green is red.
    let mut profile =
        fs::read(r"C:\Windows\System32\spool\drivers\color\sRGB Color Space Profile.icm").unwrap();
    // Windows takes one that says it is that of sRGB for it, whatever is in it.
    profile[48..56].fill(0);
    for n in 0..u32::from_be_bytes(profile[128..132].try_into().unwrap()) as usize {
        let name = &mut profile[132 + 12 * n..][..4];
        match &*name {
            b"rXYZ" => name.copy_from_slice(b"gXYZ"),
            b"gXYZ" => name.copy_from_slice(b"rXYZ"),
            _ => {}
        }
    }
    let mut bytes = Vec::new();
    let mut encoder = jpeg_encoder::Encoder::new(&mut bytes, 100);
    encoder.add_icc_profile(&profile).unwrap();
    let green = [60_u8, 200, 100].repeat(32 * 32);
    encoder
        .encode(&green, 32, 32, jpeg_encoder::ColorType::Rgb)
        .unwrap();
    let file = room.put("a.jpg", bytes);
    let is = seen(&made(&file, To::Bmp)).get_pixel(9, 9).0;
    assert!(near(is, [200, 60, 100, 255]), "{is:?}");
    // Nor does the one in a drawing say it: not everything that opens them would look.
    let svg = fs::read_to_string(made(&file, To::Svg)).unwrap();
    let inside = svg.split(['"', ',']).find(|s| s.starts_with("/9j/"));
    let bytes = base64(inside.unwrap());
    assert!(!bytes.windows(11).any(|w| w == b"ICC_PROFILE"));
    let is = image::load_from_memory(&bytes).unwrap().into_rgba8();
    let is = is.get_pixel(9, 9).0;
    assert!(near(is, [200, 60, 100, 255]), "{is:?}");
}

#[test]
fn a_heic_is_made_where_windows_can() {
    let room = Room::new();
    let photo = room.put(
        "a.jpg",
        make::jpeg(&Dots::corners((600, 400)), Some(&notes())),
    );
    let heic = match all(&[photo], To::Heic).remove(0).1 {
        Ok(path) => path,
        Err(Failed::NoHeif) => return println!("no encoder here"),
        Err(e) => panic!("{e}"),
    };
    println!("{} bytes", fs::metadata(&heic).unwrap().len());
    let bytes = fs::read(&heic).unwrap();
    println!("day {}", bytes.windows(10).any(|w| w == b"2026:12:30"));
    has_corners(&made(&heic, To::Png), "back from a HEIC");
}
