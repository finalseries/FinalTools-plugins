//! Documents in the windows that ship, as they are on the screen.
#![cfg(windows)]

#[path = "common/stage.rs"]
mod stage;

use std::time::{Duration, Instant};

use stage::*;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::Globalization::{WideCharToMultiByte, WC_NO_BEST_FIT_CHARS};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const ALL: &str = include_str!("common/all.md");
/// Both processes together, in MB.
const MOST: usize = 300;
const MEMORY: &str = "排版需要的内存超过上限，没有排版";
const R: VIRTUAL_KEY = VK_R;
/// What a key may cost, in a build that is not made to be fast.
const KEY: Duration = Duration::from_millis(400);

/// 1,000 lines, of which each second one is empty.
fn long() -> String {
    (0..500)
        .map(|n| format!("第 {n} 段，有一些 *文字* 与 `code`。\n\n"))
        .collect()
}

/// The first line that is seen. While it is only moved nothing new is said, so that who listens is not told of each row: it is
/// made larger and as it was for that.
#[track_caller]
fn line(shown: Shown) -> usize {
    for notches in [1, -1] {
        shown.look(shown.content);
        shown.wheel(WM_MOUSEWHEEL, notches, true);
    }
    let says = shown.says();
    let (_, rest) = says.split_once("第 ").expect(&says);
    rest.split(' ').next().unwrap().parse().unwrap()
}

#[test]
fn a_document_is_typeset() {
    let stage = Stage::new();
    let shown = stage.show(&stage.file("all.md", ALL));
    assert!(shown.says().contains("排版。第 1 行起"), "{}", shown.says());
    shown.resize(900, 1_100);
    let names: Vec<_> = shown.buttons().into_iter().map(|(_, name)| name).collect();
    assert!(names.contains(&"原始文字（R）".into()), "{names:?}");
    shown.keep("all-1");
    let set = shown.look(shown.content);
    shown.wheel(WM_MOUSEWHEEL, -9, false);
    shown.keep("all-2");
    let below = shown.look(shown.content);
    assert_ne!(below.dots, set.dots);

    // What is wider than there is room for goes to the side, by the wheel and by a key.
    shown.wheel(WM_MOUSEHWHEEL, 4, false);
    shown.keep("all-aside");
    let aside = shown.look(shown.content);
    assert_ne!(aside.dots, below.dots);
    shown.wheel(WM_MOUSEHWHEEL, -40, false);
    assert!(shown.look(shown.content).dots == below.dots);
    shown.key(VK_RIGHT);
    assert!(shown.look(shown.content).dots != below.dots);
    shown.key(VK_LEFT);
    assert!(shown.look(shown.content).dots == below.dots);

    shown.key(VK_END);
    shown.keep("all-3");
    shown.key(VK_HOME);
    shown.keep("all-home");
    assert!(shown.look(shown.content).dots == set.dots);
    shown.press("原始文字");
    assert!(shown.says().contains("原始文字。第 1 行起"));
    assert!(shown.look(shown.content).dots != set.dots);
    shown.keep("all-raw");
}

