//! Who has the focus, who is above whom, and what the keys do. These take the keyboard and the mouse, so they run only when
//! asked for, one after another, on a computer nobody uses meanwhile:
//!
//! ```sh
//! cargo test -p preview-window --test focus -- --ignored --test-threads 1 --nocapture
//! ```
//!
//! They write only into windows they opened. A key somebody presses, or another window in front, ends the test.
#![cfg(windows)]

mod common;

use std::process::Command;
use std::time::Instant;

use common::hands::*;
use common::reader::*;
use common::*;
use preview_window::desk::Rules;
use preview_window::Said;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Accessibility::UIA_ButtonControlTypeId;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// The source, on the left half of the screen, with the focus.
fn source(stage: &mut Stage) -> Other {
    let other = Other::new("source", (100, 100, 1_200, 900));
    to_front(other.window);
    stage.source = other.window.0 as isize;
    other
}

#[track_caller]
fn in_front(window: HWND) {
    let by = Instant::now() + ms(1_000);
    while front() != window {
        let (is, what) = (title(front()), title(window));
        assert!(Instant::now() < by, "{is:?} is in front of {what:?}");
        nap(5);
    }
}

#[test]
#[ignore = "takes the keyboard"]
fn whoever_types_goes_on_typing() {
    let mut stage = Stage::new();
    let source = source(&mut stage);
    let slow = stage.file("slow.txt", "wait=400 here");
    let bad = stage.file("bad.txt", "wait=200 fail");
    let good = stage.file("good.txt", "good");
    let typed = "abcdefghijklmnopqrstuvwxyz";
    for (n, letter) in typed.chars().enumerate() {
        match n {
            1 => stage.show(&slow, 1),
            8 => stage.follow(&bad, 1),
            14 => stage.follow(&good, 1),
            18 => std::fs::write(&good, "better").unwrap(),
            23 => stage.gone(),
            _ => {}
        }
        // SAFETY: only asks. The low byte is the key.
        let key = unsafe { VkKeyScanW(letter as u16) };
        keys(&[VIRTUAL_KEY(key as u16 & 0xFF)]);
        nap(70);
        assert_eq!(front(), source.window);
    }
    let text = source.text().to_lowercase();
    assert_eq!(text, typed);
}

#[test]
#[ignore = "takes the keyboard and the mouse"]
fn whoever_closes_it_is_where_they_were() {
    let mut stage = Stage::new();
    let source = source(&mut stage);
    let file = stage.file("a.txt", "a");
    // Two that are pinned, which are not to get the focus.
    for _ in 0..2 {
        stage.show(&file, 1);
        until("a new one", ms(2_000), || {
            stage.windows().iter().any(|w| !says(*w).contains("已固定"))
        });
        let all = stage.windows();
        let new = *all.iter().find(|w| !says(**w).contains("已固定")).unwrap();
        stage.sees(new, &["a.txt"], ms(2_000));
        stage.press(new, "固定");
        stage.sees(new, &["已固定"], ms(1_000));
    }
    let pinned = stage.windows();
    for how in ["space", "esc", "alt+f4", "button", "not in front"] {
        stage.show(&file, 1);
        until("a third", ms(2_000), || stage.windows().len() == 3);
        let all = stage.windows();
        let window = *all.iter().find(|w| !pinned.contains(*w)).unwrap();
        stage.sees(window, &["a.txt"], ms(2_000));
        if how != "not in front" {
            let (x, y) = middle(window);
            click(x, y);
            in_front(window);
            nap(100);
        }
        let began = Instant::now();
        match how {
            "space" => keys(&[VK_SPACE]),
            "esc" => keys(&[VK_ESCAPE]),
            "alt+f4" => keys(&[VK_MENU, VK_F4]),
            "button" => {
                let close = rect(stage.button(window, "关闭"));
                click(
                    (close.left + close.right) / 2,
                    (close.top + close.bottom) / 2,
                );
            }
            _ => stage.press(window, "关闭"),
        }
        until("it closes", ms(1_000), || stage.windows() == pinned);
        println!("{how}: {:?}", began.elapsed());
        in_front(source.window);
        nap(150);
        assert_eq!(front(), source.window, "{how}");
    }
    // The one before is small now, so Windows says who is next, and it stays small.
    stage.show(&file, 1);
    until("a third", ms(2_000), || stage.windows().len() == 3);
    let all = stage.windows();
    let window = *all.iter().find(|w| !pinned.contains(*w)).unwrap();
    let (x, y) = middle(window);
    click(x, y);
    in_front(window);
    // SAFETY: the window is this test's.
    unsafe {
        let _ = ShowWindowAsync(source.window, SW_SHOWMINNOACTIVE);
    }
    nap(500);
    keys(&[VK_ESCAPE]);
    until("it closes", ms(1_000), || stage.windows() == pinned);
    nap(300);
    // SAFETY: only asks.
    assert!(unsafe { IsIconic(source.window) }.as_bool());
}

