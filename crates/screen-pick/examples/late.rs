//! When the page of a browser that was never asked before is there. `late <part of a title> <x> <y> <same|fresh>`, the place in
//! parts of a hundred of the window.
use std::time::{Duration, Instant};

use screen_pick::uia::{windows, Uia};

fn main() {
    // SAFETY: this thread's first calls.
    unsafe {
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
        use windows::Win32::UI::HiDpi::*;
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let args: Vec<String> = std::env::args().collect();
    let part = |n: usize| args[n].parse::<i32>().unwrap();
    let uia = Uia::new().unwrap();
    let Some(window) = windows().into_iter().find(|w| w.title().contains(&args[1])) else {
        return println!("no window");
    };
    let r = window.rect;
    let (x, y) = (
        r.left + r.width() * part(2) / 100,
        r.top + r.height() * part(3) / 100,
    );
    let (began, mut tree) = (Instant::now(), uia.tree(&window).unwrap());
    let mut before = String::new();
    while began.elapsed() < Duration::from_secs(4) {
        if args[4] == "fresh" {
            tree = uia.tree(&window).unwrap();
        }
        let levels = tree.at(x, y, || true).unwrap_or_default();
        let told: Vec<_> = levels
            .iter()
            .map(|l| tree.facts(*l))
            .map(|f| {
                format!(
                    "{}:{:?} {}x{}",
                    f.kind,
                    f.name,
                    f.rect.width(),
                    f.rect.height()
                )
            })
            .collect();
        let told = told.join(" > ");
        if told != before {
            println!(
                "{:5} ms, {} known: {told}",
                began.elapsed().as_millis(),
                tree.known()
            );
            before = told;
        }
        let last = levels[levels.len() - 1];
        tree.ask_again(last, |kind| [50030, 50033, 50032].contains(&kind));
        std::thread::sleep(Duration::from_millis(80));
    }
}
