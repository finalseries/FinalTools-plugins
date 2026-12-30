//! The pictures of a document: shown where they are, or why they are not, in the windows that ship.
#![cfg(windows)]

#[allow(dead_code)]
#[path = "../../preview-image/tests/common/make.rs"]
mod make;
#[allow(dead_code)]
#[path = "common/reader.rs"]
mod reader;
#[allow(dead_code)]
#[path = "common/stage.rs"]
mod stage;

use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

use make::{gif_film, notes, Dots, Png, Step, BLUE, GREEN, RED, YELLOW};
use preview_window::Order;
use reader::*;
use stage::*;
use windows::core::HSTRING;
use windows::Win32::Storage::FileSystem::{SetFileAttributesW, FILE_ATTRIBUTE_OFFLINE};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const AVIF: &[u8] = include_bytes!("../../preview-image/samples/small.avif");
const HEIC: &[u8] = include_bytes!("../../preview-image/samples/small.heic");
/// Both processes together, in MB.
const MOST: usize = 300;

fn plain(size: (u32, u32), colour: [u8; 4]) -> Dots {
    Dots::new(size, |_, _| colour)
}

fn png(dots: &Dots) -> Vec<u8> {
    make::png(dots, Png::default())
}

/// All that can be read of it.
#[track_caller]
fn all(reader: &Reader, shown: Shown) -> String {
    let since = Instant::now();
    loop {
        shown.drawn();
        // It may be another document before all of it is told.
        // SAFETY: only asks.
        let text = unsafe {
            let of = reader.of(shown.content);
            let text = of.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId);
            text.and_then(|text| text.DocumentRange()?.GetText(-1))
        };
        match text {
            Ok(text) => return String::from_utf16_lossy(&text),
            Err(error) => assert!(since.elapsed() < Duration::from_secs(5), "{error}"),
        }
        nap(10);
    }
}

/// From where to where that colour is seen in the content, or one that is nearly the same: from the left, from the top, how
/// wide and how high.
fn area(shown: Shown, colour: [u8; 4]) -> Option<[usize; 4]> {
    let look = shown.look(shown.content);
    let is_it = |dot: &[u8; 3]| dot.iter().zip(colour).all(|(a, b)| a.abs_diff(b) <= 8);
    let mut at: Option<[usize; 4]> = None;
    for (n, _) in look.dots.iter().enumerate().filter(|(_, dot)| is_it(dot)) {
        let (x, y) = (n % look.size.0, n / look.size.0);
        let [left, top, right, under] = at.unwrap_or([x, y, x, y]);
        at = Some([left.min(x), top.min(y), right.max(x), under.max(y)]);
    }
    at.map(|[left, top, right, under]| [left, top, right - left + 1, under - top + 1])
}

/// Waits until that colour is seen, so large and at rest.
#[track_caller]
fn comes(shown: Shown, colour: [u8; 4]) -> [usize; 4] {
    let (since, mut before) = (Instant::now(), None);
    loop {
        let is = area(shown, colour);
        match is {
            Some(at) if is == before => return at,
            _ => assert!(
                since.elapsed() < Duration::from_secs(12),
                "{colour:?} at {is:?} in {}",
                shown.says()
            ),
        }
        before = is;
        nap(if is.is_some() { 250 } else { 10 });
    }
}

#[track_caller]
fn reads(reader: &Reader, shown: Shown, what: &str) {
    let since = Instant::now();
    loop {
        let is = all(reader, shown);
        if is.contains(what) {
            return;
        }
        assert!(since.elapsed() < Duration::from_secs(12), "{what} in {is}");
        nap(20);
    }
}

fn junction(link: &Path, to: &Path) {
    let mut make = Command::new("cmd");
    // It takes the other kind of slash for something it is told to do.
    let [link, to] = [link, to].map(|path| path.to_string_lossy().replace('/', "\\"));
    let done = make.args(["/c", "mklink", "/J"]).args([link, to]).output();
    assert!(done.unwrap().status.success());
}

