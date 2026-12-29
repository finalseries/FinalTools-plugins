//! The links of a document, with the mouse, with keys and as a screen reader has them, in the windows that ship. Nothing is opened
//! here: the process that would do so writes down what it is told.
#![cfg(windows)]

#[allow(dead_code)]
#[path = "common/reader.rs"]
mod reader;
#[allow(dead_code)]
#[path = "common/stage.rs"]
mod stage;

use std::sync::atomic::{AtomicIsize, Ordering};
use std::time::{Duration, Instant};

use reader::*;
use stage::*;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// What is asked: the address, what there is to say of it, and the buttons, if it is there.
struct Asked {
    to: String,
    says: String,
    buttons: Vec<String>,
}

fn text_of(window: HWND) -> String {
    // SAFETY: only asks, and no more is written than there is room for.
    unsafe {
        let length = SendMessageW(window, WM_GETTEXTLENGTH, None, None).0 as usize;
        let mut text = vec![0_u16; length + 1];
        let (room, to) = (WPARAM(text.len()), LPARAM(text.as_mut_ptr() as isize));
        SendMessageW(window, WM_GETTEXT, Some(room), Some(to));
        String::from_utf16_lossy(&text[..length])
    }
}

/// Those of the window that nobody can write in and that are seen.
fn fields(shown: Shown) -> Vec<HWND> {
    let (mut at, mut all) = (None, Vec::new());
    // SAFETY: only asks.
    unsafe {
        while let Ok(one) = FindWindowExW(Some(shown.window), at, w!("EDIT"), PCWSTR::null()) {
            let style = GetWindowLongW(one, GWL_STYLE);
            if style & ES_READONLY != 0 && style as u32 & WS_VISIBLE.0 != 0 {
                all.push(one);
            }
            at = Some(one);
        }
    }
    all
}

fn button(shown: Shown, name: &str) -> Option<HWND> {
    let all = shown.buttons();
    let found = all.iter().find(|(_, title)| title.starts_with(name));
    found.map(|(button, _)| *button)
}

fn asked(shown: Shown) -> Option<Asked> {
    let fields = fields(shown);
    let is_one = |name: &String| {
        ["打开这个网址", "复制网址", "取消（Esc）", "关闭说明（Esc）"].contains(&&**name)
    };
    let buttons = shown.buttons().into_iter().map(|(_, name)| name);
    fields.first().map(|to| Asked {
        to: text_of(*to),
        says: fields
            .get(1)
            .map_or_else(String::new, |says| text_of(*says)),
        buttons: buttons.filter(is_one).collect(),
    })
}

#[track_caller]
fn asks(shown: Shown) -> Asked {
    until("something is asked", || asked(shown).is_some());
    asked(shown).unwrap()
}

#[track_caller]
fn asks_nothing(shown: Shown) {
    heard(shown);
    until("nothing is asked", || asked(shown).is_none());
}

/// So long that whoever clicks now does it once more.
fn rest() {
    // SAFETY: only asks.
    nap(u64::from(unsafe { GetDoubleClickTime() }) + 60);
}

fn invoke(reader: &Reader, shown: Shown, name: &str) {
    let link = reader.find(shown, UIA_HyperlinkControlTypeId, name);
    // SAFETY: as a screen reader does.
    unsafe {
        let does: IUIAutomationInvokePattern =
            link.GetCurrentPatternAs(UIA_InvokePatternId).unwrap();
        does.Invoke().unwrap();
    }
    heard(shown);
}

/// The key goes down so many times, and does not come up.
fn hold(shown: Shown, key: VIRTUAL_KEY, times: usize) {
    for n in 0..times {
        let before = if n == 0 { 0 } else { 1 << 30 };
        let to = Some(focus(shown));
        let key = WPARAM(key.0.into());
        // SAFETY: the window is this process's.
        unsafe { PostMessageW(to, WM_KEYDOWN, key, LPARAM(1 | before)) }.unwrap();
        heard(shown);
    }
}

fn let_go(shown: Shown, key: VIRTUAL_KEY) {
    let key = WPARAM(key.0.into());
    // SAFETY: the window is this process's.
    unsafe { PostMessageW(Some(focus(shown)), WM_KEYUP, key, LPARAM(1)) }.unwrap();
    heard(shown);
}

/// What [`stays`] took the place of.
static OWN: AtomicIsize = AtomicIsize::new(0);

