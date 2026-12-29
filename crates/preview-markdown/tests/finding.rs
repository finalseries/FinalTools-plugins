//! What there is in a document, found, picked and gone to, by hand and as a screen reader has it, in the windows that ship.
#![cfg(windows)]

#[allow(dead_code)]
#[path = "common/stage.rs"]
mod stage;

use preview_window::desk::Rules;
use preview_window::Order;
use stage::*;
use windows::core::{w, BSTR, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{ClientToScreen, ScreenToClient};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
use windows::Win32::System::Ole::SafeArrayDestroy;
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Controls::WM_MOUSEHOVER;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// As if that key was pressed with those held, by whoever has the focus.
fn press(shown: Shown, held: &[VIRTUAL_KEY], key: VIRTUAL_KEY) {
    let to = focus(shown);
    let mut keys = [0; 256];
    for held in held {
        keys[usize::from(held.0)] = 0x80;
    }
    // SAFETY: only what is given and taken by the threads of this process.
    unsafe {
        let own = GetCurrentThreadId();
        let theirs = GetWindowThreadProcessId(shown.window, None);
        let _ = AttachThreadInput(own, theirs, true);
        let _ = SetKeyboardState(&keys);
        PostMessageW(Some(to), WM_KEYDOWN, WPARAM(key.0.into()), LPARAM(1)).unwrap();
        // It may be gone, for this.
        let _ = PostMessageW(Some(to), WM_KEYUP, WPARAM(key.0.into()), LPARAM(1));
        heard(shown);
        let _ = SetKeyboardState(&[0; 256]);
        let _ = AttachThreadInput(own, theirs, false);
    }
}

/// Waits until whatever was posted before was done, however busy the computer is: the content gets a sign that nobody sees, after
/// that.
#[track_caller]
fn heard(shown: Shown) {
    let content = Some(shown.content);
    // SAFETY: only asks, and the signs are those of Windows.
    unsafe {
        let now = SendMessageW(shown.content, WM_GETICON, None, None).0;
        let [one, other] = [IDI_WARNING, IDI_QUESTION].map(|n| LoadIconW(None, n).unwrap());
        let next = if now == one.0 as isize { other } else { one }.0 as isize;
        let _ = PostMessageW(content, WM_SETICON, WPARAM(0), LPARAM(next));
        until("the key", || {
            !IsWindow(content).as_bool()
                || SendMessageW(shown.content, WM_GETICON, None, None).0 == next
        });
    }
}

fn focus(shown: Shown) -> HWND {
    let mut how = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..GUITHREADINFO::default()
    };
    // SAFETY: the structure says how long it is.
    unsafe { GetGUIThreadInfo(GetWindowThreadProcessId(shown.window, None), &mut how) }.unwrap();
    how.hwndFocus
}

#[track_caller]
fn has_focus(shown: Shown, window: HWND) {
    until("the focus", || focus(shown) == window);
}

fn seen(shown: Shown, class: PCWSTR) -> Option<HWND> {
    let mut at = None;
    // SAFETY: only asks.
    unsafe {
        while let Ok(one) = FindWindowExW(Some(shown.window), at, class, PCWSTR::null()) {
            if GetWindowLongW(one, GWL_STYLE) as u32 & WS_VISIBLE.0 != 0 {
                return Some(one);
            }
            at = Some(one);
        }
    }
    None
}

fn field(shown: Shown) -> Option<HWND> {
    seen(shown, w!("EDIT"))
}

fn side(shown: Shown) -> Option<HWND> {
    seen(shown, w!("FinalTools.Preview.Side"))
}

/// How wide it is, in dots.
fn width(window: HWND) -> i32 {
    let mut at = RECT::default();
    // SAFETY: only asks.
    unsafe { GetClientRect(window, &mut at) }.unwrap();
    at.right
}

/// How far to the right it begins on the screen, in dots.
fn left(window: HWND) -> i32 {
    let mut at = RECT::default();
    // SAFETY: only asks.
    unsafe { GetWindowRect(window, &mut at) }.unwrap();
    at.left
}

/// Writes that in place of what is in the field.
fn write(shown: Shown, text: &str) {
    let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
    let text = LPARAM(text.as_ptr() as isize);
    // SAFETY: the text outlives the call, and the window is this process's.
    unsafe { SendMessageW(field(shown).unwrap(), WM_SETTEXT, None, Some(text)) };
}

fn mouse(window: HWND, message: u32, (x, y): (i32, i32)) {
    let held = if message == WM_LBUTTONUP { 0 } else { 1 };
    let at = LPARAM((y << 16 | x & 0xFFFF) as isize);
    // SAFETY: the window is this process's.
    unsafe { SendMessageW(window, message, Some(WPARAM(held)), Some(at)) };
}

fn click(window: HWND, at: (i32, i32)) {
    mouse(window, WM_LBUTTONDOWN, at);
    mouse(window, WM_LBUTTONUP, at);
    nap(60);
}

