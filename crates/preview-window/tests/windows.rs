//! The windows as they are on the screen, with readers that take as long as a file says.
//!
//! All but the first take the screen for a while, and some the keyboard and the mouse, so they run only when asked for, one
//! after another, on a computer nobody uses meanwhile:
//!
//! ```sh
//! cargo test -p preview-window --test windows -- --ignored --test-threads 1 --nocapture
//! ```
#![cfg(windows)]

mod common;

use std::time::Instant;

use common::*;
use preview_window::desk::Rules;
use preview_window::Said;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::*;

#[test]
fn it_shows_what_is_asked_for_and_leaves_nothing() {
    let stage = Stage::new();
    let first = stage.file("first.txt", "one");
    let second = stage.file("second.png", "two part");
    stage.show(&first, 1);
    let window = stage.one();
    stage.sees(window, &["first.txt", "one"], ms(3_000));
    stage.follow(&second, 3);
    stage.sees(
        window,
        &["second.png", "two", "已选取 3 个项目", "只显示了一部分"],
        ms(3_000),
    );
    assert_eq!(title(window), "second.png");
    stage.press(window, "固定");
    stage.sees(window, &["second.png", "已固定"], ms(3_000));
    assert_eq!(stage.heard(ms(3_000)), Some(Said::Left));
    // It does not follow any more, and nobody asked for another.
    stage.follow(&first, 1);
    nap(200);
    assert_eq!(stage.windows(), [window]);
    assert!(says(window).contains("second.png"));
    stage.show(&first, 1);
    until("another one", ms(3_000), || stage.windows().len() == 2);
    for window in stage.windows() {
        stage.press(window, "关闭");
    }
    until("both are gone", ms(3_000), || stage.windows().is_empty());
    assert_eq!(stage.heard(ms(3_000)), Some(Said::Left));
    assert_eq!(stage.heard(ms(3_000)), Some(Said::Empty(4)));
    until("no reader is left", ms(3_000), || stage.readers() == 0);
}

#[test]
#[ignore = "takes the screen"]
fn the_word_that_it_is_read_comes_only_after_a_while() {
    let stage = Stage::new();
    stage.set(Rules {
        skip: vec!["mp4".into()],
        ..Rules::default()
    });
    // A reader that starts takes some of the time as well.
    for (wait, loads) in [(0, false), (400, true), (3_000, true)] {
        let file = stage.file(&format!("w{wait}.txt"), &format!("wait={wait} here"));
        let began = Instant::now();
        stage.show(&file, 1);
        let mut seen = Vec::new();
        let mut first = None;
        while seen.last().is_none_or(|s: &String| !s.contains("here")) {
            assert!(began.elapsed() < ms(6_000), "{seen:?}");
            for window in stage.windows() {
                first.get_or_insert(began.elapsed());
                let says = says(window);
                if seen.last() != Some(&says) {
                    seen.push(says);
                }
            }
            nap(2);
        }
        println!(
            "{wait}: seen after {first:?}, all after {:?}: {seen:?}",
            began.elapsed()
        );
        assert_eq!(seen.iter().any(|s| s.contains("正在读取")), loads);
        assert!(first.unwrap() <= ms(200));
        stage.close();
    }
    for (name, line, says) in [
        ("bad.txt", "fail", "损坏"),
        ("film.mp4", "x", "略过预览"),
        ("empty.txt", "", "文件是空的"),
    ] {
        let file = stage.file(name, line);
        stage.show(&file, 1);
        let window = stage.one();
        stage.sees(window, &[name, says], ms(2_000));
        stage.close();
    }
}