#[test]
fn every_kind_is_shown_from_the_folder_and_below() {
    let stage = Stage::new();
    let reader = Reader::new();
    std::fs::create_dir_all(stage.folder.join("图 片/deep")).unwrap();
    let corners = Dots::corners((120, 80));
    let turned = corners.stored(6);
    let mut names = Vec::new();
    for (name, content) in [
        ("a.jpg", make::jpeg(&corners, None)),
        ("图 片/turned.jpeg", make::jpeg(&turned, Some(&notes(6)))),
        ("图 片/deep/a.png", png(&corners)),
        ("a.gif", make::gif(&corners, 1, false)),
        ("a.bmp", make::bmp(&corners)),
        ("a.webp", make::webp(&corners, false, None, None)),
        ("a.tif", make::tiff(std::slice::from_ref(&corners), Some(1))),
        ("a.ico", make::ico(&[(corners.clone(), true)])),
        ("a.heic", HEIC.to_vec()),
        ("a.avif", AVIF.to_vec()),
    ] {
        stage.file(name, content);
        names.push(name);
    }
    for (n, name) in names.iter().enumerate() {
        let at = if n % 2 == 0 {
            format!("<{name}>")
        } else {
            name.replace(' ', "%20").replace('/', "\\\\")
        };
        let text = format!("前面的字 ![{name}]({at} \"题目\") 后面的字\n");
        let shown = stage.show(&stage.file(&format!("{n}.md"), text));
        if name.ends_with(".heic") || name.ends_with(".avif") {
            // The samples have other colours, and not every computer can read them.
            until(name, || {
                let look = shown.look(shown.content);
                let is_colour =
                    |d: &&[u8; 3]| d.iter().max().unwrap() - d.iter().min().unwrap() > 100;
                look.dots.iter().filter(is_colour).count() > 500
                    || all(&reader, shown).contains("不支持这种图片格式")
            });
            continue;
        }
        let red = comes(shown, RED);
        shown.keep(&format!("kind-{n}"));
        let [green, blue, yellow] = [GREEN, BLUE, YELLOW].map(|c| comes(shown, c));
        assert!(green[0] > red[0] && green[1].abs_diff(red[1]) < 4, "{name}");
        assert!(blue[1] > red[1] && blue[0].abs_diff(red[0]) < 4, "{name}");
        assert!(yellow[0] > blue[0] && yellow[1] > green[1], "{name}");
        let size = (
            yellow[0] + yellow[2] - red[0],
            yellow[1] + yellow[3] - red[1],
        );
        let is_right = size.0.abs_diff(120) < 6 && size.1.abs_diff(80) < 6;
        assert!(is_right, "{name}: {size:?}");
        let text = all(&reader, shown);
        assert_eq!(text, format!("前面的字 [图片：{name}] 后面的字"));
    }
}