fn drag(window: HWND, from: (i32, i32), to: (i32, i32)) {
    mouse(window, WM_LBUTTONDOWN, from);
    mouse(
        window,
        WM_MOUSEMOVE,
        ((from.0 + to.0) / 2, (from.1 + to.1) / 2),
    );
    mouse(window, WM_MOUSEMOVE, to);
    mouse(window, WM_LBUTTONUP, to);
    nap(60);
}

/// What a screen reader has.
struct Reader(IUIAutomation);

type Element = IUIAutomationElement;

impl Reader {
    fn new() -> Reader {
        // SAFETY: this thread has an apartment as long as it runs.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            Reader(CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).unwrap())
        }
    }

    fn of(&self, window: HWND) -> Element {
        // SAFETY: only asks.
        unsafe { self.0.ElementFromHandle(window) }.unwrap()
    }

    fn inside(&self, of: &Element) -> Vec<Element> {
        let mut all = Vec::new();
        // SAFETY: only asks.
        unsafe {
            let walker = self.0.RawViewWalker().unwrap();
            let mut next = walker.GetFirstChildElement(of);
            while let Ok(one) = next {
                next = walker.GetNextSiblingElement(&one);
                all.push(one);
            }
        }
        all
    }

    /// The first of that kind with that name, however deep.
    #[track_caller]
    fn find(&self, shown: Shown, kind: UIA_CONTROLTYPE_ID, name: &str) -> Element {
        let mut around = vec![self.of(shown.content)];
        while let Some(of) = around.pop() {
            for one in self.inside(&of) {
                if kind_of(&one) == kind && name_of(&one) == name {
                    return one;
                }
                around.push(one);
            }
        }
        panic!("no {name}");
    }

    fn text(&self, shown: Shown) -> IUIAutomationTextPattern {
        // SAFETY: only asks.
        unsafe {
            self.of(shown.content)
                .GetCurrentPatternAs(UIA_TextPatternId)
        }
        .unwrap()
    }

    #[track_caller]
    fn found(&self, shown: Shown, what: &str) -> IUIAutomationTextRange {
        // SAFETY: only asks.
        unsafe {
            let all = self.text(shown).DocumentRange().unwrap();
            let found = all.FindText(&BSTR::from(what), false, false);
            found.unwrap_or_else(|error| panic!("{what}: {error}"))
        }
    }

    /// Where that is seen in the content, in dots of the screen.
    #[track_caller]
    fn areas(&self, shown: Shown, what: &str) -> Vec<RECT> {
        shown.drawn();
        // SAFETY: only asks, and what is there is copied before it is let go of.
        unsafe {
            let all = self.found(shown, what).GetBoundingRectangles().unwrap();
            let mut places = std::ptr::null_mut();
            let count = self.0.SafeArrayToRectNativeArray(all, &mut places).unwrap();
            let copied = match count {
                0 => Vec::new(),
                count => std::slice::from_raw_parts(places, count as usize).to_vec(),
            };
            CoTaskMemFree(Some(places.cast()));
            SafeArrayDestroy(all).unwrap();
            copied
        }
    }

    /// The left end and the right end of the first of those, in the middle of the line, from the corner of the content.
    #[track_caller]
    fn place(&self, shown: Shown, what: &str) -> ((i32, i32), (i32, i32)) {
        let all = self.areas(shown, what);
        let at = all.first().unwrap_or_else(|| panic!("{what} is not seen"));
        let mut from = POINT {
            x: at.left,
            y: (at.top + at.bottom) / 2,
        };
        // SAFETY: only asks.
        let _ = unsafe { ScreenToClient(shown.content, &mut from) };
        let to = from.x + at.right - at.left;
        ((from.x + 1, from.y), (to - 1, from.y))
    }

    fn picked(&self, shown: Shown) -> String {
        shown.drawn();
        // SAFETY: only asks.
        unsafe {
            let all = self.text(shown).GetSelection().unwrap();
            assert_eq!(all.Length().unwrap(), 1);
            said(&all.GetElement(0).unwrap())
        }
    }
}

fn said(range: &IUIAutomationTextRange) -> String {
    // SAFETY: only asks.
    String::from_utf16_lossy(&unsafe { range.GetText(-1) }.unwrap())
}

fn name_of(of: &Element) -> String {
    // SAFETY: only asks.
    String::from_utf16_lossy(&unsafe { of.CurrentName() }.unwrap())
}

fn kind_of(of: &Element) -> UIA_CONTROLTYPE_ID {
    // SAFETY: only asks.
    unsafe { of.CurrentControlType() }.unwrap()
}

fn number(of: &Element, what: UIA_PROPERTY_ID) -> i32 {
    // SAFETY: only asks.
    let value = unsafe { of.GetCurrentPropertyValue(what) }.unwrap();
    i32::try_from(&value).unwrap_or(-1)
}

