//! What a document may cost, and that none costs more, however it is made.
#![cfg(windows)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::time::{Duration, Instant};

use preview_markdown::{read, Block, Document, Kind, Open, Plain, LONGEST};

thread_local! {
    /// What this thread has of the memory, and the most it had.
    static HAS: Cell<isize> = const { Cell::new(0) };
    static MOST: Cell<isize> = const { Cell::new(0) };
}

struct Counted;

// SAFETY: all of it is the system's. A longer row is taken before the shorter one is given back, as it is at worst.
unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let has = HAS.get() + layout.size() as isize;
        HAS.set(has);
        MOST.set(MOST.get().max(has));
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        HAS.set(HAS.get() - layout.size() as isize);
        unsafe { System.dealloc(at, layout) }
    }
}

#[global_allocator]
static MEMORY: Counted = Counted;

const FILE: usize = LONGEST as usize;
/// A preview may have 256 MB in all. The rest is for the program itself and the text of the file.
const MB: isize = 230;
const TIME: Duration = Duration::from_secs(3);

/// Reads it as a preview does, and sees to what that costs.
fn within_bounds(what: &str, text: &str) -> Result<Document, Plain> {
    assert!(text.len() <= FILE, "{what}: {}", text.len());
    let had = HAS.get();
    MOST.set(had);
    let begun = Instant::now();
    let read = read(text, text.len() as u64, begun + TIME);
    let (took, most) = (begun.elapsed(), MOST.get() - had);
    assert!(took < TIME, "{what}: {took:?}");
    assert!(most <= MB << 20, "{what}: {most} bytes");
    read
}

fn full_of(unit: &str) -> String {
    unit.repeat(FILE / unit.len())
}

/// Something long that is said once, and referred to `times` times.
fn bomb(long: usize, unit: &str, times: usize) -> String {
    let address = "b".repeat(long - 1);
    format!("[a]: /{address}\n\n{}", unit.repeat(times))
}

fn linked(document: &Document) -> usize {
    document.spans.iter().filter(|s| s.link.is_some()).count()
}

#[test]
fn a_file_of_2_mb_is_read_and_a_longer_one_is_not() {
    let text = full_of("A word or two. ");
    let read_as = |size| read(&text, size, Instant::now() + TIME);
    assert!(read_as(LONGEST).is_ok());
    assert_eq!(read_as(LONGEST + 1), Err(Plain::Size));
}

#[test]
fn quotes_and_lists_are_in_each_other_32_deep_and_no_deeper() {
    for unit in ["> ", "- ", "1. ", ">"] {
        let deep = |n: usize| within_bounds(unit, &format!("{}a", unit.repeat(n)));
        assert!(deep(32).is_ok(), "{unit}");
        assert_eq!(deep(33), Err(Plain::Blocks), "{unit}");
    }
    let both = |n: usize| within_bounds("both", &format!("{}a", "> - ".repeat(n)));
    assert!(both(16).is_ok());
    assert_eq!(both(17), Err(Plain::Blocks));
    // Beside each other is not in each other.
    let beside = within_bounds("beside", &"> a\n\n- b\n\n".repeat(1_000)).unwrap();
    let quotes = beside.blocks.iter();
    let quotes = quotes.filter(|block| matches!(block, Block::Open(Open::Quote)));
    assert_eq!(quotes.count(), 1_000);
}

#[test]
fn emphasis_and_links_are_in_each_other_32_deep_and_no_deeper() {
    let deep = |n: usize, inner: &str| {
        let mark = |at: usize| ["*", "_"][at % 2];
        let before: String = (0..n).map(|at| format!("{}a ", mark(at))).collect();
        let after: String = (0..n).rev().map(|at| format!(" a{}", mark(at))).collect();
        within_bounds("emphasis", &format!("{before}{inner}{after}"))
    };
    assert!(deep(32, "b").is_ok());
    assert_eq!(deep(33, "b"), Err(Plain::Inline));
    for inner in ["[b](c)", "![b](c)", "~~b~~", "**b**"] {
        assert!(deep(31, inner).is_ok(), "{inner}");
        assert_eq!(deep(32, inner), Err(Plain::Inline), "{inner}");
    }
    assert!(deep(32, "`b` <b>").is_ok(), "there is nothing in these");
}