#[test]
#[ignore = "takes the screen"]
fn what_is_written_is_all_of_one_file_however_fast_they_change() {
    let stage = Stage::new();
    let waits = [10, 700, 90, 5_000, 200, 30];
    let files: Vec<_> = (0..30)
        .map(|n| {
            let fails = if n % 7 == 3 { "fail" } else { "" };
            let line = format!("wait={} content-of-{n}. {fails}", waits[n % 6]);
            stage.file(&format!("file-{n}.txt"), &line)
        })
        .collect();
    stage.show(&files[0], 1);
    let window = stage.one();
    let check = || {
        let says = says(window);
        if let Some((_, of)) = says.split_once("content-of-") {
            let n = of.split('.').next().unwrap();
            assert!(says.starts_with(&format!("file-{n}.txt")), "{says}");
        }
        says
    };
    for file in &files[1..] {
        stage.follow(file, 1);
        let by = Instant::now() + ms(100);
        while Instant::now() < by {
            check();
            nap(3);
        }
    }
    let last = Instant::now();
    while last.elapsed() < ms(6_500) {
        let says = check();
        if last.elapsed() > ms(200) {
            assert!(says.starts_with("file-29.txt"), "{says}");
        }
        nap(10);
    }
    assert!(says(window).contains("content-of-29"));
    // One that is done with its file is gone as well.
    assert!(stage.readers() <= 1);
}

#[test]
#[ignore = "takes the screen"]
fn it_is_in_the_middle_and_of_the_size_of_its_content() {
    let stage = Stage::new();
    let work = work();
    let middle =
        |r: windows::Win32::Foundation::RECT| ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
    let center = middle(work);
    let near = |a: (i32, i32), b: (i32, i32)| (a.0 - b.0).abs() <= 2 && (a.1 - b.1).abs() <= 2;
    let most = |r: windows::Win32::Foundation::RECT| {
        (r.right - r.left) * 4 <= (work.right - work.left) * 3
            && (r.bottom - r.top) * 4 <= (work.bottom - work.top) * 3
    };
    let sizes = ["100x50", "3000x1000", "1000x4000", "10x8000", "words"];
    for size in sizes {
        let file = stage.file(&format!("{size}.png"), &format!("size:{size}"));
        stage.show(&file, 1);
        let window = stage.one();
        stage.sees(window, &[size], ms(2_000));
        let at = rect(window);
        println!("{size}: {at:?}");
        assert!(most(at) && near(middle(at), center));
        stage.close();
    }
    // One after another it stays where its middle is, and once somebody moved it, all of it stays.
    let files: Vec<_> = sizes
        .iter()
        .map(|s| stage.at(&format!("{s}.png")))
        .collect();
    stage.show(&files[0], 1);
    let window = stage.one();
    for file in &files {
        stage.follow(file, 1);
        stage.sees(window, &[&name(file)], ms(2_000));
        assert!(near(middle(rect(window)), center), "{file:?}");
    }
    // A card does not change it.
    let before = rect(window);
    let bad = stage.file("bad.txt", "fail");
    stage.follow(&bad, 1);
    stage.sees(window, &["bad.txt", "损坏"], ms(2_000));
    assert_eq!(rect(window), before);
    // SAFETY: the window is this test's.
    unsafe {
        SetWindowPos(
            window,
            None,
            50,
            60,
            700,
            500,
            SWP_NOACTIVATE | SWP_NOZORDER,
        )
        .unwrap()
    };
    let moved = rect(window);
    for file in &files {
        stage.follow(file, 1);
        stage.sees(window, &[&name(file)], ms(2_000));
        assert_eq!(rect(window), moved);
    }
    stage.press(window, "重新加载");
    nap(300);
    assert_eq!(rect(window), moved);
    stage.press(window, "全屏");
    until("it fills the screen", ms(1_000), || {
        rect(window) == screen()
    });
    stage.follow(&bad, 1);
    stage.sees(window, &["bad.txt", "损坏"], ms(2_000));
    assert_eq!(rect(window), screen());
    stage.press(window, "退出全屏");
    until("as before", ms(1_000), || rect(window) == moved);
    // As large as can be, all of the inside is on the screen.
    stage.press(window, "最大化");
    nap(300);
    let inside = inside(window);
    println!("inside {inside:?} of {work:?}");
    assert!(inside.left >= work.left && inside.top >= work.top);
    assert!(inside.right <= work.right && inside.bottom <= work.bottom);
    stage.press(window, "全屏");
    until("it fills the screen", ms(1_000), || {
        rect(window) == screen()
    });
    stage.press(window, "退出全屏");
    nap(300);
    // SAFETY: only asks.
    assert!(unsafe { IsZoomed(window) }.as_bool());
    stage.press(window, "还原");
    until("as before", ms(1_000), || rect(window) == moved);
    // At its least, all buttons are there and none on top of another.
    // SAFETY: the window is this test's.
    unsafe { SetWindowPos(window, None, 0, 0, 1, 1, SWP_NOACTIVATE | SWP_NOMOVE).unwrap() };
    let least = rect(window);
    println!(
        "least {:?}",
        (least.right - least.left, least.bottom - least.top)
    );
    let buttons = stage.buttons(window);
    println!("{buttons:?}");
    for (n, (a, name)) in buttons.iter().enumerate() {
        assert!(a.right <= least.right && a.left >= least.left, "{name}");
        assert!(
            (a.right - a.left).min(a.bottom - a.top) >= units(32),
            "{name}"
        );
        for (b, other) in &buttons[..n] {
            let apart =
                a.right <= b.left || b.right <= a.left || a.bottom <= b.top || b.bottom <= a.top;
            assert!(apart, "{name} and {other}");
        }
    }
}