const PAGE: &str =
    "# 第一章\n\n开头一段，见 [第二章](#第二章)、[没有的](#没有) 和 **粗体** 字。\n\n\
    3. 三号 *斜* 项\n4. 四号\n   - [x] 做完\n   - [ ] 没做\n\n\
    > 引用里的字\n\n| 名 | 值 |\n|---|--:|\n| 甲 | ![图说明](a.png) |\n| 乙 | `代码` |\n\n\
    ```rust\nfn one() {}\n\tlet two = 2;\n```\n\n---\n\n![](b.png)\n\n";

/// With more below than there is room for.
fn page() -> String {
    let more: String = (0..60).map(|n| format!("填充 {n} 段\n\n")).collect();
    format!("{PAGE}{more}## 第二章\n\n到了这里\n\n{more}### 第三章\n\n末尾\n")
}

#[test]
fn it_is_looked_through_as_the_text_is() {
    let stage = Stage::new();
    let reader = Reader::new();
    let shown = stage.show(&stage.file("page.md", page()));
    press(shown, &[VK_CONTROL], VK_F);
    until("the field", || field(shown).is_some());
    let line = field(shown).unwrap();
    has_focus(shown, line);
    write(shown, "第");
    // Three headings, and the one link that says so.
    shown.becomes("搜索“第”：1 / 4");
    assert_eq!(reader.picked(shown), "第");
    write(shown, "章");
    shown.becomes("搜索“章”：1 / 4");
    shown.keep("search");
    for n in [2, 3, 4] {
        press(shown, &[], if n == 2 { VK_F3 } else { VK_RETURN });
        shown.becomes(&format!("：{n} / 4"));
        has_focus(shown, line);
    }
    press(shown, &[], VK_F3);
    shown.becomes("：1 / 4");
    press(shown, &[VK_SHIFT], VK_F3);
    shown.becomes("：4 / 4");
    // It goes on across what is of another kind, and is not found where the source has it only.
    for (what, says) in [
        ("斜 项", "：1 / 1"),
        ("**", "：找不到"),
        ("b.png", "：找不到"),
    ] {
        write(shown, what);
        shown.becomes(&format!("“{what}”{says}"));
    }
    write(shown, "let TWO");
    shown.becomes("“let TWO”：1 / 1");
    // The marks are gone with it, and what is seen stays.
    let marked = shown.look(shown.content);
    press(shown, &[], VK_ESCAPE);
    until("no field", || field(shown).is_none());
    has_focus(shown, shown.content);
    assert_ne!(shown.look(shown.content).dots, marked.dots);
    // Keys go on from there.
    assert_eq!(reader.picked(shown), "");
    press(shown, &[VK_SHIFT], VK_RIGHT);
    assert_eq!(reader.picked(shown), "l");
    // F3 has it again.
    press(shown, &[], VK_F3);
    until("the field again", || field(shown).is_some());
    // Another file has none.
    let shown = stage.show(&stage.file("other.md", "# 第一章\n"));
    until("no field there", || field(shown).is_none());
}

#[test]
fn letters_are_picked_across_everything() {
    let stage = Stage::new();
    let reader = Reader::new();
    let shown = stage.show(&stage.file("page.md", page()));
    shown.resize(900, 1_300);
    let from = reader.place(shown, "开头").0;
    let to = reader.place(shown, "引用里").1;
    drag(shown.content, from, to);
    shown.keep("picked");
    let is =
        "开头一段，见 第二章、没有的 和 粗体 字。\n3. 三号 斜 项\n4. 四号\n☑ 做完\n☐ 没做\n引用里";
    assert_eq!(reader.picked(shown), is);
    // From below, through a table and code.
    let from = reader.place(shown, "let two").1;
    let to = reader.place(shown, "甲").0;
    drag(shown.content, from, to);
    let is = "甲\t[图片：图说明]\n乙\t代码\nfn one() {}\n\tlet two";
    assert_eq!(reader.picked(shown), is);
    // A word, by two clicks.
    let ((x, y), _) = reader.place(shown, "one");
    click(shown.content, (x + 4, y));
    mouse(shown.content, WM_LBUTTONDBLCLK, (x + 4, y));
    mouse(shown.content, WM_LBUTTONUP, (x + 4, y));
    nap(60);
    assert_eq!(reader.picked(shown), "one");
    // By keys from where it was clicked, over the end of what it is in.
    click(shown.content, reader.place(shown, "项").0);
    assert_eq!(reader.picked(shown), "");
    for _ in 0..4 {
        press(shown, &[VK_SHIFT], VK_RIGHT);
    }
    assert_eq!(reader.picked(shown), "项\n4.");
    press(shown, &[VK_SHIFT], VK_LEFT);
    assert_eq!(reader.picked(shown), "项\n4");
    press(shown, &[VK_SHIFT], VK_DOWN);
    let picked = reader.picked(shown);
    assert!(picked.starts_with("项\n4. 四号\n☑"), "{picked}");
    press(shown, &[VK_SHIFT], VK_END);
    press(shown, &[VK_SHIFT, VK_CONTROL], VK_A);
    press(shown, &[VK_CONTROL], VK_A);
    let all = reader.picked(shown);
    assert!(
        all.starts_with("第一章\n开头") && all.ends_with("第三章\n末尾"),
        "{all}"
    );
    assert!(!all.contains("#没有") && !all.contains("a.png"), "{all}");
}