#[test]
fn r_and_the_button_stay_near_what_is_read_and_as_large() {
    let stage = Stage::new();
    let path = stage.file("long.md", long());
    let shown = stage.show(&path);
    shown.press("原始文字");
    // To the middle of it.
    while line(shown) < 500 {
        let before = line(shown);
        shown.key(VK_NEXT);
        until("the next page", || line(shown) > before);
    }
    let at = line(shown);
    shown.key(R);
    assert!(shown.says().contains("排版。"), "{}", shown.says());
    assert!(line(shown).abs_diff(at) <= 2, "{at}: {}", shown.says());
    shown.wheel(WM_MOUSEWHEEL, -5, false);
    let at = line(shown);
    assert!(at > 505, "{at}");
    shown.press("原始文字");
    assert!(line(shown).abs_diff(at) <= 2, "{at}: {}", shown.says());
    // As large in both, and what is read stays.
    shown.wheel(WM_MOUSEWHEEL, 2, true);
    assert!(shown.says().contains("140%"), "{}", shown.says());
    shown.press("排版");
    assert!(shown.says().contains("140%"), "{}", shown.says());
    assert!(line(shown).abs_diff(at) <= 2, "{at}: {}", shown.says());
    shown.press("原始文字");
    let at = line(shown);

    // Read again it is as it was, for the file is the same one.
    stage.file("long.md", long() + "又一段\n");
    shown.press("重新加载");
    shown.becomes("共 1001 行");
    assert!(shown.says().contains("原始文字。"), "{}", shown.says());
    assert!(line(shown).abs_diff(at) <= 2, "{at}: {}", shown.says());
    // Another one is typeset.
    let shown = stage.show(&stage.file("other.md", "# 另一个"));
    assert!(shown.says().contains("排版。第 1 行"), "{}", shown.says());
}

/// Pieces of documents in any order, whether that makes sense or not.
fn any(mut seed: u32, count: usize) -> String {
    const PIECES: &[&str] = &[
        "\n",
        "\n\n",
        "\n\n",
        " ",
        "    ",
        "\t",
        "# ",
        "###### ",
        "> ",
        "- ",
        "- [x] ",
        "1. ",
        "999999999. ",
        "```rust\n",
        "```\n",
        "|a|b|\n|-|:-:|\n",
        "|c|",
        "|",
        "---\n",
        "*",
        "**",
        "~~",
        "`",
        "[a](b)",
        "[a](javascript:b)",
        "![c](d.png)",
        "![",
        "](",
        "<b>",
        "</b>",
        "<div>\n",
        "中文段落，",
        "한국어 ",
        "かな",
        "שלום ",
        "👨‍👩‍👧",
        "e\u{301}",
        "\u{202E}",
        "\u{200B}",
        "a long word ",
        "fn main() {} ",
        "\\",
        "&amp;",
        "[^1]",
        "[r]",
        "[r]: /x\n",
        "\r\n",
    ];
    let mut all = String::new();
    for _ in 0..count {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        all.push_str(PIECES[(seed >> 16) as usize % PIECES.len()]);
    }
    all
}

/// Whether the letters of a row end where there is room for them.
#[test]
fn a_row_with_many_columns_is_as_high_as_what_is_seen_of_it() {
    let stage = Stage::new();
    let row = |cell: &str| format!("{}|\n", format!("|{cell}").repeat(70));
    let pictures = "![](a)".repeat(12);
    let table = |cells: &str| format!("{}{}{}\n", row("a"), row("-"), row(cells).repeat(3));
    let shown = stage.show(&stage.file("few.md", table("b") + "end"));
    shown.resize(900, 900);
    let few = shown.look(shown.content);
    let shown = stage.show(&stage.file("many.md", table(&pictures) + "end"));
    let many = shown.look(shown.content);
    shown.keep("many");
    // How far down the last thing is that is drawn, which is the word after the table.
    let last = |look: &Look| {
        let (w, h) = look.size;
        let is_drawn = |y: &usize| {
            look.dots[y * w + 20..(y + 1) * w - 20]
                .iter()
                .any(|d| *d != look.dots[w * 8 + 8])
        };
        (0..h - 8).rev().find(is_drawn).unwrap()
    };
    let more = last(&many) - last(&few);
    assert!(more > 100, "{more}");
}

#[test]
fn code_that_has_room_again_is_seen_from_its_beginning() {
    let stage = Stage::new();
    let shown = stage.show(&stage.file("code.md", format!("```\n{}\n```\n", "word ".repeat(16))));
    shown.resize(1_400, 700);
    let all = shown.look(shown.content);
    shown.resize(500, 700);
    let narrow = shown.look(shown.content);
    shown.key(VK_RIGHT);
    assert!(shown.look(shown.content).dots != narrow.dots);
    shown.resize(1_400, 700);
    assert!(shown.look(shown.content).dots == all.dots);
}