#[test]
fn tables_have_100_000_cells_and_no_more() {
    let table = |columns: usize, row: &str, rows: usize| {
        let head = format!("{}\n{}\n", "|a".repeat(columns), "|-".repeat(columns));
        format!("{head}{}\n", format!("{row}\n").repeat(rows - 1))
    };
    let cells = |document: &Document| {
        let leaves = document.blocks.iter();
        let cells = leaves.filter(|block| matches!(block, Block::Leaf(l) if l.kind == Kind::Cell));
        cells.count()
    };
    // The last has a wide head and next to nothing in its rows: what is added to them counts.
    for (columns, row) in [(1, "|a"), (10, "|a|a|a|a|a|a|a|a|a|a"), (1_000, "|a")] {
        let rows = 100_000 / columns;
        let read = within_bounds("cells", &table(columns, row, rows)).unwrap();
        assert_eq!(cells(&read), 100_000);
        let more = table(columns, row, rows + 1);
        assert_eq!(within_bounds("cells", &more), Err(Plain::Cells));
        // All tables together.
        let both = table(columns, row, rows) + "\n" + &table(1, "|a", 1);
        assert_eq!(within_bounds("cells", &both), Err(Plain::Cells));
    }
}

#[test]
fn what_is_referred_to_is_8_mb_long_in_all_and_no_longer() {
    for (unit, long, extra) in [
        ("[a] ", 4_096, ""),
        ("[b][a] ", 4_096, ""),
        ("[a][]\n\n", 4_096, ""),
        ("![a] ", 4_096, ""),
        ("[a] ", 4_096 - 6, " \"title!\""),
        ("[a] ", 1 << 20, ""),
        ("[a] ", 64, ""),
    ] {
        let each = 4_096.max(long);
        let each = if long == 64 { 64 } else { each };
        let times = (8 << 20) / each;
        let text = |times| bomb(long, unit, times).replacen("\n\n", &format!("{extra}\n\n"), 1);
        let read = within_bounds(unit, &text(times)).unwrap();
        // The parser leaves them out without a word if it is not given room for all.
        let found = if unit.starts_with('!') {
            read.pictures.len()
        } else {
            assert_eq!(read.links.len(), 1, "it is there once");
            linked(&read)
        };
        assert_eq!(found, times, "{unit:?} {long}");
        let more = within_bounds(unit, &text(times + 1));
        assert_eq!(more, Err(Plain::Links), "{unit:?} {long}");
    }
}

/// The parser alone leaves some of these out, and there is nothing to be seen of that.
#[test]
fn none_is_left_out_of_a_short_file() {
    for times in [1, 30, 33, 34, 35, 100, 2_000] {
        let read = within_bounds("short", &bomb(3_000, "[a] ", times)).unwrap();
        assert_eq!(linked(&read), times);
    }
}

/// An address that is written out each time is as long as the file at most, and counts for nothing.
#[test]
fn what_is_not_referred_to_does_not_count() {
    let text = format!("[a](/{})\n\n", "b".repeat(10_000)).repeat(200);
    let read = within_bounds("written out", &text).unwrap();
    assert_eq!((linked(&read), read.links.len()), (200, 1));
}

#[test]
fn it_ends_when_the_time_is_over() {
    let text = full_of("Some *words* and [a link](https://a.example).\n\n");
    for by in [Duration::ZERO, Duration::from_millis(5)] {
        let begun = Instant::now();
        let read = read(&text, text.len() as u64, begun + by);
        assert_eq!(read, Err(Plain::Time), "{by:?}");
        assert!(begun.elapsed() < TIME);
    }
    // With the blank line in front as well, which is longer than the file.
    let text = bomb(4_096, "[a] ", 2_048);
    assert_eq!(
        read(&text, text.len() as u64, Instant::now()),
        Err(Plain::Time)
    );
}

/// More of one thing than the parser has memory for: it is not begun.
#[test]
fn what_takes_too_much_memory_is_not_taken_apart() {
    for unit in [
        "[",
        "]",
        "![",
        ">",
        "<",
        "*",
        "* ",
        "_",
        "a_",
        "`a",
        "\\*",
        "- ",
        "-\n",
        "1.\n",
        "- a\n",
        "*a*",
        "~a~",
        "<a>",
        "<?",
        "[]",
        "[a]",
        "[a](",
        "|",
        "|\n",
        "a|b\n-|-\n\n",
        "a\n",
        "a\n\n",
        "#\n",
        "\t",
    ] {
        let had = HAS.get();
        let read = within_bounds(unit, &full_of(unit));
        assert_eq!(read, Err(Plain::Memory), "{unit:?}");
        assert!(MOST.get() - had < 8 << 20, "{unit:?}: nothing is taken");
    }
}