#[test]
fn one_is_as_wide_as_the_document_at_most_and_never_larger_than_it_is() {
    let stage = Stage::new();
    let reader = Reader::new();
    stage.file("wide.png", png(&plain((3_000, 600), RED)));
    stage.file("small.png", png(&plain((40, 30), BLUE)));
    let half = Dots::new((200, 100), |x, _| if x < 100 { GREEN } else { [0; 4] });
    let clear = Png {
        clear: true,
        ..Png::default()
    };
    stage.file("clear.png", make::png(&half, clear));
    let step = |colour| Step {
        at: (0, 0),
        dots: plain((60, 40), colour),
        time: 5,
        goes: 1,
        over: true,
    };
    let film = gif_film((60, 40), &[step(YELLOW), step([200, 0, 200, 255])], Some(0));
    stage.file("moves.gif", film);
    let text = "![宽](wide.png)\n\n![小](small.png)\n\n![透](clear.png)\n\n![动](moves.gif)\n";
    let shown = stage.show(&stage.file("sizes.md", text));
    shown.resize(900, 1_000);
    let wide = comes(shown, RED);
    let whole = shown.look(shown.content).size.0;
    assert!(
        wide[2] < whole && wide[2] > whole / 2,
        "{wide:?} of {whole}"
    );
    assert!(wide[3].abs_diff(wide[2] / 5) <= 1, "{wide:?}");
    assert_eq!(comes(shown, BLUE)[2..], [40, 30]);
    let green = comes(shown, GREEN);
    assert_eq!(green[2..], [100, 100]);
    // What can be seen through has the pattern behind it.
    let look = shown.look(shown.content);
    let row = &look.dots[(green[1] + 50) * look.size.0..][green[0] + 100..green[0] + 200];
    let mut shades: Vec<_> = row.to_vec();
    shades.sort();
    shades.dedup();
    assert_eq!(shades.len(), 2, "{shades:?}");
    // The first of those that move, and it stays that one.
    assert_eq!(comes(shown, YELLOW)[2..], [60, 40]);
    nap(300);
    assert_eq!(comes(shown, YELLOW)[2..], [60, 40]);
    assert!(
        all(&reader, shown).contains("[图片：动｜"),
        "{}",
        all(&reader, shown)
    );
    shown.keep("sizes");
    // It goes along with the window, and is not blurred by the size for the letters.
    shown.resize(600, 1_000);
    until("the narrower one", || {
        area(shown, RED).is_some_and(|now| now[2] + 200 < wide[2])
    });
    let narrow = comes(shown, RED);
    assert!(narrow[3].abs_diff(narrow[2] / 5) <= 1, "{narrow:?}");
    shown.wheel(WM_MOUSEWHEEL, 2, true);
    assert_eq!(comes(shown, BLUE)[2..], [40, 30]);
}