/// The mouse of whoever is at the computer is somewhere else, and Windows says so as soon as it was said to be here. From now on
/// the window does not hear that. What it did so far, for [`let_it_go`].
fn stays(window: HWND) -> isize {
    unsafe extern "system" fn hears(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        // Windows itself has nothing in there, unlike [`mouse`].
        if message == WM_MOUSELEAVE && w.0 == 0 {
            return LRESULT(0);
        }
        // SAFETY: what is there is a procedure of a window's, kept by who put this one in its place.
        unsafe {
            let own: WNDPROC = std::mem::transmute(OWN.load(Ordering::SeqCst));
            CallWindowProcW(own, window, message, w, l)
        }
    }
    // SAFETY: the window is this process's, and its own procedure is there as long as it.
    unsafe {
        OWN.store(GetWindowLongPtrW(window, GWLP_WNDPROC), Ordering::SeqCst);
        SetWindowLongPtrW(window, GWLP_WNDPROC, hears as *const () as isize)
    }
}

fn let_it_go(window: HWND, own: isize) {
    // SAFETY: that is what was there before.
    unsafe { SetWindowLongPtrW(window, GWLP_WNDPROC, own) };
}

const WEB: &str = "https://a.example/B?c=%22d&e=中文#f";

#[test]
fn it_is_opened_once_and_only_after_all_of_it_was_seen() {
    let stage = Stage::new();
    let reader = Reader::new();
    let text = format!("# 甲\n\n看[这里]({WEB})，或[写信](mailto:a@b.example?subject=c)。\n");
    let shown = stage.show(&stage.file("page.md", text));
    let at = reader.place(shown, "这里").0;
    click(shown.content, at);
    let is = asks(shown);
    shown.keep("asks");
    assert_eq!(is.to, WEB);
    assert_eq!(is.says, "网域：a.example");
    assert_eq!(is.buttons, ["打开这个网址", "复制网址", "取消（Esc）"]);
    has_focus(shown, button(shown, "取消").unwrap());
    // Whoever only looks opens nothing, nor does whoever asks the other way each time.
    press(shown, &[], VK_ESCAPE);
    asks_nothing(shown);
    has_focus(shown, shown.content);
    for how in ["取消", "Enter", "outside"] {
        click(shown.content, reader.place(shown, "这里").0);
        asks(shown);
        rest();
        match how {
            "取消" => shown.press(how),
            "Enter" => press(shown, &[], VK_RETURN),
            _ => click(shown.content, (5, 5)),
        }
        asks_nothing(shown);
        has_focus(shown, shown.content);
        assert_eq!(at_link(&reader, shown).as_deref(), Some("这里"), "{how}");
    }
    assert_eq!(stage.led(), "");
    click(shown.content, reader.place(shown, "这里").0);
    asks(shown);
    rest();
    let open = button(shown, "打开这个").unwrap();
    // As fast as somebody's hand may be.
    for _ in 0..3 {
        mouse(open, WM_LBUTTONDOWN, (5, 5));
        mouse(open, WM_LBUTTONUP, (5, 5));
    }
    until("it is opened", || !stage.led().is_empty());
    asks_nothing(shown);
    nap(300);
    assert_eq!(stage.led(), format!("link {WEB}\n"));
    assert!(Shown::find().is_some());
    has_focus(shown, shown.content);
    // A mail.
    invoke(&reader, shown, "写信");
    let is = asks(shown);
    assert_eq!((&*is.to, &*is.says), ("mailto:a@b.example?subject=c", ""));
    press(shown, &[], VK_TAB);
    press(shown, &[], VK_TAB);
    has_focus(shown, button(shown, "打开这个").unwrap());
    press(shown, &[], VK_RETURN);
    until("the mail", || stage.led().lines().count() == 2);
    assert!(stage.led().ends_with("link mailto:a@b.example?subject=c\n"));
}