#[test]
#[ignore = "takes the keyboard and the mouse"]
fn it_is_above_its_source_and_below_other_programs() {
    let mut stage = Stage::new();
    let source = source(&mut stage);
    let another = Other::new("another", (300, 300, 1_600, 900));
    let file = stage.file("a.txt", "a");
    to_front(source.window);
    stage.show(&file, 1);
    let window = stage.one();
    stage.sees(window, &["a.txt"], ms(2_000));
    nap(200);
    assert!(above(window, source.window));
    to_front(another.window);
    assert!(above(another.window, window));
    // As from the taskbar.
    to_front(source.window);
    until("above again", ms(500), || above(window, source.window));
    assert_eq!(front(), source.window);
    // By a click, too.
    to_front(another.window);
    click_in(source.window, 20, 300);
    in_front(source.window);
    until("above again", ms(500), || above(window, source.window));

    stage.press(window, "置顶：已关闭");
    to_front(another.window);
    nap(200);
    assert!(above(window, another.window), "it stays on top");
    stage.press(window, "置顶：已开启");
    to_front(source.window);
    to_front(another.window);
    nap(200);
    assert!(above(another.window, window));

    // One that is pinned is like any other.
    to_front(source.window);
    stage.press(window, "固定");
    stage.sees(window, &["已固定"], ms(1_000));
    to_front(another.window);
    to_front(source.window);
    nap(300);
    assert!(above(source.window, window));

    // One that fills the screen does not when somebody goes elsewhere on it.
    stage.show(&file, 1);
    until("a second", ms(2_000), || stage.windows().len() == 2);
    let all = stage.windows();
    let active = *all.iter().find(|w| **w != window).unwrap();
    stage.sees(active, &["a.txt"], ms(2_000));
    let before = rect(active);
    let (x, y) = middle(active);
    click(x, y);
    in_front(active);
    keys(&[VK_F11]);
    until("it fills the screen", ms(1_000), || {
        rect(active) == screen()
    });
    keys(&[VK_F11]);
    until("as before", ms(1_000), || rect(active) == before);
    keys(&[VK_F11]);
    until("it fills the screen", ms(1_000), || {
        rect(active) == screen()
    });
    keys(&[VK_ESCAPE]);
    until("as before", ms(1_000), || rect(active) == before);
    keys(&[VK_F11]);
    until("it fills the screen", ms(1_000), || {
        rect(active) == screen()
    });
    to_front(another.window);
    until("as before", ms(1_000), || rect(active) == before);
    assert_eq!(front(), another.window);
}

