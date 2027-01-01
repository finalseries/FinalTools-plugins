//! For somebody to look at: what comes of the files of a folder, `PREVIEW_LOOK`.
#![cfg(windows)]

mod common;

#[test]
#[ignore = "needs a folder of files"]
fn look() {
    let folder = std::env::var_os("PREVIEW_LOOK").unwrap();
    let mut all: Vec<_> = std::fs::read_dir(folder)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    all.sort();
    for path in all {
        let since = std::time::Instant::now();
        let seen = common::see(&path);
        let took = since.elapsed().as_millis();
        let name = path.file_name().unwrap().to_string_lossy();
        match &seen.held {
            None => println!("{name}: {took} ms, {:?}", seen.why().map(|w| w.text())),
            Some(held) => {
                let (w, h) = held.size();
                let bytes: usize = seen.content().parts.iter().map(|p| p.len()).sum();
                let s = held.sheet;
                println!(
                    "{name}: {took} ms, {w}x{h} held {:?} turn {} {:?} {}/{} moves {} clear {} {} MiB {:?}\n    {:?} {:?} {:?}",
                    s.held, s.turn.number(), s.format, s.which, s.count, s.moves, held.is_clear(), bytes >> 20, seen.view.notes(),
                    seen.dot(0, 0), seen.dot(w / 2, h / 2), seen.dot(w - 1, h - 1)
                );
                if std::env::var_os("PREVIEW_ROWS").is_some() {
                    println!(
                        "{:?}",
                        (0..h)
                            .step_by(4)
                            .map(|y| (y, seen.dot(w / 2, y)))
                            .collect::<Vec<_>>()
                    );
                }
            }
        }
    }
}