#[test]
fn all_of_them_are_reached_by_keys_alone() {
    let stage = Stage::new();
    let reader = Reader::new();
    let more: String = (0..60).map(|n| format!("填充 {n} 段\n\n")).collect();
    let text = format!(
        "[一](https://one.example) 和 [二 **粗**](#尾)\n\n| [三](x:y) | 值 |\n|---|---|\n\
        | 甲 | [![图](a.png)](https://four.example) |\n\n{more}[五](https://five.example)\n\n{more}## 尾\n\n\
        [六](https://six.example)\n"
    );
    let shown = stage.show(&stage.file("page.md", text));
    let picture = "[图片：图｜找不到图片｜a.png]";
    assert_eq!(at_link(&reader, shown), None);
    let all = ["一", "二 粗", "三", picture, "五", "六"];
    for name in all {
        press(shown, &[], VK_TAB);
        assert_eq!(at_link(&reader, shown).as_deref(), Some(name));
        // It is seen, wherever it is.
        reader.place(shown, name);
    }
    shown.keep("at-a-link");
    // From the last one on to the buttons, and to the last one again.
    press(shown, &[], VK_TAB);
    assert_ne!(focus(shown), shown.content);
    press(shown, &[VK_SHIFT], VK_TAB);
    has_focus(shown, shown.content);
    assert_eq!(at_link(&reader, shown).as_deref(), Some("六"));
    for name in all.iter().rev().skip(1) {
        press(shown, &[VK_SHIFT], VK_TAB);
        assert_eq!(at_link(&reader, shown).as_deref(), Some(*name));
    }
    // As long as Enter is held nothing is asked, nor is what is asked answered.
    hold(shown, VK_RETURN, 5);
    assert!(asked(shown).is_none());
    let_go(shown, VK_RETURN);
    assert_eq!(asks(shown).to, "https://one.example");
    hold(shown, VK_RETURN, 5);
    assert!(asked(shown).is_some());
    let_go(shown, VK_RETURN);
    asks_nothing(shown);
    // In it there is nothing but what is asked, round and round.
    press(shown, &[], VK_RETURN);
    asks(shown);
    let mut ring = Vec::new();
    for _ in 0..5 {
        ring.push(focus(shown));
        press(shown, &[], VK_TAB);
    }
    let [to, says] = fields(shown)[..] else {
        panic!("two fields");
    };
    let named = |name| button(shown, name).unwrap();
    assert_eq!(
        ring,
        [
            named("取消"),
            to,
            says,
            named("打开这个"),
            named("复制网址")
        ]
    );
    // Nothing that is for the content is done there.
    for key in [VK_F3, VK_R, VK_T, VK_DOWN] {
        press(shown, &[], key);
    }
    press(shown, &[VK_CONTROL], VK_F);
    assert_eq!(asked(shown).unwrap().to, "https://one.example");
    assert!(shown.says().contains("排版"));
    press(shown, &[], VK_ESCAPE);
    asks_nothing(shown);
    assert!(Shown::find().is_some(), "Esc closes one thing at a time");
    // Into the document it goes at once, and on from there.
    press(shown, &[], VK_TAB);
    press(shown, &[], VK_RETURN);
    assert!(asked(shown).is_none());
    reader.place(shown, "六");
    press(shown, &[], VK_TAB);
    assert_eq!(at_link(&reader, shown).as_deref(), Some("六"));
    // Space is not for it.
    press(shown, &[], VK_SPACE);
    until("it is closed", || Shown::find().is_none());
    assert_eq!(stage.led(), "");
}

#[test]
fn what_is_not_opened_says_why() {
    let stage = Stage::new();
    let reader = Reader::new();
    let long = format!("https://a.example/{}", "a".repeat(2_031));
    let all: Vec<(&str, &str)> = vec![
        ("file:///C:/a.txt", "file:///C:/a.txt"),
        ("JavaScript:alert(1)", "JavaScript:alert(1)"),
        ("java&#115;cript:alert(1)", "javascript:alert(1)"),
        ("<java\u{200B}script:a>", "java%E2%80%8Bscript:a"),
        ("vbscript:a", "vbscript:a"),
        ("data:text/html,a", "data:text/html,a"),
        ("ms-settings:display", "ms-settings:display"),
        ("other.md", "other.md"),
        (
            "C:/Windows/System32/calc.exe",
            "C:/Windows/System32/calc.exe",
        ),
        ("//server.invalid/share", "//server.invalid/share"),
        ("https:a.example", "https:a.example"),
        ("<https://a.example\\b>", "https://a.example\\b"),
        (
            "mailto:a@b.example?attach=C:/a",
            "mailto:a@b.example?attach=C:/a",
        ),
        (&long, &long[..2_048]),
    ];
    let mut text = String::new();
    for (n, (dest, _)) in all.iter().enumerate() {
        text.push_str(&format!("- [第{n}个]({dest})\n"));
    }
    text.push_str("- [可以](https://a.example)\n");
    let shown = stage.show(&stage.file("page.md", text));
    shown.keep("blocked");
    for (n, (_, to)) in all.iter().enumerate() {
        invoke(&reader, shown, &format!("第{n}个"));
        let is = asks(shown);
        assert_eq!(&is.to, to);
        assert_eq!(is.buttons, ["复制网址", "关闭说明（Esc）"], "{to}");
        has_focus(shown, button(shown, "关闭说明").unwrap());
        if n == 0 {
            shown.keep("not-opened");
        }
        press(shown, &[], VK_RETURN);
        asks_nothing(shown);
    }
    let is_long = |says: &str| says.contains("前 2,048 个字符");
    invoke(&reader, shown, "第13个");
    assert!(is_long(&asks(shown).says));
    assert_eq!(stage.led(), "");
}