#[test]
#[ignore = "takes the keyboard and the mouse"]
fn who_goes_elsewhere_may_leave_it_behind() {
    let mut stage = Stage::new();
    let source = source(&mut stage);
    let another = Other::new("another", (300, 300, 900, 700));
    let file = stage.file("a.txt", "a");
    to_front(source.window);
    stage.show(&file, 1);
    let pinned = stage.one();
    stage.sees(pinned, &["a.txt"], ms(2_000));
    stage.press(pinned, "固定");
    assert_eq!(stage.heard(ms(1_000)), Some(Said::Left));
    stage.show(&file, 1);
    until("a second", ms(2_000), || stage.windows().len() == 2);
    // Not wanted yet.
    to_front(another.window);
    nap(400);
    assert_eq!(stage.windows().len(), 2);
    to_front(source.window);
    stage.set(Rules {
        leave: true,
        ..Rules::default()
    });
    let all = stage.windows();
    let active = *all.iter().find(|w| **w != pinned).unwrap();
    for _ in 0..3 {
        let (x, y) = middle(active);
        click(x, y);
        in_front(active);
        nap(150);
        to_front(source.window);
    }
    // To the taskbar and back is not elsewhere.
    keys(&[VK_LWIN, VK_B]);
    nap(400);
    assert_eq!(stage.windows().len(), 2);
    to_front(source.window);
    // Nor is it to look who there is.
    down(VK_MENU);
    down(VK_TAB);
    up(VK_TAB);
    nap(700);
    let there = stage.windows().len();
    // The one that is in front now is Windows' own.
    escape();
    up(VK_MENU);
    assert_eq!(there, 2);
    nap(300);
    to_front(source.window);
    assert_eq!(stage.windows().len(), 2);
    let began = Instant::now();
    to_front(another.window);
    until("it goes", ms(1_000), || stage.windows() == [pinned]);
    println!(
        "gone after {:?} with 100 ms of the test's own",
        began.elapsed()
    );
    assert!(began.elapsed() <= ms(300));
    assert_eq!(front(), another.window);
    assert_eq!(stage.heard(ms(1_000)), Some(Said::Left));
}

#[test]
#[ignore = "takes the keyboard and the mouse"]
fn the_keys_go_round_and_a_held_one_counts_once() {
    let mut stage = Stage::new();
    let source = source(&mut stage);
    let file = stage.file("a.txt", "a");
    stage.show(&file, 1);
    let window = stage.one();
    stage.sees(window, &["a.txt"], ms(2_000));
    let (x, y) = middle(window);
    click(x, y);
    in_front(window);
    let content = focused();
    let count = stage.buttons(window).len();
    let round = |shift: bool| {
        let mut all = Vec::new();
        for _ in 0..=count {
            if shift {
                keys(&[VK_SHIFT, VK_TAB]);
            } else {
                keys(&[VK_TAB]);
            }
            nap(40);
            all.push(title(focused()));
        }
        assert_eq!(focused(), content, "{all:?}");
        all.pop();
        all
    };
    let there = round(false);
    println!("{there:?}");
    assert_eq!(there.len(), count);
    let mut back = round(true);
    back.reverse();
    assert_eq!(there, back);
    keys(&[VK_TAB]);
    keys(&[VK_TAB]);
    nap(50);
    assert!(title(focused()).starts_with("置顶"));
    picture(window, "focus");
    // On a button it is the button that Space and Enter press, however long.
    keys(&[VK_SPACE]);
    nap(100);
    assert_eq!(title(focused()), "置顶：已开启");
    hold(VK_RETURN, ms(700));
    nap(100);
    assert_eq!(title(focused()), "置顶：已关闭");
    // It stays there when the file is read again, and when it is another one.
    keys(&[VK_F5]);
    let next = stage.file("b.txt", "b");
    stage.follow(&next, 1);
    stage.sees(window, &["b.txt"], ms(2_000));
    assert_eq!(title(focused()), "置顶：已关闭");
    // The one with the focus goes: what is left has it.
    for _ in 0..=count {
        if title(focused()).starts_with("打开（") {
            break;
        }
        keys(&[VK_TAB]);
        nap(40);
    }
    assert!(title(focused()).starts_with("打开（"));
    let program = stage.file("photo.jpg.bat", "@exit");
    stage.follow(&program, 1);
    stage.sees(window, &["photo.jpg.bat"], ms(2_000));
    assert_eq!(focused(), content);
    assert_eq!(stage.buttons(window).len(), count - 2);
    keys(&[VK_RETURN]);
    nap(300);
    assert_eq!(front(), window, "it does not run");
    // Held, it closes this one, and what is behind it hears of no Space but the rest of it.
    hold(VK_SPACE, ms(900));
    assert!(stage.windows().is_empty());
    assert_eq!(front(), source.window);
    nap(300);
    assert!(stage.windows().is_empty());
}