#[test]
fn whatever_is_not_shown_says_why_and_is_tried_again() {
    let stage = Stage::new();
    let reader = Reader::new();
    let folder = &stage.folder;
    std::fs::create_dir_all(folder.join("doc/sub")).unwrap();
    std::fs::create_dir_all(folder.join("out")).unwrap();
    let red = png(&plain((50, 50), RED));
    stage.file("out.png", &red);
    stage.file("out/a.png", &red);
    junction(&folder.join("doc/away"), &folder.join("out"));
    let blue = png(&plain((50, 50), BLUE));
    let file = |name: &str, content: &[u8]| stage.file(&format!("doc/{name}"), content);
    file(
        "cut.jpg",
        &make::jpeg(&Dots::corners((200, 200)), None)[..300],
    );
    file("text.png", b"no picture at all");
    file("a.svg", b"<svg xmlns='http://www.w3.org/2000/svg'/>");
    file("large.png", &make::plain_png((17_000, 16_000), 90));
    let online = file("online.png", &red);
    // SAFETY: the name outlives the call.
    unsafe { SetFileAttributesW(&HSTRING::from(online.as_path()), FILE_ATTRIBUTE_OFFLINE) }
        .unwrap();
    let locked = file("locked.png", &red);
    let alone = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&locked)
        .unwrap();
    let denied = file("denied.png", &red);
    let user = std::env::var("USERNAME").unwrap();
    let icacls = |how: &[&str]| {
        let done = Command::new("icacls").arg(&denied).args(how).output();
        done.unwrap().status.success()
    };
    let is_denied = icacls(&["/deny", &format!("{user}:(RD)")]);
    let whole = folder.join("out.png").to_string_lossy().replace('\\', "/");
    let (web, not) = ("外部图片不会加载", "图片的位置不允许，没有读取");
    let mut cases = vec![
        ("https://example.invalid/a.png".to_owned(), web),
        ("//example.invalid/a/b.png".into(), web),
        ("data:image/png;base64,iVBORw0KGgo=".into(), not),
        (whole.clone(), not),
        (format!("file:///{whole}"), not),
        ("../out.png".into(), not),
        ("sub/../../out.png".into(), not),
        ("/out.png".into(), not),
        ("cut.jpg:stream".into(), not),
        ("away/a.png".into(), not),
        ("missing.png".into(), "找不到图片"),
        ("none/missing.png".into(), "找不到图片"),
        ("cut.jpg".into(), "图片已损坏，或内容与类型不符"),
        ("text.png".into(), "图片已损坏，或内容与类型不符"),
        ("a.svg".into(), "不支持这种图片格式"),
        ("large.png".into(), "图片太大，超过上限"),
        ("online.png".into(), "图片只在线上，没有下载"),
        ("locked.png".into(), "图片正由其他程序使用"),
    ];
    if is_denied {
        cases.push(("denied.png".into(), "没有权限读取图片"));
    }
    let text: String = cases
        .iter()
        .map(|(at, _)| format!("![名](<{at}>)\n\n"))
        .collect();
    let shown = stage.show(&file("reasons.md", text.as_bytes()));
    shown.resize(1_000, 1_100);
    for (at, why) in &cases {
        reads(&reader, shown, &format!("[图片：名｜{why}｜{at}]"));
    }
    shown.keep("reasons");
    assert_eq!(area(shown, RED), None);
    // Nothing more is asked for, and nothing keeps on at it.
    let is = shown.look(shown.content);
    nap(300);
    assert!(is.dots == shown.look(shown.content).dots);
    // What was put right is there once it is loaded again.
    drop(alone);
    if is_denied {
        assert!(icacls(&["/remove:d", &user]));
    }
    for name in [
        "cut.jpg",
        "text.png",
        "missing.png",
        "locked.png",
        "denied.png",
    ] {
        file(name, &blue);
    }
    shown.key(VK_F5);
    for name in [
        "cut.jpg",
        "text.png",
        "missing.png",
        "locked.png",
        "denied.png",
    ] {
        until(name, || {
            !all(&reader, shown).contains(&format!("｜{name}]"))
        });
    }
    comes(shown, BLUE);
    assert_eq!(area(shown, RED), None);
    reads(&reader, shown, "图片只在线上，没有下载");
}

#[test]
fn no_more_than_200_are_shown() {
    let stage = Stage::new();
    let reader = Reader::new();
    stage.file("a.png", png(&plain((30, 20), GREEN)));
    stage.file("b.png", png(&plain((30, 20), BLUE)));
    let many = "![](a.png)\n\n".repeat(199);
    let shown = stage.show(&stage.file("200.md", format!("{many}![最后](b.png)\n")));
    shown.key(VK_END);
    comes(shown, BLUE);
    assert!(!all(&reader, shown).contains("图片太多"));
    let shown = stage.show(&stage.file("201.md", format!("{many}![](a.png)\n\n![最后](b.png)\n")));
    shown.key(VK_END);
    comes(shown, GREEN);
    assert_eq!(area(shown, BLUE), None);
    let text = all(&reader, shown);
    assert!(
        text.ends_with("[图片：最后｜图片太多，只处理前 200 张｜b.png]"),
        "{text}"
    );
    assert_eq!(text.matches("图片太多").count(), 1);
}

/// Takes its time to be decoded, whatever the computer is.
fn slow(colour: [u8; 4]) -> Vec<u8> {
    png(&Dots::new((5_000, 2_400), |x, y| {
        let more = (x.wrapping_mul(y ^ 0x5bd1) >> 3 & 3) as u8;
        [colour[0] ^ more, colour[1] ^ more, colour[2] ^ more, 255]
    }))
}

