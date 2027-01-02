//! How well and how fast the windows that are open now say what is in them. It tells no names and no texts of theirs, only
//! how many there are, and does nothing to any window.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use screen_pick::uia::{windows, Uia};

fn main() {
    // SAFETY: this thread's first call, and it ends with the program.
    unsafe {
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
        use windows::Win32::UI::HiDpi::*;
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let uia = Uia::new().unwrap();
    for window in windows() {
        if window.rect.width() < 200 || window.rect.height() < 120 {
            continue;
        }
        let program = window.program().unwrap_or_default();
        let Ok(mut tree) = uia.tree(&window) else {
            println!("{program:28} no answer");
            continue;
        };
        let middle = |tree: &mut screen_pick::tree::Tree<Uia>| {
            let (x, y) = (
                window.rect.left + window.rect.width() / 2,
                window.rect.top + window.rect.height() / 2,
            );
            let began = Instant::now();
            let levels = tree.at(x, y, || true).unwrap_or_default();
            (levels, began.elapsed())
        };
        let (first, took) = middle(&mut tree);
        // A browser looks at its page only once it was asked.
        std::thread::sleep(Duration::from_millis(600));
        let mut tree = uia.tree(&window).unwrap();
        let (again, took_again) = middle(&mut tree);
        let (mut times, mut shares, mut kinds) = (vec![], vec![], BTreeMap::new());
        let mut named = 0;
        let (across, down) = (16, 12);
        let start = Instant::now();
        for n in 0..across * down {
            // So that all of it is over in a minute.
            if start.elapsed() > Duration::from_secs(3) {
                break;
            }
            let x = window.rect.left + window.rect.width() * (2 * (n % across) + 1) / (2 * across);
            let y = window.rect.top + window.rect.height() * (2 * (n / across) + 1) / (2 * down);
            let began = Instant::now();
            let levels = tree.at(x, y, || true).unwrap_or_default();
            times.push(began.elapsed().as_secs_f64() * 1e3);
            if let Some(last) = levels.last() {
                let facts = tree.facts(*last);
                shares.push(facts.rect.area() as f64 * 100.0 / window.rect.area() as f64);
                *kinds.entry(facts.kind).or_insert(0) += 1;
                named += usize::from(!facts.name.is_empty());
            }
        }
        let of = |list: &mut Vec<f64>, part: f64| {
            list.sort_by(f64::total_cmp);
            list.get(((list.len() as f64 * part) as usize).min(list.len().max(1) - 1))
                .copied()
                .unwrap_or_default()
        };
        println!(
            "{program:28} {}x{} levels {}→{} first {:.0} ms, again {:.0} ms | each: half {:.1}, 90% {:.1}, most {:.0} ms | part of the window: half {:.2}%, 90% {:.1}% | named {}/{} | known {} | kinds {:?}",
            window.rect.width(), window.rect.height(), first.len(), again.len(),
            took.as_secs_f64() * 1e3, took_again.as_secs_f64() * 1e3,
            of(&mut times, 0.5), of(&mut times, 0.9), of(&mut times, 1.0),
            of(&mut shares, 0.5), of(&mut shares, 0.9), named, times.len(), tree.known(), kinds,
        );
    }
}
