//! The release program run by FinalTools' own host (`ft-plugin-run`). It reads the volumes there are and changes none.
#![cfg(windows)]

use std::time::{Duration, Instant};

use ft_plugin_guest::core::ui::{Kind, Tree};
use ft_plugin_run::host::{Action, Record};
use ft_plugin_run::{build, Run};

#[path = "../src/com.rs"]
mod com;
#[path = "support/audio.rs"]
mod probe;

struct Shown {
    tree: Tree,
    /// How many pictures came.
    pictures: usize,
}

impl Shown {
    fn take(&mut self, actions: Vec<Action>) {
        for action in actions {
            match action {
                Action::Ui(newer) => self.tree = newer,
                Action::Picture(_) => self.pictures += 1,
                _ => {}
            }
        }
    }
}

fn has(tree: &Tree, id: &str) -> bool {
    tree.find(id).is_some()
}

/// Types `text` until the panel is as `done` says: what the plug-in's own thread sends comes when it comes.
fn typed(run: &mut Run, shown: &mut Shown, text: &str, done: impl Fn(&Shown) -> bool) {
    let by = Instant::now() + Duration::from_secs(10);
    loop {
        shown.take(run.tell(|h| h.input(text)));
        if done(shown) {
            return;
        }
        assert!(Instant::now() < by, "{:?}", shown.tree);
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn looked(shown: &Shown) -> bool {
    let Some(state) = shown.tree.find("state") else {
        return has(&shown.tree, "under-device") || has(&shown.tree, "device");
    };
    matches!(&state.kind, Kind::Text { text, .. } if text == "没有可用的播放设备"
        || (text == "读取不到 Windows 的音量，正在重试…" && !probe::available()))
}

/// With playback devices or without one (GitHub's machines): it shows its panel, hears what is typed, is opened again,
/// and ends by itself.
#[test]
fn it_opens_and_ends() {
    let exe = build("volume");
    let began = Instant::now();
    let (mut run, actions) = Run::open(&exe, Record::Empty);
    println!("first tree after {} ms", began.elapsed().as_millis());
    let Some(Action::Ui(first)) = actions.last() else {
        panic!("{actions:?}")
    };
    let tree = first.clone();
    let mut shown = Shown { tree, pictures: 0 };
    shown.take(actions);
    typed(&mut run, &mut shown, "", looked);
    if has(&shown.tree, "under-device") {
        // The device has one at least.
        typed(&mut run, &mut shown, "", |s| s.pictures > 0);
        println!("first picture after {} ms", began.elapsed().as_millis());
        typed(&mut run, &mut shown, "no program is called this", |s| {
            has(&s.tree, "none") || (has(&s.tree, "state") && looked(s))
        });
    }
    for _ in 0..20 {
        run.tell(|h| h.close());
        let actions = run.tell(|h| h.open(Some(Record::Empty)));
        assert!(
            actions.iter().any(|a| matches!(a, Action::Ui(_))),
            "{actions:?}"
        );
    }
    println!("private memory: {} KB", run.memory() >> 10);
    run.tell(|h| h.close());
    let mut kept = None;
    run.quit_and(|folder| kept = std::fs::read(folder.join("icons")).ok());
    if shown.pictures == 0 {
        return;
    }
    // The next process has them at once: they come before the tree that shows them.
    let kept = kept.expect("the pictures are kept");
    let mut run = Run::start(&exe, |folder| {
        std::fs::write(folder.join("icons"), kept).unwrap();
    });
    let began = Instant::now();
    let actions = run.tell(|h| h.open(Some(Record::Empty)));
    let mut before = 0;
    // On a computer that is busy the first tree says that the volumes are being read.
    let mut volumes = |action: &Action| match action {
        Action::Ui(tree) => has(tree, "under-device"),
        Action::Picture(_) => {
            before += 1;
            false
        }
        _ => false,
    };
    if !actions.iter().any(&mut volumes) {
        run.wait(Duration::from_secs(10), &mut volumes);
    }
    println!(
        "{before} pictures and the tree after {} ms",
        began.elapsed().as_millis()
    );
    assert!(before > 0);
    run.tell(|h| h.close());
    run.quit();
}