#[test]
fn those_that_come_late_do_not_move_what_is_read() {
    let stage = Stage::new();
    let reader = Reader::new();
    let first = stage.file("0.png", slow([60, 60, 60, 255]));
    for n in 1..24 {
        std::fs::hard_link(&first, stage.folder.join(format!("{n}.png"))).unwrap();
    }
    let part = |n| format!("第 {n} 段\n\n![](<{n}.png>)\n\n接着 {n} 句\n\n");
    let text: String = (0..24).map(part).collect();
    let path = stage.file("late.md", &text);
    for (key, times) in [(VK_NEXT, 2), (VK_NEXT, 3), (VK_END, 1)] {
        let shown = stage.show(&path);
        shown.resize(800, 800);
        for _ in 0..times {
            press(shown, &[], key);
        }
        // Some that is seen from now on. One below a picture may be moved down by it, and the first one may not.
        let seen = |n: &i32| !reader.areas(shown, &format!("第 {n} 段")).is_empty();
        let n = (0..24).find(seen).unwrap();
        let what = format!("第 {n} 段");
        let is = reader.place(shown, &what);
        // It is said a little later.
        until("it is said", || !shown.says().contains("第 1 行起"));
        let line = || {
            let says = shown.says();
            let line = says
                .split("行起")
                .next()
                .and_then(|s| s.split("第 ").nth(1));
            line.and_then(|n| n.trim().parse::<u32>().ok())
                .unwrap_or_else(|| panic!("{says}"))
        };
        let first = line();
        let (since, mut looks, mut dots) = (Instant::now(), 0, 0);
        while since.elapsed() < Duration::from_secs(3) {
            assert_eq!(
                reader.place(shown, &what),
                is,
                "{what} after {:?}",
                since.elapsed()
            );
            // Of a picture at the top, which has a line before it and one behind it, it is the part of it that is gone past that
            // says the line, and it gets higher as it comes.
            let now = line();
            assert!(now.abs_diff(first) <= 1, "{now} was {first}");
            dots = area(shown, [60, 60, 60, 255]).map_or(dots, |at| at[3]);
            looks += 1;
        }
        println!("{key:?} {times}: {what} stays at {is:?} in {looks} looks, {dots} high");
        shown.keep(&format!("late-{times}"));
        assert!(dots > 100, "none came");
        // The other way the text is the one that was read as well.
        for _ in 0..3 {
            press(shown, &[], VK_PRIOR);
        }
        stage.show(&stage.file("else.md", "x"));
    }
}

#[test]
fn the_keys_stay_at_a_link_when_pictures_come() {
    let stage = Stage::new();
    let reader = Reader::new();
    let first = stage.file("0.png", slow(RED));
    let mut text = format!("{}\n{}\n", "|".repeat(7), "|-".repeat(6) + "|");
    for n in 0..36 {
        if n > 0 {
            std::fs::hard_link(&first, stage.folder.join(format!("{n}.png"))).unwrap();
        }
        text.push_str(&format!(
            "| ![]({n}.png) {}",
            if n % 6 == 5 { "|\n" } else { "" }
        ));
    }
    let text = format!("[甲](https://a.example) [乙](https://b.example)\n\n{text}");
    let (path, other) = (stage.file("page.md", text), stage.file("before.md", "x"));
    let come_after = || {
        let shown = stage.show(&other);
        // Not as [`Stage::show`] does, which waits for the pictures.
        stage.choose(&path);
        until("the text", || {
            let says = shown.says();
            says.starts_with("page.md") && says.contains('%')
        });
        press(shown, &[], VK_TAB);
        press(shown, &[], VK_TAB);
        // With each picture that comes there is a new tree to read. Whoever goes through the old one just then finds nothing at
        // its end, but never another link, and finds this one the next time.
        let is_at = |name: &str| {
            let found = (0..20).find_map(|_| at_link(&reader, shown));
            assert_eq!(found.as_deref(), Some(name));
        };
        let there = || {
            let is_red = |dot: &&[u8; 3]| dot[0] > 150 && dot[1] < 60 && dot[2] < 60;
            shown.look(shown.content).dots.iter().filter(is_red).count()
        };
        let (mut looks, mut since) = (vec![there()], Instant::now());
        while since.elapsed() < Duration::from_millis(700) || looks == [0] {
            assert!(since.elapsed() < Duration::from_secs(12), "none came");
            is_at("乙");
            let now = there();
            if looks.last() != Some(&now) {
                looks.push(now);
                since = Instant::now();
            }
        }
        println!("{looks:?}");
        press(shown, &[VK_SHIFT], VK_TAB);
        is_at("甲");
        looks.len() > 1
    };
    let is_done = (0..5).any(|_| come_after());
    assert!(is_done, "all of them came before the keys did");
}