#[test]
fn whatever_is_in_it_is_drawn() {
    let stage = Stage::new();
    for seed in 0..6 {
        // What is deeper than it may be is not typeset, so each is a few short ones after another.
        let text: Vec<_> = (0..40).map(|n| any(seed * 1_000 + n, 60)).collect();
        let shown = stage.show(&stage.file(&format!("any{seed}.md"), text.join("\n\n")));
        let says = shown.says();
        assert!(says.contains("。排版。"), "{says}");
        shown.resize([400, 900][seed as usize % 2], 700);
        for turn in 0..30 {
            shown.wheel(WM_MOUSEWHEEL, -8, false);
            if turn % 5 == 0 {
                shown.wheel(WM_MOUSEHWHEEL, 3, false);
                shown.wheel(WM_MOUSEWHEEL, [1, -1][turn / 5 % 2], true);
            }
            shown.look(shown.content);
        }
        shown.key(VK_END);
        assert!(line(shown) > 40, "{}", shown.says());
    }
}

fn wide(text: &str) -> impl Iterator<Item = u16> + '_ {
    std::iter::once(0xFEFF).chain(text.encode_utf16())
}

fn big5(text: &str) -> Vec<u8> {
    let text: Vec<u16> = text.encode_utf16().collect();
    let mut bytes = vec![0; text.len() * 2];
    // SAFETY: no more is written than there is room for.
    let long = unsafe {
        let how = WC_NO_BEST_FIT_CHARS;
        WideCharToMultiByte(950, how, &text, Some(&mut bytes), None, None)
    };
    bytes.truncate(long as usize);
    bytes
}

#[test]
fn each_name_is_typeset_in_each_encoding() {
    let stage = Stage::new();
    let text = "# 標題\n\n這是一段繁體中文的文字，裡面有**粗體**與連結。\n\n- 清單\n".repeat(20);
    let small: Vec<u8> = wide(&text).flat_map(u16::to_le_bytes).collect();
    let big: Vec<u8> = wide(&text).flat_map(u16::to_be_bytes).collect();
    let mut first = None;
    for extension in ["md", "markdown", "MKD"] {
        for (n, (bytes, name)) in [
            (text.as_bytes(), "UTF-8"),
            (&small, "UTF-16 LE"),
            (&big, "UTF-16 BE"),
            (&big5(&text), "Big5"),
        ]
        .into_iter()
        .enumerate()
        {
            let shown = stage.show(&stage.file(&format!("a{n}.{extension}"), bytes));
            let says = shown.says();
            assert!(says.contains("排版。"), "{says}");
            assert!(says.contains(&format!("编码 {name}")), "{says}");
            // It is the same text, so it looks the same.
            let look = shown.look(shown.content);
            let first = first.get_or_insert_with(|| look.dots.clone());
            assert!(*first == look.dots, "{extension} {name}");
        }
        let path = stage.file(&format!("b.{extension}"), [0, 1, 2, 3, 0, 0xFF].repeat(99));
        stage.choose(&path);
        until("what it is", || {
            Shown::find().is_some_and(|shown| shown.says().contains("内容与类型不符"))
        });
    }
}

#[test]
fn one_over_2_mb_is_shown_as_it_is_written() {
    let stage = Stage::new();
    let fill = |size: usize| format!("{}\n", "a word ".repeat(size / 7 + 1))[..size].to_string();
    let shown = stage.show(&stage.file("most.md", fill(2 << 20)));
    assert!(shown.says().contains("排版。"), "{}", shown.says());
    let shown = stage.show(&stage.file("more.md", fill((2 << 20) + 1)));
    let says = shown.says();
    assert!(says.contains("原始文字。") && says.contains("文件超过 2 MB，没有排版"));
    shown.press("不能切换到排版：文件超过 2 MB");
    shown.key(R);
    assert!(shown.says().contains("原始文字。"), "{}", shown.says());
}