#[test]
#[ignore = "takes the screen"]
fn six_can_be_pinned_and_each_goes_alone() {
    let stage = Stage::new();
    let file = stage.file("a.txt", "a");
    let mut pinned = Vec::new();
    for n in 0..6 {
        stage.show(&file, 1);
        until("one more", ms(2_000), || stage.windows().len() == n + 1);
        let all = stage.windows();
        let window = *all.iter().find(|w| !pinned.contains(*w)).unwrap();
        stage.sees(window, &["a.txt"], ms(2_000));
        let styles = |w| {
            // SAFETY: only asks.
            WINDOW_STYLE(unsafe { GetWindowLongPtrW(w, GWL_STYLE) } as u32)
        };
        assert!(!styles(window).contains(WS_MINIMIZEBOX));
        stage.press(window, "固定：保留");
        stage.sees(window, &["已固定"], ms(2_000));
        assert!(styles(window).contains(WS_MINIMIZEBOX));
        pinned.push(window);
    }
    stage.show(&file, 1);
    until("a seventh", ms(2_000), || stage.windows().len() == 7);
    let seventh = *stage
        .windows()
        .iter()
        .find(|w| !pinned.contains(*w))
        .unwrap();
    stage.sees(seventh, &["a.txt"], ms(2_000));
    stage.press(seventh, "固定：已达 6 个上限");
    nap(300);
    assert!(!says(seventh).contains("已固定"));
    picture(seventh, "seventh");
    stage.press(pinned[2], "关闭");
    until("one is gone", ms(1_000), || stage.windows().len() == 6);
    stage.press(seventh, "固定：保留");
    stage.sees(seventh, &["已固定"], ms(1_000));
    // One on the taskbar stays there when its file changes, and says so afterwards.
    stage.press(pinned[0], "最小化");
    // SAFETY: only asks.
    let small = || unsafe { IsIconic(pinned[0]) }.as_bool();
    until("it is small", ms(1_000), small);
    std::fs::write(&file, "another").unwrap();
    stage.sees(pinned[0], &["文件已更改"], ms(5_000));
    assert!(small());
    stage.press(pinned[0], "重新加载");
    stage.sees(pinned[0], &["another"], ms(2_000));
}

/// Numbers that look like chance and are the same each time.
struct Chance(u64);