#[test]
fn whose_address_it_is_can_be_seen() {
    let stage = Stage::new();
    let reader = Reader::new();
    let text = "[甲](https://p\u{430}ypal.example) [乙](https://bank.example@evil.example/a) \
        [https://bank.example](https://evil.example/) [丁](<https://a.example/\u{202E}gpj>)\n";
    let shown = stage.show(&stage.file("page.md", text));
    let of = |name: &str| {
        invoke(&reader, shown, name);
        let is = asks(shown);
        press(shown, &[], VK_ESCAPE);
        asks_nothing(shown);
        is
    };
    let is = of("甲");
    assert_eq!(is.to, "https://p\u{430}ypal.example");
    assert!(
        is.says.contains("网域：xn--pypal-4ve.example"),
        "{}",
        is.says
    );
    assert!(is.says.contains("英文以外"), "{}", is.says);
    let is = of("乙");
    assert!(is.says.contains("真正的网域是 evil.example"), "{}", is.says);
    let is = of("https://bank.example");
    assert!(is.says.contains("网域：evil.example"), "{}", is.says);
    assert!(is.says.contains("另一个网址"), "{}", is.says);
    assert_eq!(of("丁").to, "https://a.example/%E2%80%AEgpj");
    invoke(&reader, shown, "丁");
    asks(shown);
    rest();
    shown.press("打开这个");
    until("it is opened", || !stage.led().is_empty());
    assert_eq!(stage.led(), "link https://a.example/%E2%80%AEgpj\n");
}

#[test]
fn nothing_of_the_document_before_is_opened() {
    let stage = Stage::new();
    let reader = Reader::new();
    let text = "[甲](https://a.example)\n\n[乙](https://b.example)\n";
    let path = stage.file("page.md", text);
    let other = stage.file("other.md", "# 别的\n");
    let mut shown = stage.show(&path);
    for how in ["file", "F5", "raw"] {
        invoke(&reader, shown, "甲");
        asks(shown);
        rest();
        match how {
            "file" => shown = stage.show(&other),
            "F5" => press(shown, &[], VK_F5),
            _ => shown.press("原始文字"),
        }
        asks_nothing(shown);
        until("the focus is in the content", || {
            focus(shown) == shown.content
        });
        // Whatever was pressed before that.
        for name in ["打开这个网址", "复制网址", "取消（Esc）", "关闭说明（Esc）"]
        {
            let mut at = None;
            // SAFETY: as Windows says that a button was pressed, though nobody sees it.
            unsafe {
                while let Ok(one) =
                    FindWindowExW(Some(shown.window), at, w!("Button"), PCWSTR::null())
                {
                    if text_of(one) == name {
                        let id = LPARAM(one.0 as isize);
                        SendMessageW(shown.window, WM_COMMAND, None, Some(id));
                    }
                    at = Some(one);
                }
            }
        }
        stage.show(&other);
        shown = stage.show(&path);
    }
    invoke(&reader, shown, "甲");
    asks(shown);
    press(shown, &[], VK_F4);
    // SAFETY: as by the taskbar.
    unsafe { PostMessageW(Some(shown.window), WM_CLOSE, WPARAM(0), LPARAM(0)) }.unwrap();
    until("it is closed", || Shown::find().is_none());
    nap(300);
    assert_eq!(stage.led(), "");
}

