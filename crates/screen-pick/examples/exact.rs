//! How near to where a page put its controls they are found. It looks at the window of `FT-PICK-TEST` alone.
use std::time::{Duration, Instant};

use screen_pick::uia::{windows as open, Uia};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::GetWindowTextW;

/// The place in the page's own units: what it is, left, top, width, height.
const PAGE: &[(&str, i32, i32, i32, i32)] = &[
    ("button", 40, 40, 120, 40),
    ("button with a span", 170, 40, 120, 40),
    ("link", 40, 100, 200, 24),
    ("password", 40, 140, 200, 32),
    ("box", 40, 190, 200, 32),
    ("paragraph", 320, 40, 300, 96),
    ("canvas", 320, 160, 300, 120),
    ("deep button", 60, 320, 100, 30),
];

fn main() {
    // SAFETY: this thread's first calls.
    unsafe {
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
        use windows::Win32::UI::HiDpi::*;
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let uia = Uia::new().unwrap();
    let title = |w: isize| {
        let mut text = [0; 128];
        // SAFETY: no more is written than there is room for.
        let n = unsafe { GetWindowTextW(HWND(w as _), &mut text) };
        String::from_utf16_lossy(&text[..n as usize])
    };
    let Some(window) = open()
        .into_iter()
        .find(|w| title(w.handle).contains("FT-PICK-TEST"))
    else {
        return println!("no window");
    };
    let scale = std::env::args().nth(1).map_or(1.0, |s| s.parse().unwrap());
    let r = window.rect;
    let (x, y) = (r.left + r.width() / 2, r.bottom - 30);
    let began = Instant::now();
    // The page is the largest document.
    let (mut tree, page) = loop {
        let mut tree = uia.tree(&window).unwrap();
        let levels = tree.at(x, y, || true).unwrap_or_default();
        let page = levels
            .iter()
            .find(|l| tree.facts(**l).kind == 50030)
            .copied();
        if page.is_some() || began.elapsed() > Duration::from_secs(5) {
            break (tree, page);
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    println!("page there after {} ms", began.elapsed().as_millis());
    let Some(page) = page.map(|p| tree.facts(p).rect) else {
        return println!("no page");
    };
    for (what, left, top, width, height) in PAGE {
        let to = |n: i32| (f64::from(n) * scale).round() as i32;
        let (x, y) = (
            page.left + to(left + width / 4),
            page.top + to(top + height / 2),
        );
        let began = Instant::now();
        let levels = tree.at(x, y, || true).unwrap();
        let took = began.elapsed().as_secs_f64() * 1e3;
        let off = |l: &usize| {
            let f = tree.facts(*l).rect;
            [
                f.left - page.left - to(*left),
                f.top - page.top - to(*top),
                f.width() - to(*width),
                f.height() - to(*height),
            ]
        };
        let best = levels
            .iter()
            .min_by_key(|l| off(l).iter().map(|o| o.abs()).sum::<i32>())
            .unwrap();
        let last = tree.facts(levels[levels.len() - 1]);
        println!("{what:20} {took:5.1} ms  nearest level {}/{} off by {:?} | smallest: kind {} {:?} secret {} {:?}",
            levels.iter().position(|l| l == best).unwrap() + 1, levels.len(), off(best), last.kind, last.name, last.secret, off(&levels[levels.len() - 1]));
    }
}