#[test]
fn what_has_nothing_in_it_can_be_gone_through() {
    let stage = Stage::new();
    let reader = Reader::new();
    // Nothing of that is seen.
    let shown = stage.show(&stage.file("nothing.md", "[a]: /b\n"));
    assert!(shown.says().contains("。排版。"), "{}", shown.says());
    for key in [
        VK_DOWN, VK_UP, VK_NEXT, VK_PRIOR, VK_LEFT, VK_RIGHT, VK_HOME, VK_END,
    ] {
        press(shown, &[VK_SHIFT], key);
        press(shown, &[], key);
    }
    click(shown.content, (50, 50));
    assert_eq!(reader.picked(shown), "");
    // The code has no line, and what is clicked on is not the one after it.
    let text = "前\n\n```\n```\n\n中\n\n```\nsome code\n```\n";
    let shown = stage.show(&stage.file("code.md", text));
    let (x, above) = reader.place(shown, "前").1;
    let (_, below) = reader.place(shown, "中").0;
    click(shown.content, (x + 30, (above + below) / 2));
    press(shown, &[VK_SHIFT], VK_RIGHT);
    assert_eq!(reader.picked(shown), "\n");
    press(shown, &[VK_SHIFT], VK_RIGHT);
    assert_eq!(reader.picked(shown), "\n中");
}

#[test]
fn a_cell_is_gone_to_past_the_long_one_beside_it() {
    let stage = Stage::new();
    let reader = Reader::new();
    let long = "字".repeat(5_000);
    let text = format!("|a|b|\n|-|-|\n|{long}|短|\n|下|后|\n");
    let shown = stage.show(&stage.file("long.md", text));
    // SAFETY: only what is asked for is done, by the window.
    unsafe { reader.found(shown, "后").ScrollIntoView(false) }.unwrap();
    until("the last row", || !reader.areas(shown, "后").is_empty());
    click(shown.content, reader.place(shown, "后").1);
    press(shown, &[VK_SHIFT], VK_UP);
    let picked = reader.picked(shown);
    assert!(
        picked.ends_with("\n下\t后") && !picked.contains('字'),
        "{} long",
        picked.len()
    );
}

#[test]
fn what_is_out_to_the_side_is_not_seen_until_it_is_asked_for() {
    let stage = Stage::new();
    let reader = Reader::new();
    let code = format!("start {}finish", "word ".repeat(80));
    let row = |cell: &str| format!("{}\n", format!("|{cell}").repeat(40));
    let table = format!("|头{}\n", "|左".repeat(39))
        + &row("-")
        + &row("a")
        + &format!("{}|右\n", "|b".repeat(39));
    let seen = |shown: Shown| {
        shown.drawn();
        // SAFETY: only asks.
        unsafe {
            let all = reader.text(shown).GetVisibleRanges().unwrap();
            said(&all.GetElement(0).unwrap())
        }
    };
    for (name, text, first, last) in [
        ("code.md", format!("```\n{code}\n```\n"), "start", "finish"),
        ("table.md", table, "头", "右"),
    ] {
        let shown = stage.show(&stage.file(name, text));
        assert!(seen(shown).starts_with(first), "{name}");
        assert!(reader.areas(shown, last).is_empty(), "{name}");
        // SAFETY: only what is asked for is done, by the window.
        unsafe { reader.found(shown, last).ScrollIntoView(true) }.unwrap();
        until(name, || !reader.areas(shown, last).is_empty());
        let now = seen(shown);
        assert!(
            !now.starts_with(first) && now.contains(last),
            "{name}: {now}"
        );
        if name == "table.md" {
            // The same for the cell itself.
            shown.wheel(WM_MOUSEHWHEEL, -90, false);
            let cell = reader.find(shown, UIA_DataItemControlTypeId, last);
            // SAFETY: only asks, and what is asked for is done by the window.
            unsafe {
                assert!(cell.CurrentIsOffscreen().unwrap().as_bool());
                let scroll: IUIAutomationScrollItemPattern =
                    cell.GetCurrentPatternAs(UIA_ScrollItemPatternId).unwrap();
                scroll.ScrollIntoView().unwrap();
                until("the cell", || {
                    shown.drawn();
                    !cell.CurrentIsOffscreen().unwrap().as_bool()
                });
            }
        }
    }
}

