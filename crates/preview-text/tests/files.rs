//! Files of each kind, read by a process of its own as they are in the preview.
#![cfg(windows)]

#[path = "../../safe-read/tests/common/mod.rs"]
mod common;

use std::fs;
use std::time::Duration;

use common::{content, failed, settled, why, Folder};
use preview_text::encoding::{Chosen, Encoding};
use preview_text::LIMIT;
use safe_read::{Reason, State, Unit, View, Why};

fn preview() -> common::Preview {
    common::Preview::with(safe_read::Config::new(env!(
        "CARGO_BIN_EXE_preview-text-test-worker"
    )))
}

#[test]
fn text_is_handed_over_as_it_is() {
    let folder = Folder::new("text");
    let preview = preview();
    let script = "<script>document.title = 'ran'</script>\r\n<img src=\"http://127.0.0.1/a\">";
    let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\"><circle r=\"1\"/></svg>";
    let files: &[(&str, &[u8])] = &[
        ("plain.txt", b"one\r\ntwo\nthree\rfour"),
        ("README", "沒有副檔名\n".as_bytes()),
        ("what.unknown", b"key = value\n"),
        ("page.html", script.as_bytes()),
        ("drawing.svg", svg.as_bytes()),
        ("table.csv", b"a,b\n\"1,2\",=1+1\n"),
        ("notebook.ipynb", b"{\"cells\": []}"),
        ("code.ts", b"const a: number = 1;\n"),
        // By its name, though a picture begins like this.
        ("GIF89a.txt", b"GIF89a is how a picture begins\n"),
        ("blank.txt", b" \r\n\t\r\n"),
        ("marked.txt", b"\xEF\xBB\xBFa"),
        ("wide.txt", b"\xFF\xFEa\0\r\0\n\0"),
        ("wide-unmarked.txt", b"a\0b\0\r\0\n\0"),
        ("big5.txt", b"\xA4\xA4\xA4\xE5\r\n"),
    ];
    for (name, bytes) in files {
        let view = preview.show(folder.file(name, bytes));
        assert_eq!(content(&view), *bytes, "{name}");
        let State::Content(content) = &view.state else {
            panic!()
        };
        assert_eq!(content.partial, None, "{name}");
    }
}

#[test]
fn what_is_not_shown_says_why() {
    let folder = Folder::new("not-text");
    let preview = preview();
    let show = |name: &str, bytes: &[u8]| preview.show(folder.file(name, bytes));
    let noise = &Vec::from_iter(0..=255)[..];
    assert_eq!(failed(&show("noise.txt", noise)), Reason::Damaged);
    assert_eq!(failed(&show("noise.json", noise)), Reason::Damaged);
    assert_eq!(why(&show("noise.unknown", noise)), Why::Unsupported(None));
    assert_eq!(why(&show("noise", noise)), Why::Unsupported(None));
    // A film, most likely.
    assert!(matches!(why(&show("film.ts", noise)), Why::Unsupported(_)));
    // Text by its bytes, but not to somebody who reads it.
    assert!(matches!(
        why(&show("letter.rtf", b"{\\rtf1\\ansi Hello}")),
        Why::Unsupported(_)
    ));
    for bytes in [&b"\xFF\xFE\0\0a\0\0\0"[..], b"\0\0\xFE\xFF\0\0\0a"] {
        assert_eq!(why(&show("utf32.txt", bytes)), Why::Encoding);
        assert_eq!(why(&show("utf32", bytes)), Why::Encoding);
    }
    for bytes in [&b"\xEF\xBB\xBF"[..], b"\xFF\xFE", b"\xFE\xFF"] {
        assert_eq!(why(&show("mark.txt", bytes)), Why::NoText);
    }
    assert_eq!(why(&show("empty.txt", b"")), Why::Empty);
}

fn partial(view: &View) -> Option<safe_read::Partial> {
    match &view.state {
        State::Content(content) => content.partial,
        _ => panic!("{:?}", common::brief(view)),
    }
}

/// Lines with their number in them, so that a part in the wrong place would be seen.
fn numbered(size: usize) -> Vec<u8> {
    let mut all = Vec::with_capacity(size + 16);
    for n in 0.. {
        if all.len() >= size {
            break;
        }
        all.extend(format!("第 {n} 行\n").as_bytes());
    }
    all.truncate(size);
    all
}