#[test]
fn many_clicks_ask_once_and_answer_nothing() {
    let stage = Stage::new();
    let reader = Reader::new();
    let shown = stage.show(&stage.file("page.md", "[甲](https://a.example)\n"));
    let at = reader.place(shown, "甲").0;
    // SAFETY: only asks.
    let most = Duration::from_millis(unsafe { GetDoubleClickTime() }.into());
    // A busy computer may be too slow for that, which says nothing: these are not one after another then.
    let clicks = || {
        let led = stage.led();
        let mut last = Instant::now();
        click(shown.content, at);
        asks(shown);
        let open = button(shown, "打开这个").unwrap();
        // On what was asked meanwhile as well, and longer than two clicks take.
        for n in 0..12 {
            let (window, at) = if n % 2 == 0 {
                (shown.content, at)
            } else {
                (open, (5, 5))
            };
            let message = if n % 4 == 0 {
                WM_LBUTTONDBLCLK
            } else {
                WM_LBUTTONDOWN
            };
            let before = std::mem::replace(&mut last, Instant::now());
            mouse(window, message, at);
            mouse(window, WM_LBUTTONUP, at);
            if before.elapsed() >= most {
                return false;
            }
            assert!(asked(shown).is_some(), "click {n}");
            nap(40);
        }
        assert_eq!(stage.led(), led);
        true
    };
    let is_done = (0..10).any(|_| {
        let is_done = clicks();
        if !is_done {
            // One of them may have been an answer.
            nap(1_500);
            if asked(shown).is_some() {
                press(shown, &[], VK_ESCAPE);
            }
        }
        is_done
    });
    assert!(is_done, "the computer is too slow");
    has_focus(shown, button(shown, "取消").unwrap());
    let led = stage.led();
    rest();
    click(shown.content, at);
    asks_nothing(shown);
    assert_eq!(stage.led(), led);
}

#[test]
fn there_is_room_for_what_is_asked_in_any_window() {
    let stage = Stage::new();
    let reader = Reader::new();
    let long = format!(
        "https://user@{}.example/{}",
        "a".repeat(60),
        "b/".repeat(900)
    );
    let text = format!("[https://other.example]({long})\n\n[短](https://a.example)\n");
    let shown = stage.show(&stage.file("page.md", text));
    let seen = |window: HWND| {
        let (mut at, mut inside) = (RECT::default(), RECT::default());
        // SAFETY: only asks.
        unsafe {
            GetWindowRect(window, &mut at).unwrap();
            GetWindowRect(shown.window, &mut inside).unwrap();
        }
        assert!(at.right - at.left > 20 && at.bottom - at.top > 10, "{at:?}");
        assert!(at.top > inside.top && at.bottom < inside.bottom, "{at:?}");
        at
    };
    for (w, h) in [(1_000, 800), (640, 420), (100, 100)] {
        shown.resize(w, h);
        invoke(&reader, shown, "https://other.example");
        assert_eq!(asks(shown).to, long);
        shown.drawn();
        shown.keep(&format!("asks-{w}"));
        let mut all: Vec<RECT> = fields(shown).into_iter().map(seen).collect();
        assert_eq!(all.len(), 2);
        let buttons =
            ["打开这个", "复制网址", "取消"].map(|name| seen(button(shown, name).unwrap()));
        all.extend(buttons);
        for (n, one) in all.iter().enumerate() {
            for other in &all[..n] {
                let is_apart = one.top >= other.bottom || one.left >= other.right;
                assert!(is_apart, "{w}: {one:?} {other:?}");
            }
        }
        press(shown, &[], VK_ESCAPE);
        asks_nothing(shown);
    }
}