#[test]
fn letters_that_are_not_all_of_a_link_are_not_in_it() {
    let stage = Stage::new();
    let reader = Reader::new();
    let shown = stage.show(&stage.file("link.md", "[甲](/x)a ![丙](y)b\n"));
    // What comes after them is one byte: no more than that is too much already.
    // SAFETY: only asks.
    unsafe {
        for (what, kind, count) in [
            ("甲", UIA_HyperlinkControlTypeId, 0),
            ("甲a", UIA_TextControlTypeId, 1),
            ("丙]b", UIA_TextControlTypeId, 1),
        ] {
            let range = reader.found(shown, what);
            assert_eq!(
                kind_of(&range.GetEnclosingElement().unwrap()),
                kind,
                "{what}"
            );
            let inside = range.GetChildren().unwrap().Length().unwrap();
            assert_eq!(inside, count, "{what}");
        }
    }
}

#[test]
fn esc_ends_one_thing_at_a_time() {
    let stage = Stage::new();
    let shown = stage.show(&stage.file("page.md", page()));
    shown.resize(900, 700);
    let wide = width(shown.window);
    press(shown, &[], VK_F11);
    until("all of the screen", || width(shown.window) > wide);
    press(shown, &[VK_CONTROL], VK_F);
    until("the field", || field(shown).is_some());
    press(shown, &[], VK_ESCAPE);
    until("no field", || field(shown).is_none());
    assert!(width(shown.window) > wide);
    press(shown, &[], VK_ESCAPE);
    until("its own size", || width(shown.window) == wide);
    // The headings that are there only for now are one more thing.
    shown.resize(480, 700);
    until("no room", || side(shown).is_none());
    press(shown, &[], VK_T);
    until("the headings", || side(shown).is_some());
    press(shown, &[], VK_ESCAPE);
    until("no headings", || side(shown).is_none());
    has_focus(shown, shown.content);
    press(shown, &[], VK_ESCAPE);
    until("no window", || Shown::find().is_none());
}

#[test]
fn headings_are_gone_to() {
    let stage = Stage::new();
    let reader = Reader::new();
    let shown = stage.show(&stage.file("page.md", page()));
    shown.resize(1_000, 700);
    // They are there from the start.
    until("the headings", || side(shown).is_some());
    shown.keep("headings");
    let list = side(shown).unwrap();
    let entries = reader.inside(&reader.of(list));
    let names: Vec<_> = entries.iter().map(name_of).collect();
    assert_eq!(names, ["第一章", "第二章", "第三章"]);
    let levels = entries.iter().map(|e| number(e, UIA_LevelPropertyId));
    assert_eq!(levels.collect::<Vec<_>>(), [1, 2, 3]);
    let is_first = |what: &str| {
        shown.drawn();
        reader.place(shown, what).0 .1 < 60
    };

    // By keys: to it, down, and Enter.
    for _ in 0..30 {
        if focus(shown) != list {
            press(shown, &[], VK_TAB);
        }
    }
    has_focus(shown, list);
    press(shown, &[], VK_DOWN);
    shown.keep("by-keys");
    press(shown, &[], VK_DOWN);
    press(shown, &[], VK_UP);
    press(shown, &[], VK_RETURN);
    has_focus(shown, shown.content);
    assert!(
        is_first("第二章\n"),
        "{:?}",
        reader.place(shown, "第二章\n")
    );
    press(shown, &[], VK_T);
    until("no headings", || side(shown).is_none());
    has_focus(shown, shown.content);
    press(shown, &[], VK_T);
    until("the headings again", || side(shown).is_some());
    let liked = || stage.liked.lock().unwrap().clone();
    let is = [
        ("markdown.side".to_owned(), 0),
        ("markdown.side".to_owned(), 1),
    ];
    until("what is liked", || liked() == is);

    // With the mouse, and the content has the focus then.
    let row = |n: i32| (60, 36 * n + 24);
    click(list, row(1));
    has_focus(shown, shown.content);
    assert!(
        is_first("第二章\n"),
        "{:?}",
        reader.place(shown, "第二章\n")
    );
    shown.keep("second");
    assert!(shown.says().contains("排版。"));
    // Narrow: gone, and what is liked stays as it is.
    shown.resize(480, 700);
    until("no room", || side(shown).is_none());
    let before = left(shown.content);
    shown.press("目录");
    until("there for now", || side(shown).is_some());
    shown.keep("called");
    assert!(left(shown.content) > before + 100);
    assert!(is_first("第二章\n"), "it is not laid out again");
    click(side(shown).unwrap(), row(0));
    until("gone by itself", || side(shown).is_none());
    has_focus(shown, shown.content);
    assert!(is_first("第一章"));
    assert_eq!(liked(), is);
    shown.resize(1_000, 700);
    until("as it was", || side(shown).is_some());
    assert_eq!(liked(), is);

    // Neither the source nor one without headings has any, and T only says why.
    shown.key(VK_R);
    until("none for the source", || side(shown).is_none());
    press(shown, &[], VK_T);
    assert!(side(shown).is_none());
    shown.key(VK_R);
    until("back again", || side(shown).is_some());
    let shown = stage.show(&stage.file("none.md", "只有一段\n"));
    until("none for that", || side(shown).is_none());
    let before = shown.look(shown.window);
    press(shown, &[], VK_T);
    assert!(side(shown).is_none());
    // Why is on the last line.
    shown.keep("no-headings");
    assert!(shown.look(shown.window).dots != before.dots);
    assert_eq!(liked(), is);
    let shown = stage.show(&stage.file("some.md", "# 有了\n"));
    until("back for another", || side(shown).is_some());
    // Space closes, wherever it is.
    let list = side(shown).unwrap();
    for _ in 0..30 {
        if focus(shown) != list {
            press(shown, &[], VK_TAB);
        }
    }
    has_focus(shown, list);
    press(shown, &[], VK_SPACE);
    until("no window", || Shown::find().is_none());
}