#[test]
fn others_may_do_what_they_like_with_the_files() {
    let stage = Stage::new();
    let reader = Reader::new();
    let five = ["gone", "moved", "other", "broken", "same"];
    for name in five {
        stage.file(&format!("{name}.png"), png(&plain((60, 60), RED)));
    }
    // So far away that it is let go of.
    let much = "很多字\n\n".repeat(200);
    let text: String = five
        .iter()
        .map(|name| format!("![{name}]({name}.png)\n\n"))
        .collect();
    let path = stage.file("five.md", format!("{text}{much}![远](far.png)\n"));
    let shown = stage.show(&path);
    shown.resize(800, 900);
    comes(shown, RED);
    until("all five", || area(shown, RED).unwrap()[3] > 5 * 60);
    let is = shown.look(shown.content);
    let at = |name: &str| stage.folder.join(name);
    std::fs::remove_file(at("gone.png")).unwrap();
    std::fs::rename(at("moved.png"), at("elsewhere.png")).unwrap();
    std::fs::write(at("other.png"), png(&plain((60, 60), BLUE))).unwrap();
    std::fs::write(at("broken.png"), b"\x89PNG\r\n\x1a\n").unwrap();
    nap(400);
    assert!(
        is.dots == shown.look(shown.content).dots,
        "it stays as it was"
    );
    shown.key(VK_F5);
    reads(&reader, shown, "[图片：gone｜找不到图片｜gone.png]");
    reads(&reader, shown, "[图片：moved｜找不到图片｜moved.png]");
    reads(
        &reader,
        shown,
        "[图片：broken｜图片已损坏，或内容与类型不符｜broken.png]",
    );
    comes(shown, BLUE);
    comes(shown, RED);
    // The document itself is another one: no picture of the one that is shown is looked for any more.
    stage.file("far.png", png(&plain((60, 60), GREEN)));
    std::fs::write(&path, "![远](far.png)\n").unwrap();
    until("it is known", || {
        let all = shown.buttons();
        all.iter().any(|(_, name)| name == "重新加载")
    });
    shown.key(VK_END);
    reads(
        &reader,
        shown,
        "[图片：远｜文档已更改，重新加载后才读取图片｜far.png]",
    );
    shown.keep("changed");
    shown.key(VK_F5);
    comes(shown, GREEN);
    assert_eq!(all(&reader, shown), "[图片：远]");
}