#[test]
fn it_is_seen_where_a_link_leads_before_anything_is_asked() {
    let stage = Stage::new();
    let reader = Reader::new();
    let text = "[甲](https://a.example/somewhere) 乙\n\n[丙](https://nobody.example)\n";
    let shown = stage.show(&stage.file("page.md", text));
    shown.focus();
    heard(shown);
    // The last line of the window: that is no part of the content.
    let status = || {
        let look = shown.look(shown.window);
        let from = look.dots.len() - 20 * look.size.0;
        look.dots[from..].to_vec()
    };
    let before = status();
    let at = reader.place(shown, "甲").0;
    let own = stays(shown.content);
    // Whoever goes on with the keys sees where these are, and whoever moves the mouse after that where that is.
    press(shown, &[], VK_TAB);
    press(shown, &[], VK_TAB);
    until("where the keys are", || status() != before);
    let second = status();
    mouse(shown.content, WM_MOUSEMOVE, at);
    until("where the mouse is", || status() != second);
    let first = status();
    assert!(first != before);
    press(shown, &[VK_SHIFT], VK_TAB);
    press(shown, &[], VK_TAB);
    // Windows says that again and again.
    mouse(shown.content, WM_MOUSEMOVE, at);
    until("where the keys are", || status() == second);
    mouse(shown.content, WM_MOUSEMOVE, (at.0 + 1, at.1));
    until("where the mouse is", || status() == first);
    shown.keep("hovers");
    // It comes back from elsewhere to where it was.
    press(shown, &[VK_SHIFT], VK_TAB);
    press(shown, &[], VK_TAB);
    until("where the keys are", || status() == second);
    mouse(shown.content, WM_MOUSELEAVE, at);
    mouse(shown.content, WM_MOUSEMOVE, (at.0 + 1, at.1));
    until("where the mouse is", || status() == first);
    // The keys leave it.
    press(shown, &[VK_SHIFT], VK_TAB);
    press(shown, &[VK_SHIFT], VK_TAB);
    shown.focus();
    heard(shown);
    let ((x, y), _) = reader.place(shown, "乙");
    mouse(shown.content, WM_MOUSEMOVE, (x + 200, y));
    until("nothing any more", || status() == before);
    mouse(shown.content, WM_MOUSEMOVE, at);
    until("where it leads", || status() != before);
    let_it_go(shown.content, own);
    mouse(shown.content, WM_MOUSELEAVE, at);
    until("nothing any more", || status() == before);
    press(shown, &[], VK_TAB);
    until("where it leads", || status() != before);
    shown.keep("leads");
    let link = reader.find(shown, UIA_HyperlinkControlTypeId, "甲");
    // SAFETY: only asks.
    let help = unsafe { link.CurrentHelpText() }.unwrap();
    assert_eq!(
        String::from_utf16_lossy(&help),
        "https://a.example/somewhere"
    );
    // There may be no program for it, which is said there.
    press(shown, &[], VK_TAB);
    let leads = status();
    press(shown, &[], VK_RETURN);
    asks(shown);
    rest();
    shown.press("打开这个");
    until("it was tried", || !stage.led().is_empty());
    until("what came of it", || {
        let now = status();
        now != leads && now != before
    });
    nap(200);
    shown.keep("not-led");
}

/// What others have there is not to be lost: only where nobody works.
#[test]
fn all_of_an_address_is_copied_and_nothing_is_closed() {
    if std::env::var_os("CI").is_none() {
        println!("not here: it writes to the clipboard");
        return;
    }
    let stage = Stage::new();
    let reader = Reader::new();
    let long = format!("https://a.example/{}", "a".repeat(3_000));
    let text = format!("[甲]({WEB}) [乙](file:///C:/a.txt) [丙]({long})\n");
    let shown = stage.show(&stage.file("page.md", text));
    for (name, to) in [("甲", WEB), ("乙", "file:///C:/a.txt"), ("丙", &long)] {
        invoke(&reader, shown, name);
        asks(shown);
        rest();
        shown.press("复制网址");
        until(name, || copied().as_deref() == Some(to));
        assert!(asked(shown).is_some(), "there may be more to do with it");
        press(shown, &[], VK_ESCAPE);
        asks_nothing(shown);
    }
    assert_eq!(stage.led(), "");
}

/// None as long as somebody else has it.
fn copied() -> Option<String> {
    // SAFETY: what is there is text that ends with a 0, and is copied before the clipboard is let go of.
    unsafe {
        OpenClipboard(None).ok()?;
        let text = GetClipboardData(CF_UNICODETEXT.0.into())
            .ok()
            .and_then(|data| {
                let memory = HGLOBAL(data.0);
                let text = PCWSTR(GlobalLock(memory) as *const u16).to_string().ok();
                let _ = GlobalUnlock(memory);
                text
            });
        let _ = CloseClipboard();
        text
    }
}

#[test]
fn what_is_asked_stays_whatever_a_screen_reader_does_meanwhile() {
    let stage = Stage::new();
    let reader = Reader::new();
    let more = "填充\n\n".repeat(60);
    let text = format!("[甲](https://a.example) [乙](https://b.example) [丙](#尾)\n\n{more}# 尾\n");
    let shown = stage.show(&stage.file("page.md", text));
    let others = ["乙", "丙"].map(|name| reader.find(shown, UIA_HyperlinkControlTypeId, name));
    let line = shown.says();
    invoke(&reader, shown, "甲");
    asks(shown);
    for other in &others {
        // SAFETY: as a screen reader does.
        unsafe {
            let does: IUIAutomationInvokePattern =
                other.GetCurrentPatternAs(UIA_InvokePatternId).unwrap();
            does.Invoke().unwrap();
            let _ = other.SetFocus();
        }
        heard(shown);
        assert_eq!(asked(shown).unwrap().to, "https://a.example");
        has_focus(shown, button(shown, "取消").unwrap());
        assert_eq!(at_link(&reader, shown), None);
    }
    press(shown, &[], VK_ESCAPE);
    asks_nothing(shown);
    assert_eq!(at_link(&reader, shown).as_deref(), Some("甲"));
    assert_eq!(shown.says(), line);
}