#[test]
fn whatever_is_kept_of_the_headings_they_are_there_or_not() {
    let stage = Stage::new();
    let one = stage.file("one.md", "# 一\n");
    for (liking, is_there) in [
        (Some(0), false),
        (Some(1), true),
        (Some(-7), true),
        (None, true),
    ] {
        let likings = liking.map(|how| ("markdown.side".to_owned(), how));
        stage.remote.tell(Order::Rules(Rules {
            likings: likings.into_iter().collect(),
            ..Rules::default()
        }));
        stage.remote.tell(Order::Close);
        until("no window", || Shown::find().is_none());
        let shown = stage.show(&one);
        shown.resize(1_000, 700);
        until(&format!("{liking:?}"), || side(shown).is_some() == is_there);
    }
}

#[test]
fn no_more_than_2000_headings_are_listed() {
    let stage = Stage::new();
    let reader = Reader::new();
    for count in [2_000, 2_001] {
        let text: String = (1..=count).map(|n| format!("# 标题 {n}\n\n")).collect();
        let text = format!("[去](#标题-{count})\n\n{text}");
        let shown = stage.show(&stage.file(&format!("{count}.md"), text));
        shown.resize(1_000, 700);
        until("the headings", || side(shown).is_some());
        let list = reader.of(side(shown).unwrap());
        // SAFETY: only asks.
        let last = unsafe {
            let walker = reader.0.RawViewWalker().unwrap();
            name_of(&walker.GetLastChildElement(&list).unwrap())
        };
        assert_eq!(last, "标题 2000");
        shown.keep(&format!("many-{count}"));
        // A link goes to those that are not listed as well.
        click(shown.content, reader.place(shown, "去").0);
        shown.drawn();
        reader.place(shown, &format!("标题 {count}"));
    }
}

#[test]
fn all_of_a_long_heading_is_there_under_the_mouse() {
    let stage = Stage::new();
    let reader = Reader::new();
    let long = "很长的标题 ".repeat(20);
    let shown = stage.show(&stage.file("long.md", format!("# 短的\n\n## {long}\n")));
    shown.resize(1_000, 700);
    until("the headings", || side(shown).is_some());
    let list = side(shown).unwrap();
    let entries = reader.inside(&reader.of(list));
    assert_eq!(name_of(&entries[1]), long.trim());
    let hint = || {
        let mut at = None;
        // SAFETY: only asks.
        unsafe {
            let class = w!("tooltips_class32");
            while let Ok(one) = FindWindowExW(None, at, class, PCWSTR::null()) {
                if IsWindowVisible(one).as_bool() {
                    return Some(one);
                }
                at = Some(one);
            }
        }
        None
    };
    // What Windows says once the mouse is still. It is on another desktop in truth.
    let over = |row: i32| {
        mouse(list, WM_MOUSEHOVER, (60, 36 * row + 24));
        hint().is_some()
    };
    shown.look(list);
    assert!(!over(0), "there is room for it");
    assert!(over(1));
    mouse(list, WM_MOUSEMOVE, (60, 24));
    until("that it goes", || hint().is_none());
}

#[test]
fn a_link_in_the_document_goes_there() {
    let stage = Stage::new();
    let reader = Reader::new();
    let shown = stage.show(&stage.file("page.md", page()));
    shown.resize(900, 700);
    click(shown.content, reader.place(shown, "没有的").0);
    assert!(reader.place(shown, "第一章").0 .1 < 60, "it stays");
    click(shown.content, reader.place(shown, "第二章").0);
    shown.drawn();
    assert!(reader.place(shown, "到了这里").0 .1 < 140);
    shown.keep("linked");
}