/// How whoever reads is ended, and what is to be said of it.
#[test]
fn the_text_is_there_whatever_happens_to_the_process_that_reads() {
    let stage = Stage::new();
    // There is a window already, so that all of what follows can be seen.
    stage.show(&stage.file("before.md", "x"));
    for (name, reason, waits) in [
        ("breaks.md", "排版时出错，没有排版", false),
        ("swells.md", MEMORY, false),
        ("hangs.md", "排版超过 3 秒，已停止", true),
    ] {
        stage.choose(&stage.file(name, long()));
        let since = Instant::now();
        let (mut most, mut text, mut meanwhile) = ((0, 0), None, None);
        loop {
            let shown = Shown::find().unwrap();
            let before = shown.says();
            assert!(since.elapsed() < Duration::from_secs(12), "{before}");
            let look = shown.look(shown.content);
            let says = shown.says();
            let (own, others) = memory();
            most = most.max((own + others, own));
            if before != says || !says.starts_with(name) {
                continue;
            }
            assert!(!says.contains("。排版。"), "{says}");
            let is_there = says.contains("共 1000 行");
            if says.contains("正在排版，先显示原始文字") {
                meanwhile.get_or_insert_with(|| since.elapsed());
            }
            if is_there {
                assert!(
                    says.contains("正在排版，") || says.contains(reason),
                    "{says}"
                );
                // From the first time it is seen nothing of it moves, and it is never gone.
                let first = text.get_or_insert_with(|| look.dots.clone());
                assert!(*first == look.dots, "{name} after {:?}", since.elapsed());
            }
            if says.contains(reason) && is_there {
                break;
            }
        }
        let took = since.elapsed();
        println!("{name}: {took:?}, the text after {meanwhile:?}, {most:?} MB");
        assert!(most.0 <= MOST, "{name}: {most:?} MB");
        assert!(meanwhile.is_some() || !waits, "{name}");
        assert!(took < Duration::from_secs(5), "{name}: {took:?}");
        let shown = Shown::find().unwrap();
        shown.keep(name);
        // The person reads on in it, and it stays as it is.
        shown.key(VK_NEXT);
        until("the next page", || line(shown) > 1);
        shown.key(R);
        assert!(shown.says().contains(reason), "{}", shown.says());
        // Nobody is at it any more.
        let before = busy();
        nap(500);
        // One may have ended since, and another begun.
        let was = |id| before.get(id).copied().unwrap_or_default();
        let after = busy()
            .iter()
            .map(|(id, time)| time.saturating_sub(was(id)))
            .sum::<Duration>();
        assert!(after < Duration::from_millis(100), "{name}: {after:?}");
    }
    let shown = stage.show(&stage.file("after.md", "# 之后的照常排版"));
    assert!(shown.says().contains("。排版。"), "{}", shown.says());
}

