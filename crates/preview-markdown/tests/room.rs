//! What is known of the parser's memory before it is taken is never less than what it takes.
#![cfg(windows)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use pulldown_cmark::{Options, Parser};

#[path = "../src/room.rs"]
mod room;

/// Of one thing that the parser finds.
const EACH: usize = 48;

thread_local! {
    /// The longest row of these there has been.
    static LONGEST: Cell<usize> = const { Cell::new(0) };
}

struct Watched;

// SAFETY: all of it is the system's.
unsafe impl GlobalAlloc for Watched {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if layout.align() == 8 && layout.size().is_multiple_of(EACH) {
            LONGEST.with(|longest| longest.set(longest.get().max(layout.size())));
        }
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        unsafe { System.dealloc(at, layout) }
    }
}

#[global_allocator]
static MEMORY: Watched = Watched;

/// The longest row for `text`, by what is said before: the last one, and the one it was moved from if there was one.
fn said(text: &str) -> usize {
    let first = (text.len() / 32).max(128) * EACH;
    match room::room(text, text.len()) {
        all if all == first => first,
        all => all / 3 * 2,
    }
}

fn is(text: &str) -> usize {
    let how = Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS | Options::ENABLE_STRIKETHROUGH;
    LONGEST.with(|longest| longest.set(0));
    Parser::new_ext(text, how).into_offset_iter().for_each(drop);
    LONGEST.with(Cell::get)
}

/// Anything at all, again and again, as often as a row should just hold it: one thing more than was counted, and there is a
/// longer one.
#[test]
fn the_parser_never_takes_more_than_was_said() {
    const PARTS: [&str; 48] = [
        "a", "b", "1", " ", "  ", "    ", "\n", "\n", "\n\n", "\r\n", "*", "**", "_", "~", "~~",
        "`", "``", "```\n", "[", "]", "(", ")", "[a]", "[a]: b\n", "![", "<", ">", "<a@b>", "<b>",
        "<!--", "-->", "<div>", "&", "&amp;", "\\", "|", "|-|-|\n", "-|-\n", "- ", "-", "+ ", "* ",
        "1. ", "1)", "\t", "#", "# ", "=\n",
    ];
    let mut seed = 1_u64;
    let mut any = |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % below as u64) as usize
    };
    let mut full = 0;
    for _ in 0..25_000 {
        let unit: String = (0..1 + any(8)).map(|_| PARTS[any(PARTS.len())]).collect();
        let head = ["", "", "a|b|c|d\n-|-|-|-\n"][any(3)];
        let text = |times: usize| format!("{head}{}", unit.repeat(times));
        for row in [128, 512] {
            let (mut fits, mut most) = (1, 4_000 / unit.len());
            while fits < most {
                let times = (fits + most).div_ceil(2);
                if said(&text(times)) <= row * EACH {
                    fits = times;
                } else {
                    most = times - 1;
                }
            }
            let text = text(fits);
            let (said, is) = (said(&text), is(&text));
            assert!(
                is <= said,
                "{is} for {said}: {head:?} {unit:?} {fits} times"
            );
            full += usize::from(is == row * EACH);
        }
    }
    assert!(full > 10_000, "{full}");
}