#[test]
fn one_that_fails_late_says_nothing_of_the_next() {
    let stage = Stage::new();
    let reader = Reader::new();
    let text = "[甲](https://slow.nobody.example) [乙](https://b.example)\n";
    let shown = stage.show(&stage.file("page.md", text));
    let last = || {
        let look = shown.look(shown.window);
        look.dots[look.dots.len() - 20 * look.size.0..].to_vec()
    };
    for name in ["甲", "乙"] {
        invoke(&reader, shown, name);
        asks(shown);
        rest();
        shown.press("打开这个");
        asks_nothing(shown);
    }
    until("both", || stage.led().lines().count() == 2);
    assert!(!stage.led().contains("failed"));
    let before = last();
    until("it fails", || stage.led().contains("failed"));
    nap(400);
    heard(shown);
    assert!(last() == before, "something is said");
    // It is, when it was the last one.
    invoke(&reader, shown, "甲");
    asks(shown);
    rest();
    shown.press("打开这个");
    until("what came of it", || last() != before);
}

#[test]
fn a_long_address_is_beside_the_window_wherever_that_goes() {
    let stage = Stage::new();
    let text = format!("[甲](https://a.example/{})\n", "b/".repeat(150));
    let shown = stage.show(&stage.file("page.md", text));
    let at = |window: HWND| {
        let mut at = RECT::default();
        // SAFETY: only asks.
        unsafe { GetWindowRect(window, &mut at) }.ok().map(|_| at)
    };
    // Others have theirs, which come and go.
    let tip = || {
        let mut last = None;
        // SAFETY: only asks.
        unsafe {
            while let Ok(one) = FindWindowExW(None, last, w!("tooltips_class32"), PCWSTR::null()) {
                let mut process = 0;
                GetWindowThreadProcessId(one, Some(&mut process));
                if process == std::process::id() && IsWindowVisible(one).as_bool() {
                    let place = at(one).filter(|at| at.bottom - at.top > 40);
                    if place.is_some() {
                        return place;
                    }
                }
                last = Some(one);
            }
        }
        None
    };
    let work = || {
        let mut how = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..MONITORINFO::default()
        };
        // SAFETY: only asks, and the structure says how long it is.
        unsafe {
            let screen = MonitorFromWindow(shown.window, MONITOR_DEFAULTTONEAREST);
            assert!(GetMonitorInfoW(screen, &mut how).as_bool());
        }
        how.rcWork
    };
    press(shown, &[], VK_TAB);
    let mut places = Vec::new();
    // None of these is by the edge of the window, as somebody would do it.
    for (x, y, w, h) in [
        (60, 40, 900, 500),
        (200, 90, 900, 500),
        (200, 90, 640, 460),
        (60, work().bottom - 510, 900, 500),
    ] {
        // SAFETY: the window is this process's.
        unsafe {
            SetWindowPos(
                shown.window,
                None,
                x,
                y,
                w,
                h,
                SWP_NOZORDER | SWP_NOACTIVATE,
            )
        }
        .unwrap();
        until("it is beside the window", || {
            let window = at(shown.window).unwrap();
            tip().is_some_and(|tip| {
                // Above the last line of the window where the screen ends below that.
                let is_above = window.bottom + tip.bottom - tip.top > work().bottom;
                let is_beside = if is_above {
                    (window.bottom - 90..window.bottom).contains(&tip.bottom)
                } else {
                    (tip.top - window.bottom).abs() < 30
                };
                let is_there = (tip.left - window.left).abs() < 60;
                is_there && is_beside && tip.right < window.right + 30
            })
        });
        places.push(tip().unwrap());
    }
    assert!(places[0].left != places[1].left);
    press(shown, &[VK_SHIFT], VK_TAB);
    until("the keys are elsewhere", || tip().is_none());
}