/// Each is as large as one may be, and made to cost as much as it can.
#[test]
fn both_processes_take_no_more_than_300_mb() {
    let stage = Stage::new();
    stage.show(&stage.file("before.md", "x"));
    let full = |unit: &str| unit.repeat((2 << 20) / unit.len());
    let address = "b".repeat(4_095);
    let mut documents = vec![
        (
            "links",
            format!("[a]: /{address}\n\n{}", "[a] ".repeat(2_048)),
        ),
        ("cells", format!("|a|b\n|-|-\n{}", "|a|b\n".repeat(49_999))),
        ("columns", {
            let row = |cell: &str| format!("{}\n", cell.repeat(1_000));
            row("|a") + &row("|-") + &row("|字").repeat(99)
        }),
        ("cell", format!("|a|b\n|-|-\n|{}|b", "字".repeat(699_000))),
        ("paragraphs", full("a\n\n")),
        ("list", full("- a\n")),
        ("emphasis", full("*a* ")),
        ("code", full("`a` ")),
        ("lines", format!("```rust\n{}", "a\n".repeat((1 << 20) - 4))),
        ("one", full("中文與한국어的長段落。")),
        ("signs", full("\u{202E}")),
    ];
    // Those that are too much are half as long then, until they are typeset: nothing comes nearer to what there may be.
    while let Some((name, text)) = documents.pop() {
        assert!(text.len() <= 2 << 20, "{name}");
        stage.choose(&stage.file(&format!("{name}-{}.md", text.len()), &text));
        let (since, mut most) = (Instant::now(), (0, 0));
        let mut watch = || {
            let has = memory();
            if has.0 + has.1 > most.0 + most.1 {
                most = has;
            }
        };
        let shown = loop {
            watch();
            let shown = Shown::find();
            let says = || shown.map(|shown| shown.says());
            assert!(since.elapsed() < Duration::from_secs(12), "{:?}", says());
            let is_done = |shown: &Shown| {
                let says = shown.says();
                says.starts_with(&format!("{name}-{}.", text.len()))
                    && says.contains('%')
                    && !says.contains("正在")
            };
            if let Some(shown) = shown.filter(is_done) {
                break shown;
            }
            nap(5);
        };
        let (took, says) = (since.elapsed(), shown.says());
        if !says.contains("。排版。") {
            assert!(says.contains(MEMORY), "{says}");
            let mut half = text.len() / 2;
            while !text.is_char_boundary(half) {
                half -= 1;
            }
            documents.push((name, text[..half].into()));
        }
        let (mut slowest, mut most_work) = (Duration::ZERO, Duration::ZERO);
        for key in [VK_NEXT, VK_END, VK_PRIOR, VK_HOME, VK_RIGHT] {
            let (since, worked) = (Instant::now(), shown.worked());
            shown.key(key);
            shown.look(shown.content);
            slowest = slowest.max(since.elapsed());
            most_work = most_work.max(shown.worked() - worked);
            watch();
        }
        println!(
            "{name}: {took:?}, a key {slowest:?} with {most_work:?} of work, {most:?} MB, {says}"
        );
        assert!(most.0 + most.1 <= MOST, "{name}: {most:?} MB");
        assert!(most_work < KEY, "{name}: {most_work:?}");
    }
}

/// What it costs to draw it anew, on the average of many.
#[test]
#[ignore = "measures"]
fn what_a_key_costs() {
    const TIMES: u32 = 60;
    let stage = Stage::new();
    let row = |cell: &str| format!("{}\n", cell.repeat(1_000));
    let line = "let some_name = some_function(another_name, 12345); // and a note\n";
    for (name, text) in [
        ("columns", row("|a") + &row("|-") + &row("|字 b").repeat(99)),
        ("listing", format!("```rust\n{}```\n", line.repeat(2_000))),
        ("spans", "`a` ".repeat(100_000)),
        (
            "text",
            "這是一段普通的文字，裡面有**粗體**。\n\n".repeat(5_000),
        ),
    ] {
        let shown = stage.show(&stage.file(&format!("{name}.md"), text));
        shown.resize(1_400, 1_000);
        let mut all = Vec::new();
        for (key, back) in [(VK_NEXT, VK_PRIOR), (VK_RIGHT, VK_LEFT), (VK_DOWN, VK_UP)] {
            let before = shown.cycles();
            for n in 0..TIMES {
                let key = if n < TIMES / 2 { key } else { back };
                // SAFETY: the window is this process's. It is answered once it is drawn.
                unsafe {
                    PostMessageW(
                        Some(shown.content),
                        WM_KEYDOWN,
                        WPARAM(key.0.into()),
                        LPARAM(1),
                    )
                }
                .unwrap();
                nap(2);
                shown.drawn();
            }
            all.push((shown.cycles() - before) / f64::from(TIMES));
        }
        println!(
            "{name}: page {:?}, aside {:?}, row {:?}",
            all[0], all[1], all[2]
        );
    }
}