impl Chance {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

#[test]
#[ignore = "takes the screen"]
fn whatever_is_done_in_whatever_order_nothing_is_left() {
    let stage = Stage::new();
    let waits = [0, 5, 120, 160, 900];
    let files: Vec<_> = (0..12)
        .map(|n| {
            let fails = if n % 4 == 3 { "fail" } else { "" };
            let line = format!("wait={} content-of-{n}. {fails}", waits[n % 5]);
            stage.file(&format!("file-{n}.txt"), &line)
        })
        .collect();
    let mut chance = Chance(0x2026_1225);
    let front = front();
    let mut handles = Vec::new();
    for round in 0..4 {
        for _ in 0..150 {
            let file = &files[chance.below(files.len())];
            let windows = stage.windows();
            let some = windows.get(chance.below(windows.len().max(1))).copied();
            match (chance.below(10), some) {
                (0..=2, _) | (_, None) => stage.show(file, 1),
                (3..=4, _) => stage.follow(file, 2),
                (5, Some(w)) => stage.try_press(w, "固定"),
                (6, Some(w)) => stage.try_press(w, "重新加载"),
                (7, Some(w)) => stage.try_press(w, "全屏"),
                (8, Some(w)) => stage.try_press(w, "关闭"),
                (_, Some(w)) => stage.try_press(w, "退出全屏"),
            }
            nap([0, 3, 20, 60][chance.below(4)]);
            assert!(stage.windows().len() <= 7);
            for window in stage.windows() {
                let says = says(window);
                if let Some((_, of)) = says.split_once("content-of-") {
                    let n = of.split('.').next().unwrap();
                    assert!(says.starts_with(&format!("file-{n}.txt")), "{says}");
                }
            }
        }
        // One that was asked for last may not be seen yet.
        stage.follow(&files[0], 1);
        stage.gone();
        for window in stage.windows() {
            stage.try_press(window, "关闭");
        }
        until("all are gone", ms(2_000), || stage.windows().is_empty());
        until("no reader is left", ms(3_000), || stage.readers() == 0);
        nap(1_200);
        assert!(stage.windows().is_empty(), "none comes back");
        handles.push(used());
        println!("round {round}: {:?}", handles.last().unwrap());
    }
    assert_eq!(front, common::front(), "the focus was taken");
    // What the first round made for good is there after it.
    let (first, last) = (handles[0], handles[3]);
    assert!(
        last.0 <= first.0 + 4 && last.1 <= first.1 + 4,
        "{handles:?}"
    );
}

#[test]
#[ignore = "takes the screen"]
fn when_the_screens_change_all_of_it_is_on_one() {
    let stage = Stage::new();
    let file = stage.file("a.txt", "a");
    stage.show(&file, 1);
    let window = stage.one();
    stage.sees(window, &["a.txt"], ms(2_000));
    let work = work();
    let far = (work.right - 200, work.bottom - 100);
    let full = screen();
    // SAFETY: the windows are this test's. That a screen changed is told as Windows tells it, to nobody else.
    unsafe {
        SetWindowPos(
            window,
            None,
            far.0,
            far.1,
            5_000,
            900,
            SWP_NOZORDER | SWP_NOACTIVATE,
        )
        .unwrap();
        let hub = stage.hub();
        let size = LPARAM(((full.bottom << 16) | full.right) as isize);
        SendMessageW(hub, WM_DISPLAYCHANGE, Some(WPARAM(32)), Some(size));
    }
    until("it is there", ms(2_000), || {
        let at = rect(window);
        at.left >= work.left
            && at.right <= work.right
            && at.top >= work.top
            && at.bottom <= work.bottom
    });
    let at = rect(window);
    let next = stage.file("b.png", "size:300x300");
    stage.follow(&next, 1);
    stage.sees(window, &["b.png"], ms(2_000));
    assert_eq!(rect(window), at, "it is as somebody made it");
}

/// Switches the colours of the programs for some seconds, as the Settings app does.
#[test]
#[ignore = "takes the screen, and switches the colours of all programs"]
fn when_the_colours_change_it_has_them_too() {
    let stage = Stage::new();
    let file = stage.file("a.txt", "a");
    stage.show(&file, 1);
    let window = stage.one();
    stage.sees(window, &["a.txt"], ms(2_000));
    let before = colours();
    let is = |light: bool| {
        let (chrome, content) = (dot(window, 40, 5), dot(window, 40, -60));
        let back = if light { 0xF6F6F6 } else { 0x202020 };
        chrome == back && content == back
    };
    assert!(is(before));
    // As it was, whatever comes of it.
    struct Back(bool);
    impl Drop for Back {
        fn drop(&mut self) {
            set_colours(self.0);
        }
    }
    let _back = Back(before);
    for light in [!before, before] {
        let since = Instant::now();
        set_colours(light);
        until("it has them", ms(2_000), || is(light));
        println!("after {:?}", since.elapsed());
        nap(300);
        picture(window, if light { "light" } else { "dark" });
    }
}

/// `PREVIEW_SCALE` is a command that sets the scale of the screen to the percentage it is given, and `PREVIEW_SCALES` those to
/// go through, the last one as it was. Windows has no function for that which it tells of.
#[test]
#[ignore = "changes the scale of the screen, if told how"]
fn when_the_scale_changes_it_is_as_sharp_and_all_there() {
    let (Ok(how), Ok(all)) = (
        std::env::var("PREVIEW_SCALE"),
        std::env::var("PREVIEW_SCALES"),
    ) else {
        return;
    };
    let stage = Stage::new();
    let file = stage.file("a.txt", "a");
    stage.show(&file, 1);
    let window = stage.one();
    stage.sees(window, &["a.txt"], ms(2_000));
    stage.press(window, "固定");
    let moved = stage.file("b.txt", "b");
    stage.show(&moved, 1);
    until("a second", ms(2_000), || stage.windows().len() == 2);
    let all: Vec<i32> = all.split(',').map(|s| s.parse().unwrap()).collect();
    let set = |scale: i32| {
        let mut words = how.split(' ');
        let mut command = std::process::Command::new(words.next().unwrap());
        let done = command.args(words).arg(scale.to_string()).status();
        done.is_ok_and(|done| done.success())
    };
    /// As it was, whatever becomes of the test.
    struct Back<F: Fn(i32) -> bool>(F, i32);
    impl<F: Fn(i32) -> bool> Drop for Back<F> {
        fn drop(&mut self) {
            if !(self.0)(self.1) {
                println!("  THE SCALE IS NOT AS IT WAS");
            }
        }
    }
    let back = Back(set, *all.last().unwrap());
    for scale in all {
        assert!(set(scale));
        let is_so = |window| {
            let close = rect(stage.button(window, "关闭"));
            close.right - close.left == 36 * scale / 100
        };
        // Windows itself takes some time before it says so.
        let told = Instant::now();
        // SAFETY: only asks.
        let of = |w| unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(w) } as i32;
        for window in stage.windows() {
            until("Windows says so", ms(5_000), || {
                of(window) == 96 * scale / 100
            });
            let since = Instant::now();
            until("it is so", ms(300), || is_so(window));
            println!("{scale} %: {:?} and {:?}", told.elapsed(), since.elapsed());
        }
        nap(1_000);
        let work = work();
        for (n, window) in stage.windows().into_iter().enumerate() {
            let at = inside(window);
            println!("{at:?} in {work:?}");
            assert!(at.left >= work.left && at.top >= work.top);
            assert!(at.right <= work.right && at.bottom <= work.bottom);
            picture(window, &format!("scale-{scale}-{n}"));
        }
    }
    // The last one was as it was.
    std::mem::forget(back);
}