#[test]
fn eight_megabytes_are_whole_and_one_byte_more_is_not() {
    let folder = Folder::new("limit");
    let preview = preview();
    let mut bytes = numbered(LIMIT as usize + 1);
    let over = folder.file("over.txt", &bytes);
    bytes.truncate(LIMIT as usize);
    let at = folder.file("at.txt", &bytes);
    let view = preview.show(&at);
    assert_eq!(partial(&view), None);
    assert!(content(&view) == bytes);
    let view = preview.show(&over);
    let part = partial(&view).unwrap();
    assert_eq!((part.shown, part.total), (LIMIT, Some(LIMIT + 1)));
    assert_eq!((part.unit, part.why), (Unit::Bytes, None));
    assert!(content(&view) == bytes);
    let notes = view.notes().concat();
    assert!(notes.contains("8388608 / 8388609"), "{notes}");
    // The end of what is shown is in the middle of a character or not: neither is damage.
    let chosen = Chosen::of(&bytes, true, Encoding::BIG5);
    assert_eq!((chosen.encoding, chosen.guessed), (Encoding::UTF_8, false));
    assert!(!chosen.encoding.decode(&bytes, true).broken);
}

#[test]
fn of_twenty_gigabytes_only_the_beginning_is_read() {
    let folder = Folder::new("huge");
    let path = folder.path("huge.log");
    let file = fs::File::create(&path).unwrap();
    let sparse = std::process::Command::new("fsutil")
        .args(["sparse", "setflag"])
        .arg(&path)
        .output();
    if !sparse.is_ok_and(|said| said.status.success()) {
        return common::cannot("this disk would keep 20 GB of nothing");
    }
    let bytes = numbered(LIMIT as usize);
    std::io::Write::write_all(&mut &file, &bytes).unwrap();
    file.set_len(20 << 30).unwrap();
    drop(file);
    let view = preview().show(&path);
    let part = partial(&view).unwrap();
    assert_eq!((part.shown, part.total), (LIMIT, Some(20 << 30)));
    assert!(content(&view) == bytes);
    let notes = view.notes().concat();
    assert!(notes.contains("8 MB / 20 GB"), "{notes}");
}

#[test]
fn the_file_is_afterwards_as_it_was_before() {
    let folder = Folder::new("same");
    let preview = preview();
    let path = folder.file("same.txt", "內容\r\n");
    let about = |path| {
        let about = fs::metadata(path).unwrap();
        let times = (about.modified().unwrap(), about.created().unwrap());
        (fs::read(path).unwrap(), times, about.permissions())
    };
    let before = about(&path);
    content(&preview.show(&path));
    preview.previewer.close();
    assert!(before == about(&path));
    // And nothing holds it.
    fs::remove_file(&path).unwrap();
}

/// The same numbers every time.
fn random(state: &mut u64) -> usize {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    (*state >> 11) as usize
}

fn damaged(seed: u64) -> (String, Vec<u8>) {
    let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let text =
        "fn main() {\r\n\tlet 名字 = \"é😀\"; // 註解\n}\n\u{2028}".repeat(1 + seed as usize % 90);
    let wide = |of: fn(u16) -> [u8; 2]| text.encode_utf16().flat_map(of).collect();
    let mut bytes: Vec<u8> = match seed % 5 {
        0 => text.into_bytes(),
        1 => [b"\xEF\xBB\xBF", text.as_bytes()].concat(),
        2 => [vec![0xFF, 0xFE], wide(u16::to_le_bytes)].concat(),
        3 => [vec![0xFE, 0xFF], wide(u16::to_be_bytes)].concat(),
        _ => (0..text.len()).map(|_| random(&mut state) as u8).collect(),
    };
    for _ in 0..random(&mut state) % 40 {
        let at = random(&mut state) % bytes.len();
        bytes[at] = random(&mut state) as u8;
    }
    if random(&mut state).is_multiple_of(4) {
        bytes.truncate(random(&mut state) % bytes.len());
    }
    let extension = ["txt", "rs", "json", "ts", "unknown"][random(&mut state) % 5];
    (format!("{seed}.{extension}"), bytes)
}

#[test]
fn a_thousand_damaged_files_all_come_to_something() {
    let folder = &Folder::new("damaged");
    std::thread::scope(|threads| {
        for lane in 0..4 {
            threads.spawn(move || {
                let preview = preview();
                for seed in (lane..1_000).step_by(4) {
                    let (name, bytes) = damaged(seed);
                    preview.select(folder.file(&name, &bytes));
                    let own = |v: &View| v.name == name && settled(v);
                    let view = preview.until(Duration::from_secs(12), own);
                    let State::Content(_) = &view.state else {
                        continue;
                    };
                    assert!(content(&view) == bytes, "{name}");
                    for system in [Encoding::BIG5, Encoding::WINDOWS_1252] {
                        Chosen::of(&bytes, false, system);
                        for encoding in Encoding::all(system) {
                            encoding.decode(&bytes, false);
                        }
                    }
                }
            });
        }
    });
}