#[test]
fn a_screen_reader_has_what_it_is_made_of() {
    let stage = Stage::new();
    let reader = Reader::new();
    let shown = stage.show(&stage.file("page.md", page()));
    shown.resize(900, 1_300);
    shown.drawn();
    let all = reader.inside(&reader.of(shown.content));
    let is: Vec<_> = all[..8]
        .iter()
        .map(|one| (kind_of(one), name_of(one)))
        .collect();
    let first = "开头一段，见 第二章、没有的 和 粗体 字。";
    let expected = [
        (UIA_TextControlTypeId, "第一章"),
        (UIA_TextControlTypeId, first),
        (UIA_ListControlTypeId, ""),
        (UIA_GroupControlTypeId, ""),
        (UIA_TableControlTypeId, ""),
        (UIA_TextControlTypeId, "fn one() {}\n\tlet two = 2;"),
        (UIA_SeparatorControlTypeId, ""),
        (UIA_TextControlTypeId, "[图片]"),
    ];
    assert_eq!(is, expected.map(|(kind, name)| (kind, name.to_owned())));

    // Headings.
    let level = |one: &Element| {
        let level = number(one, UIA_HeadingLevelPropertyId) - HeadingLevel_None.0;
        (level, number(one, UIA_LevelPropertyId))
    };
    assert_eq!(level(&all[0]), (1, 1));
    assert_eq!(level(&all[1]).0, 0);
    let second = reader.find(shown, UIA_TextControlTypeId, "第二章");
    assert_eq!(level(&second), (2, 2));
    // It is far below, and is brought here.
    // SAFETY: only asks, and what is asked for is done by the window.
    unsafe {
        assert!(second.CurrentIsOffscreen().unwrap().as_bool());
        assert!(!all[0].CurrentIsOffscreen().unwrap().as_bool());
        let scroll: IUIAutomationScrollItemPattern =
            second.GetCurrentPatternAs(UIA_ScrollItemPatternId).unwrap();
        scroll.ScrollIntoView().unwrap();
        until("the second one", || {
            shown.drawn();
            !second.CurrentIsOffscreen().unwrap().as_bool()
        });
        let at = second.CurrentBoundingRectangle().unwrap();
        assert!(at.right > at.left && at.bottom > at.top, "{at:?}");
    }
    shown.key(VK_HOME);
    shown.drawn();

    // Links and pictures.
    let links = reader.inside(&all[1]);
    let links: Vec<_> = links.iter().map(|l| (kind_of(l), name_of(l))).collect();
    let link = |name: &str| (UIA_HyperlinkControlTypeId, name.to_owned());
    assert_eq!(links, [link("第二章"), link("没有的")]);
    let pictures = reader.inside(&all[7]);
    assert_eq!(kind_of(&pictures[0]), UIA_ImageControlTypeId);
    assert_eq!(name_of(&pictures[0]), "没有说明的图片");

    // Lists.
    let place = |one: &Element| {
        assert_eq!(kind_of(one), UIA_ListItemControlTypeId);
        let what = [
            UIA_PositionInSetPropertyId,
            UIA_SizeOfSetPropertyId,
            UIA_LevelPropertyId,
        ];
        (name_of(one), what.map(|what| number(one, what)))
    };
    let items = reader.inside(&all[2]);
    assert_eq!(place(&items[0]), ("三号 斜 项".into(), [1, 2, 1]));
    assert_eq!(place(&items[1]), ("四号".into(), [2, 2, 1]));
    let inner = reader.inside(&items[1]);
    assert_eq!(kind_of(&inner[1]), UIA_ListControlTypeId);
    let inner = reader.inside(&inner[1]);
    assert_eq!(place(&inner[0]), ("已完成，做完".into(), [1, 2, 2]));
    assert_eq!(place(&inner[1]), ("未完成，没做".into(), [2, 2, 2]));
    // SAFETY: only asks.
    let says = |one: &Element| unsafe {
        let kind = String::from_utf16_lossy(&one.CurrentLocalizedControlType().unwrap());
        (
            kind,
            String::from_utf16_lossy(&one.CurrentItemStatus().unwrap()),
        )
    };
    assert_eq!(says(&inner[1]).1, "未完成");
    assert_eq!(says(&all[3]).0, "引用");
    assert_eq!(says(&all[5]).0, "代码");

    // Tables.
    // SAFETY: only asks.
    unsafe {
        let grid: IUIAutomationGridPattern = all[4].GetCurrentPatternAs(UIA_GridPatternId).unwrap();
        let size = (
            grid.CurrentRowCount().unwrap(),
            grid.CurrentColumnCount().unwrap(),
        );
        assert_eq!(size, (3, 2));
        let cell = grid.GetItem(2, 1).unwrap();
        assert_eq!(name_of(&cell), "代码");
        let at: IUIAutomationGridItemPattern =
            cell.GetCurrentPatternAs(UIA_GridItemPatternId).unwrap();
        assert_eq!(
            (at.CurrentRow().unwrap(), at.CurrentColumn().unwrap()),
            (2, 1)
        );
        let table = at.CurrentContainingGrid().unwrap();
        assert!(reader.0.CompareElements(&table, &all[4]).unwrap().as_bool());
        assert!(grid.GetItem(3, 0).is_err() && grid.GetItem(0, -1).is_err());
        let of: IUIAutomationTableItemPattern =
            cell.GetCurrentPatternAs(UIA_TableItemPatternId).unwrap();
        let head = of.GetCurrentColumnHeaderItems().unwrap();
        assert_eq!(head.Length().unwrap(), 1);
        let head = head.GetElement(0).unwrap();
        assert_eq!(
            (kind_of(&head), name_of(&head)),
            (UIA_HeaderItemControlTypeId, "值".into())
        );
        let table: IUIAutomationTablePattern =
            all[4].GetCurrentPatternAs(UIA_TablePatternId).unwrap();
        assert_eq!(
            table.GetCurrentColumnHeaders().unwrap().Length().unwrap(),
            2
        );
        let picture = reader.inside(&grid.GetItem(1, 1).unwrap());
        assert_eq!(name_of(&picture[0]), "图说明");
    }

    // From the text to that, and back.
    // SAFETY: only asks.
    unsafe {
        let text = reader.text(shown);
        let around = |what: &str| reader.found(shown, what).GetEnclosingElement().unwrap();
        assert_eq!(name_of(&around("第二章")), "第二章");
        assert_eq!(kind_of(&around("第二章")), UIA_HyperlinkControlTypeId);
        assert_eq!(kind_of(&around("开头")), UIA_TextControlTypeId);
        assert_eq!(kind_of(&around("值")), UIA_HeaderItemControlTypeId);
        assert_eq!(kind_of(&around("图说明")), UIA_ImageControlTypeId);
        assert_eq!(kind_of(&around("甲\t[")), UIA_DataItemControlTypeId);
        assert_eq!(kind_of(&around("章\n开")), UIA_DocumentControlTypeId);
        let of = text.RangeFromChild(&all[1]).unwrap();
        assert_eq!(said(&of), first);
        let inside = of.GetChildren().unwrap();
        assert_eq!(inside.Length().unwrap(), 2);
        assert_eq!(name_of(&inside.GetElement(1).unwrap()), "没有的");
        // By what it looks like.
        let style = |of: &IUIAutomationTextRange| {
            i32::try_from(&of.GetAttributeValue(UIA_StyleIdAttributeId).unwrap()).ok()
        };
        assert_eq!(
            style(&reader.found(shown, "第一章")),
            Some(StyleId_Heading1.0)
        );
        assert_eq!(style(&reader.found(shown, "开头")), Some(StyleId_Normal.0));
        assert_eq!(
            style(&reader.found(shown, "三号")),
            Some(StyleId_NumberedList.0)
        );
        assert_eq!(
            style(&reader.found(shown, "做完")),
            Some(StyleId_BulletedList.0)
        );
        assert_eq!(style(&reader.found(shown, "引用里")), Some(StyleId_Quote.0));
        assert_eq!(style(&reader.found(shown, "一章\n开头")), None);
        let find = |level: UIA_STYLE_ID, last| {
            let all = text.DocumentRange().unwrap();
            let found = all.FindAttribute(UIA_StyleIdAttributeId, &level.0.into(), last);
            found.ok().map(|found| said(&found))
        };
        assert_eq!(find(StyleId_Heading3, false), Some("第三章".into()));
        assert_eq!(find(StyleId_Heading2, true), Some("第二章".into()));
        assert_eq!(find(StyleId_Heading6, false), None);
        // What is under the mouse.
        let ((x, y), _) = reader.place(shown, "没有的");
        let mut at = POINT { x: x + 3, y };
        let _ = ClientToScreen(shown.content, &mut at);
        let under = text.RangeFromPoint(at).unwrap();
        assert_eq!(name_of(&under.GetEnclosingElement().unwrap()), "没有的");
        let child: IUIAutomationTextChildPattern = reader.inside(&all[1])[0]
            .GetCurrentPatternAs(UIA_TextChildPatternId)
            .unwrap();
        assert_eq!(said(&child.TextRange().unwrap()), "第二章");
    }

    // Once it is another document, whatever one has of this says so. The source has lines, and nothing else.
    shown.key(VK_R);
    until("the source", || {
        reader.inside(&reader.of(shown.content)).is_empty()
    });
    // SAFETY: only asks.
    let gone = unsafe { all[0].CurrentName() };
    assert!(
        gone.as_ref().map_or(true, |name| name.is_empty()),
        "{gone:?}"
    );
    shown.key(VK_R);
    until("the document", || {
        !reader.inside(&reader.of(shown.content)).is_empty()
    });
}