/// How numbers are written, until it is dropped: one part of that.
struct Written(u32, Option<Vec<u16>>);

impl Written {
    fn set(what: u32, to: &[u16]) -> windows::core::Result<()> {
        // SAFETY: the text ends with a 0 and outlives the call, and so do the others.
        unsafe {
            use windows::core::{w, PCWSTR};
            use windows::Win32::Globalization::*;
            let user = GetUserDefaultLCID();
            SetLocaleInfoW(user, what, PCWSTR(to.as_ptr()))?;
            let what = LPARAM(w!("intl").as_ptr() as isize);
            let (how, none) = (SMTO_ABORTIFHUNG, WPARAM(0));
            SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, none, what, how, 200, None);
        }
        Ok(())
    }

    fn new(what: u32, to: &str) -> Written {
        let to: Vec<u16> = to.encode_utf16().chain([0]).collect();
        let mut before = vec![0; 16];
        // SAFETY: no more is written than there is room for.
        unsafe {
            use windows::Win32::Globalization::*;
            let length = GetLocaleInfoEx(None, what, Some(&mut before));
            assert!(length > 0);
            before.truncate(length as usize);
        }
        if before == to {
            return Written(what, None);
        }
        let written = Written(what, Some(before));
        Written::set(what, &to).unwrap();
        written
    }
}

impl Drop for Written {
    fn drop(&mut self) {
        let Some(before) = &self.1 else {
            return;
        };
        if let Err(error) = Written::set(self.0, before) {
            println!("  NUMBERS ARE NOT WRITTEN AS THEY WERE: {error}");
        }
    }
}