/// However often it is loaded while what is beside it leads now here and now there.
#[test]
fn nothing_from_outside_is_seen_whenever_a_link_is_changed() {
    let stage = Stage::new();
    let at = |name: &str| stage.folder.join(name);
    for folder in ["doc/in", "out"] {
        std::fs::create_dir_all(at(folder)).unwrap();
    }
    stage.file("doc/in/a.png", png(&plain((60, 60), GREEN)));
    stage.file("out/a.png", png(&plain((60, 60), RED)));
    let path = stage.file("doc/race.md", "![](link/a.png)\n\n![](in/a.png)\n");
    let shown = stage.show(&path);
    /// However the test ends, the other thread does too.
    struct Ends<'a>(&'a AtomicBool);
    impl Drop for Ends<'_> {
        fn drop(&mut self) {
            self.0.store(true, Relaxed);
        }
    }
    let is_over = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let _ends = Ends(&is_over);
        scope.spawn(|| {
            let link = at("doc/link");
            // What `mklink` does takes longer than all the rest.
            junction(&at("doc/one"), &at("out"));
            junction(&at("doc/two"), &at("doc/in"));
            while !is_over.load(Relaxed) {
                for one in ["doc/one", "doc/two"] {
                    if std::fs::rename(at(one), &link).is_ok() {
                        nap(2);
                        while std::fs::rename(&link, at(one)).is_err() && !is_over.load(Relaxed) {
                            nap(1);
                        }
                    }
                }
            }
        });
        let (since, mut times) = (Instant::now(), 0);
        while since.elapsed() < Duration::from_secs(8) {
            shown.key(VK_F5);
            for _ in 0..3 {
                assert_eq!(area(shown, RED), None, "after {times}");
            }
            times += 1;
        }
        println!("{times} times");
        assert!(times > 30);
    });
    shown.becomes("。排版。");
}

#[test]
fn it_is_picked_copied_and_read_like_a_letter() {
    let stage = Stage::new();
    let reader = Reader::new();
    stage.file("a.png", png(&plain((100, 60), RED)));
    stage.file("b.png", png(&plain((20, 10), GREEN)));
    let text = "前 ![甲图](a.png) 后\n\n| 一 | 二 |\n|---|---|\n| ![格](b.png) | [![链](b.png) 字](#x) |\n\n![](no.png)\n";
    let shown = stage.show(&stage.file("pick.md", text));
    let red = comes(shown, RED);
    comes(shown, GREEN);
    reads(&reader, shown, "[图片｜找不到图片｜no.png]");
    shown.keep("pick");
    let (x, y) = ((red[0] + 50) as i32, (red[1] + 30) as i32);
    click(shown.content, (x, y));
    assert_eq!(reader.picked(shown), "");
    mouse(shown.content, WM_LBUTTONDBLCLK, (x, y));
    mouse(shown.content, WM_LBUTTONUP, (x, y));
    assert_eq!(reader.picked(shown), "[图片：甲图]");
    let marked = area(shown, RED);
    assert!(marked != Some(red), "one sees that it is");
    // From the letter before it to the one after it.
    let from = reader.place(shown, "前").0;
    drag(shown.content, from, reader.place(shown, "后").1);
    assert_eq!(reader.picked(shown), "前 [图片：甲图] 后");
    // What is found is what is seen, which its description is not.
    press(shown, &[VK_CONTROL], VK_F);
    until("the field", || field(shown).is_some());
    write(shown, "甲图");
    shown.becomes("“甲图”：找不到");
    write(shown, "no.png");
    shown.becomes("“no.png”：1 / 1");
    press(shown, &[], VK_ESCAPE);
    // A screen reader has it where it is, with what it shows.
    for name in ["甲图", "格", "链", "找不到图片｜no.png"] {
        let one = reader.find(shown, UIA_ImageControlTypeId, name);
        assert_eq!(name_of(&one), name);
    }
}