#[test]
fn a_file_full_of_one_thing_keeps_within_bounds() {
    for unit in [
        "[a](b)",
        "[a](b \"",
        "[a]: b\n",
        "[a]:b\n\n[a]",
        "[]()",
        "![]()",
        "[^a]",
        "[^a]: b\n",
        "<a@b>",
        "-<a@b>",
        "<a href=\"",
        "<!--",
        "<!-- a -->",
        "<![CDATA[",
        "&amp;",
        "`a`",
        "`` ` ",
        "```\n",
        "a**b",
        "*a **b ",
        "**a *b ",
        "*x ",
    ] {
        let read = within_bounds(unit, &full_of(unit));
        assert!(read.is_ok(), "{unit:?}: {:?}", read.err());
    }
}

#[test]
fn a_file_full_of_different_things_keeps_within_bounds() {
    for unit in [
        "a",
        "中",
        "\0",
        " ",
        "(",
        "\"",
        "# One\n",
        "> a\n",
        "    a\n",
        "a  \n",
        "```\n```\n",
        "1<a@b>[a]: b\n+ - ",
    ] {
        let read = within_bounds(unit, &full_of(unit));
        assert!(read.is_ok(), "{unit:?}: {:?}", read.err());
    }
    // Here it is the document that would be too much, not what the parser has.
    for unit in ["\r\n* a", "+ ```\n", "# a\n"] {
        let read = within_bounds(unit, &full_of(unit));
        assert_eq!(read, Err(Plain::Memory), "{unit:?}");
    }
    // No two of these are the same.
    let each = |make: fn(usize) -> String| {
        let mut all = String::new();
        for next in (0..).map(make) {
            if all.len() + next.len() > FILE {
                return all;
            }
            all += &next;
        }
        unreachable!()
    };
    let numbered: [fn(usize) -> String; 6] = [
        |n| format!("[]({n:x})"),
        |n| format!("[a](h:{n:x} '{n:x}')"),
        |n| format!("![](//{n:x})"),
        |n| format!("[{n:x}]: {n:x}\n"),
        |n| format!("[{n:x}]:a\n\n[{n:x}]\n"),
        |n| "`".repeat(n + 1) + " ",
    ];
    for (which, make) in numbered.into_iter().enumerate() {
        let read = within_bounds(&which.to_string(), &each(make));
        assert!(read.is_ok(), "{which}: {:?}", read.err());
    }
}

/// These have the parser go on past the length of the file, and it is no less bound for that.
#[test]
fn a_file_that_repeats_what_is_long_keeps_within_bounds() {
    let many = |long: usize, unit: &str| bomb(long, unit, (FILE - long - 7) / unit.len());
    for (long, unit) in [
        (4_096, "[a]"),
        (4_096, "[a] "),
        (4_096, "[a][]"),
        (4_096, "![a]"),
        (4_096, "x\n\n[a]\n\n"),
        (1 << 20, "[a]"),
        (40, "[a]"),
        (400, "[a], and some more words. "),
        (4_096, "- [a], and some more words.\n"),
        (4_096, "| [a], and some more words. |\n"),
        (4_096, "*[a], and some more words.* "),
    ] {
        let read = within_bounds(unit, &many(long, unit));
        let why = read.expect_err(unit);
        assert!(matches!(why, Plain::Links | Plain::Memory), "{why:?}");
    }
    // As much as there may be, in a file that is as long as it may be.
    let mut text = bomb(120, "[a], and some more words. ", (8 << 20) / 120);
    text += &"x".repeat(FILE - text.len());
    let read = within_bounds("all of it", &text).unwrap();
    assert_eq!(linked(&read), (8 << 20) / 120);
    let read = within_bounds("less", &many(40, "[a], and some more words. "));
    assert!(linked(&read.unwrap()) > 80_000);
    // An open bracket is no reference, and there may be as many as the file has room for.
    assert!(within_bounds("[", &many(4_096, "x[y")).is_ok());
}