#[test]
#[ignore = "takes the screen, and changes how all programs write numbers for a second"]
fn numbers_are_written_as_they_are_set_and_at_once() {
    use windows::Win32::Globalization::{LOCALE_SDECIMAL, LOCALE_SGROUPING, LOCALE_STHOUSAND};
    // Whatever is set here.
    let _usual = [
        (LOCALE_SDECIMAL, "."),
        (LOCALE_SGROUPING, "3;0"),
        (LOCALE_STHOUSAND, ","),
    ]
    .map(|(what, to)| Written::new(what, to));
    let stage = Stage::new();
    let folder = stage.at("box");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("f"), [0; 1_536]).unwrap();
    stage.show(&folder, 1);
    let window = stage.one();
    stage.sees(window, &["总大小：1.5 KB（1,536 字节）"], ms(2_000));
    {
        let _other = Written::new(LOCALE_STHOUSAND, "'");
        stage.sees(window, &["总大小：1.5 KB（1'536 字节）"], ms(1_000));
    }
    stage.sees(window, &["总大小：1.5 KB（1,536 字节）"], ms(1_000));
}

#[test]
#[ignore = "takes the screen"]
fn a_target_of_any_length_keeps_nobody_waiting() {
    let stage = Stage::new();
    let url = format!("https://example.com/{}\u{7}end", "a b/".repeat(90_000));
    let long = stage.file("long.url", &format!("[InternetShortcut]\r\nURL={url}\r\n"));
    let next = stage.file("next.txt", "here");
    let began = Instant::now();
    stage.show(&long, 1);
    let window = stage.one();
    stage.sees(
        window,
        &["快捷方式", "https://example.com/a b/a b/"],
        ms(3_000),
    );
    println!("seen after {:?}", began.elapsed());
    assert!(began.elapsed() < ms(1_500));
    picture(window, "endless");
    let began = Instant::now();
    stage.follow(&next, 1);
    stage.sees(window, &["here"], ms(3_000));
    println!("the next one after {:?}", began.elapsed());
    assert!(began.elapsed() < ms(1_000));
    stage.close();
}

/// For somebody to look at: see `common::picture`.
#[test]
#[ignore = "takes the screen, and switches the colours of all programs"]
fn cards_of_all_kinds() {
    let stage = Stage::new();
    let folder = stage.at("项目资料");
    std::fs::create_dir_all(folder.join("一").join("二")).unwrap();
    std::fs::write(folder.join("一").join("f"), "12345").unwrap();
    let link = folder.join("一").join("二").join("回到上面");
    let made = std::process::Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .args([&link, &folder])
        .output();
    assert!(made.unwrap().status.success());
    let far = r"file://no-such-computer.invalid/share/setup.exe";
    let shortcut = format!("[InternetShortcut]\r\nURL={far}\r\n");
    let shortcut = stage.file("季度报告.pdf.url", &shortcut);
    let long = format!("{}.unknown", "很长的名字 with spaces ".repeat(8));
    let long = stage.file(&long, "fail");
    let program = stage.file("photo.jpg.exe", "fail");
    let was = colours();
    struct Back(bool);
    impl Drop for Back {
        fn drop(&mut self) {
            set_colours(self.0);
        }
    }
    let _back = Back(was);
    for (light, name) in [(true, "light"), (false, "dark")] {
        set_colours(light);
        nap(300);
        let see = |what: &str, words: &[&str]| {
            let window = stage.one();
            stage.sees(window, words, ms(3_000));
            nap(250);
            picture(window, &format!("{what}-{name}"));
            stage.close();
        };
        stage.show(&folder, 1);
        see("folder", &["至少", "有 1 个链接已略过，没有进入"]);
        stage.show(&shortcut, 1);
        see(
            "shortcut",
            &[
                "没有检查目标是否存在",
                far,
                "目标在其他电脑上",
                "目标是程序",
            ],
        );
        stage.show(&long, 1);
        see("long", &["名称：很长", "大小：4 字节"]);
        stage.show(&program, 1);
        see("program", &["程序"]);
        stage.show(std::path::Path::new(r"C:\"), 1);
        see("drive", &["代号：C:", "可用空间", "使用比例"]);
        stage.show_own(COMPUTER, "此电脑");
        see("computer", &["此电脑", "C:：", "已使用"]);
        stage.show_own(BIN, "回收站");
        see("bin", &["回收站"]);
    }
}