/// Each as large as a camera has them, of every kind, gone through from one end to the other as fast as it goes.
#[test]
fn both_processes_take_no_more_than_300_mb_with_many_large_ones() {
    let stage = Stage::new();
    stage.show(&stage.file("before.md", "x"));
    let idle = (0..20).map(|_| (nap(20), memory().0).1).max().unwrap();
    let photo = Dots::new((6_000, 4_000), |x, y| {
        [(x / 24) as u8, (y / 16) as u8, (x ^ y) as u8, 255]
    });
    let small = Dots::new((5_000, 3_000), |x, y| {
        [(x / 20) as u8, (y / 12) as u8, 90, 255]
    });
    // One of that kind has 256 colours.
    let few = Dots::new((5_000, 3_000), |x, y| {
        [(x / 320) as u8 * 16, (y / 200) as u8 * 16, 0, 255]
    });
    let huge = Dots::new((5_600, 4_800), |x, y| {
        [(x / 28) as u8, 40, (y / 24) as u8, 255 - (x / 50) as u8]
    });
    let clear = Png {
        clear: true,
        ..Png::default()
    };
    let kinds = [
        ("jpg", make::jpeg_so(&photo, None, None, true)),
        ("png", make::png(&photo, clear)),
        ("webp", make::webp(&small, false, None, None)),
        ("jpeg", make::jpeg(&photo, Some(&notes(6)))),
        ("tif", make::tiff(std::slice::from_ref(&small), Some(1))),
        ("bmp", make::bmp(&small)),
        ("gif", make::gif(&few, 1, false)),
        // Nearly as much as one alone may take.
        ("webp", make::webp(&huge, true, None, None)),
    ];
    drop((photo, small, few, huge));
    let mut text = String::new();
    for n in 0..100 {
        let (kind, content) = &kinds[n % kinds.len()];
        let first = stage.folder.join(format!("{}.{kind}", n % kinds.len()));
        let name = format!("{n}.{kind}");
        if n < kinds.len() {
            stage.file(&name, content);
        } else {
            std::fs::hard_link(&first, stage.folder.join(&name)).unwrap();
        }
        text.push_str(&format!("第 {n} 段\n\n![]({name})\n\n"));
    }
    drop(kinds);
    let path = stage.file("album.md", text);
    stage.choose(&path);
    let mut most = (0, 0);
    let mut watch = |ms: u64| {
        let since = Instant::now();
        while since.elapsed() < Duration::from_millis(ms) {
            let has = memory();
            if has.0 + has.1 > most.0 + most.1 {
                most = has;
            }
            nap(2);
        }
        most
    };
    watch(1_500);
    let shown = Shown::find().unwrap();
    for (w, h) in [(1_000, 900), (2_400, 1_400)] {
        shown.resize(w, h);
        println!("{w}: {:?}", watch(1_500));
        // As it is, with many of them beside each other, and with one that is larger than the window.
        for notches in [0, -8, 14] {
            if notches != 0 {
                shown.wheel(WM_MOUSEWHEEL, notches, true);
            }
            for (key, times) in [(VK_NEXT, 40), (VK_PRIOR, 10), (VK_END, 1), (VK_HOME, 1)] {
                for _ in 0..times {
                    shown.key(key);
                    watch(30);
                }
                let most = watch(800);
                println!("{w} {notches} {key:?}: {most:?}, {}", shown.says());
            }
            shown.keep(&format!("album-{w}-{notches}"));
        }
    }
    let most = watch(0);
    // None had to be left out or made smaller, but one that takes all there is where other large ones are seen as well.
    let text = all(&Reader::new(), shown);
    let less: Vec<_> = text.lines().filter(|line| line.contains('｜')).collect();
    let is_huge = |line: &&str| {
        let rest = line.strip_prefix("[图片｜内存不足，没有显示图片｜");
        let n = rest.and_then(|rest| rest.strip_suffix(".webp]")?.parse::<usize>().ok());
        n.is_some_and(|n| n % 8 == 7)
    };
    assert!(
        text.contains("第 99 段") && less.iter().all(is_huge),
        "{less:?}"
    );
    assert!(most.0 + most.1 <= MOST, "{most:?} MB");
    // Other files may be written and gone at once, and what they took is free soon.
    let shown = stage.show(&stage.file("after.md", "之后"));
    until("what it had is let go of", || memory().0 <= idle + 10);
    for one in std::fs::read_dir(&stage.folder).unwrap() {
        let path = one.unwrap().path();
        if !path.ends_with("after.md") {
            std::fs::remove_file(path).unwrap();
        }
    }
    assert!(shown.says().starts_with("after.md"));
    stage.remote.tell(Order::Close);
    until("the window is gone", || Shown::find().is_none());
    until("what the window had too", || memory().0 <= idle + 10);
}