/// Files of a kind that only this test knows, which are opened with a window of its own.
struct Kind {
    /// Its extension, and what Windows calls it.
    name: String,
}

impl Kind {
    fn keys(name: &str) -> [String; 2] {
        ["", "."].map(|dot| format!(r"HKCU\Software\Classes\{dot}{name}"))
    }

    fn reg(arguments: &[&str]) -> bool {
        let done = Command::new("reg").args(arguments).output();
        done.unwrap().status.success()
    }

    fn new() -> Kind {
        let named = |n| format!("previewwindowtest{}x{n}", std::process::id());
        // One that nobody has: it is deleted when the test ends.
        let is_free = |name: &String| Kind::keys(name).iter().all(|k| !Kind::reg(&["query", k]));
        let kind = Kind {
            name: (0..100).map(named).find(is_free).unwrap(),
        };
        let command = format!("\"{WORKER}\" --other \"opened {}\"", std::process::id());
        let [class, extension] = Kind::keys(&kind.name);
        let add =
            |key: &str, what: &str| assert!(Kind::reg(&["add", key, "/ve", "/d", what, "/f"]));
        add(&extension, &kind.name);
        for key in [class, extension] {
            add(&format!(r"{key}\shell\open\command"), &command);
        }
        kind
    }
}

impl Drop for Kind {
    fn drop(&mut self) {
        // What it opened does not stay, whatever became of the test.
        if let Some(opened) = find(&format!("opened {}", std::process::id())) {
            // SAFETY: the window is one this test had opened.
            let _ = unsafe { PostMessageW(Some(opened), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }
        for key in Kind::keys(&self.name) {
            let _ = Command::new("reg").args(["delete", &key, "/f"]).output();
        }
    }
}

#[test]
#[ignore = "takes the clipboard, and gives it back if there was text"]
fn the_path_is_copied_or_it_is_said_that_it_is_not() {
    let stage = Stage::new();
    let Some(before) = clipboard() else {
        println!("there is something else than text on it, which would be lost");
        return;
    };
    let words = Words::hear();
    let file = stage.file("复制 me.txt", "a");
    let keep = || Kept {
        before: before.clone(),
        ours: file.to_str().unwrap().into(),
    };
    let kept = keep();
    stage.show(&file, 1);
    let window = stage.one();
    stage.sees(window, &["复制 me.txt"], ms(2_000));
    // As one who hears what it is presses it: what a window says the moment it is there may reach nobody.
    words.until("复制 me.txt");
    stage.press(window, "复制路径");
    words.until("已复制路径");
    assert_eq!(clipboard().as_deref(), file.to_str());
    drop(kept);
    assert_eq!(clipboard().as_ref(), Some(&before));
    // Another program has it.
    let _kept = keep();
    let held = Held::new();
    stage.press(window, "复制路径");
    words.until("没有复制成功");
    drop(held);
    assert_eq!(clipboard().unwrap(), before);
}

#[test]
#[ignore = "takes the screen"]
fn a_screen_reader_has_all_of_it() {
    let mut stage = Stage::new();
    let source = source(&mut stage);
    let words = Words::hear();
    let files: Vec<_> = (0..20)
        .map(|n| stage.file(&format!("many-{n}.txt"), "some"))
        .collect();
    stage.show(&files[0], 1);
    let window = stage.one();
    words.until("many-0.txt。some");
    words.took();
    for file in &files[1..] {
        stage.follow(file, 1);
        nap(60);
    }
    words.until("many-19.txt。some");
    let said = words.took();
    assert_eq!(said.len(), 1, "only the last one: {said:?}");
    let bad = stage.file("bad.txt", "fail");
    stage.follow(&bad, 2);
    words.until("损坏");
    std::fs::write(&bad, "fail again").unwrap();
    stage.press(window, "固定");
    words.until("已固定");
    println!("{:?}", words.took());
    assert_eq!(front(), source.window);
    for (name, kind, enabled, focus) in words.buttons(window) {
        println!("{name}");
        assert!(!name.is_empty() && kind == UIA_ButtonControlTypeId && enabled && focus);
    }
}

#[test]
#[ignore = "takes the screen"]
fn a_screen_reader_goes_through_a_card_line_by_line() {
    let stage = Stage::new();
    let words = Words::hear();
    let folder = stage.at("box");
    std::fs::create_dir_all(folder.join("in")).unwrap();
    std::fs::write(folder.join("in").join("f"), "12345").unwrap();
    stage.show(&folder, 1);
    let window = stage.one();
    stage.sees(
        window,
        &["名称：box", "文件：1", "文件夹：1", "总大小：5 字节"],
        ms(2_000),
    );
    nap(300);
    let lines = words.lines(window);
    let says: Vec<_> = lines.iter().map(|(says, _)| says.as_str()).collect();
    assert_eq!(says.len(), 6, "{says:?}");
    assert_eq!((says[0], says[2]), ("名称：box", "文件：1"));
    assert!(lines.windows(2).all(|two| two[0].1.bottom <= two[1].1.top));
    // Once, however often it was drawn: what it came to is not said again.
    words.until("总大小：5 字节");
    nap(500);
    let said = words.took();
    let times = said.iter().filter(|s| s.contains("总大小：5 字节")).count();
    assert_eq!(times, 1, "{said:?}");
    // The next has other lines, and none of the last.
    let file = stage.file("a.lnk", "no shortcut");
    stage.follow(&file, 1);
    stage.sees(window, &["快捷方式已损坏"], ms(2_000));
    nap(300);
    let lines = words.lines(window);
    assert!(
        lines.iter().all(|(says, _)| !says.contains("box")),
        "{lines:?}"
    );
    words.until("快捷方式已损坏");
}

#[test]
#[ignore = "takes the keyboard and the mouse"]
fn enter_opens_it_once_and_the_program_has_the_focus() {
    let mut stage = Stage::new();
    let kind = Kind::new();
    let name = format!("doc.{}", kind.name);
    let source = source(&mut stage);
    let file = stage.file(&name, "a");
    let opened = format!("opened {}", std::process::id());
    let close = || {
        let mut count = 0;
        while let Some(window) = find(&opened) {
            // SAFETY: the window is one this test had opened.
            let _ = unsafe { SendMessageW(window, WM_CLOSE, None, None) };
            count += 1;
            nap(100);
        }
        count
    };
    for pin in [false, true] {
        to_front(source.window);
        stage.show(&file, 1);
        let window = stage.one();
        stage.sees(window, &[&name], ms(2_000));
        if pin {
            stage.press(window, "固定");
        }
        let (x, y) = middle(window);
        click(x, y);
        in_front(window);
        hold(VK_RETURN, ms(2_000));
        until("it is opened", ms(5_000), || find(&opened).is_some());
        in_front(find(&opened).unwrap());
        nap(1_500);
        assert_eq!(front(), find(&opened).unwrap());
        assert_eq!(stage.windows().len(), usize::from(pin));
        assert_eq!(close(), 1, "once");
        assert_eq!(source.text(), "", "no Enter is left for another window");
    }
    // What is not there any more is not opened, and that is said.
    let window = stage.one();
    std::fs::remove_file(&file).unwrap();
    stage.press(window, "打开（");
    nap(1_500);
    picture(window, "not-opened");
    assert_eq!(stage.windows(), [window]);
    assert!(find(&opened).is_none());
}

#[test]
#[ignore = "takes the keyboard and the mouse"]
fn who_picks_a_program_gets_it_and_who_does_not_keeps_the_preview() {
    let mut stage = Stage::new();
    let kind = Kind::new();
    let name = format!("doc.{}", kind.name);
    let source = source(&mut stage);
    let file = stage.file(&name, "a");
    let opened = format!("opened {}", std::process::id());
    let words = Words::hear();
    for picks in [false, true] {
        to_front(source.window);
        stage.show(&file, 1);
        let window = stage.one();
        stage.sees(window, &[&name], ms(2_000));
        let (x, y) = middle(window);
        click(x, y);
        in_front(window);
        stage.press(window, "打开方式");
        until("the dialog", ms(8_000), || {
            words.dialog(&kind.name).is_some()
        });
        nap(1_500);
        let dialog = words.dialog(&kind.name).unwrap();
        if picks {
            words.pick(dialog);
            until("it is opened", ms(8_000), || find(&opened).is_some());
            until("it closes", ms(3_000), || stage.windows().is_empty());
            assert_eq!(front(), find(&opened).unwrap());
            // SAFETY: the window is one this test had opened.
            let _ = unsafe { SendMessageW(find(&opened).unwrap(), WM_CLOSE, None, None) };
        } else {
            words.cancel(dialog);
            until("no dialog", ms(5_000), || {
                words.dialog(&kind.name).is_none()
            });
            nap(5_500);
            assert_eq!(stage.windows(), [window]);
            assert!(find(&opened).is_none());
            stage.close();
        }
    }
}

#[test]
#[ignore = "takes the keyboard and the mouse"]
fn the_mouse_has_it_as_any_other_window() {
    let mut stage = Stage::new();
    let _source = source(&mut stage);
    let file = stage.file("a.png", "size:600x400");
    stage.show(&file, 1);
    let window = stage.one();
    stage.sees(window, &["a.png"], ms(2_000));
    let first = rect(window);
    let slow = stage.file("slow.png", "wait=500 size:1200x300");
    // By its name, while another file comes.
    let (x, y) = ((first.left + first.right) / 2, first.top + 30);
    stage.follow(&slow, 1);
    drag((x, y), (x + 200, y + 100), ms(1_200));
    let moved = rect(window);
    println!("{first:?} {moved:?}");
    assert_eq!((moved.left - first.left, moved.top - first.top), (200, 100));
    assert_eq!(moved.right - moved.left, first.right - first.left);
    stage.sees(window, &["1200x300"], ms(2_000));
    assert_eq!(rect(window), moved);
    // By its edge, too.
    stage.follow(&file, 1);
    stage.sees(window, &["600x400"], ms(2_000));
    stage.follow(&slow, 1);
    let edge = (moved.right - 8, (moved.top + moved.bottom) / 2);
    drag(edge, (edge.0 + 150, edge.1), ms(1_200));
    let wide = rect(window);
    assert_eq!((wide.left, wide.right), (moved.left, moved.right + 150));
    // Most of it over the edge of the screen: some stays there to take hold of.
    let low = work().bottom - 5;
    let name = (wide.left + 300, wide.top + 30);
    drag(name, (name.0, low), ms(300));
    let left = rect(window);
    println!("{left:?}");
    assert!(left.top + units(36) <= work().bottom);
    // Its own buttons for the size.
    // SAFETY: the window is this test's.
    unsafe { SetWindowPos(window, None, 300, 200, 900, 700, SWP_NOZORDER).unwrap() };
    in_front(window);
    let at = |name| {
        let at = rect(stage.button(window, name));
        ((at.left + at.right) / 2, (at.top + at.bottom) / 2)
    };
    // SAFETY: only asks.
    let is_large = || unsafe { IsZoomed(window) }.as_bool();
    let most = at("最大化");
    let point = LPARAM(((most.1 << 16) | most.0) as isize);
    // SAFETY: only asks.
    let hit = unsafe { SendMessageW(window, WM_NCHITTEST, None, Some(point)) };
    assert_eq!(hit.0 as u32, HTMAXBUTTON, "Windows shows where it can go");
    click(most.0, most.1);
    until("it is large", ms(1_000), is_large);
    let least = at("还原");
    click(least.0, least.1);
    until("it is not", ms(1_000), || !is_large());
    // Win and an arrow, as for any.
    keys(&[VK_LWIN, VK_LEFT]);
    nap(700);
    let half = rect(window);
    println!("{half:?}");
    let work = work();
    assert!((half.right - (work.left + work.right) / 2).abs() <= units(16));
    assert!((half.bottom - work.bottom).abs() <= units(16));
    escape();
}
