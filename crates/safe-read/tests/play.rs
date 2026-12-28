//! Files that play, by the process that reads them for as long as they are there.
#![cfg(windows)]

mod common;

use std::path::Path;
use std::time::{Duration, Instant};

use common::{content, why, Folder, Preview, SOON};
use safe_read::play::{Command, Going};
use safe_read::{Play, Reason, State, Unit, Unplayable, View, Why};

fn play_of(view: &View) -> Option<&Play> {
    match &view.state {
        State::Content(content) => content.play.as_ref(),
        _ => None,
    }
}

fn play(preview: &Preview, path: &Path) -> Play {
    preview.select(path);
    let view = preview.until(SOON, |v| play_of(v).is_some());
    assert_eq!(content(&view), b"cover");
    play_of(&view).unwrap().clone()
}

fn until(what: &str, done: impl Fn() -> bool) {
    let by = Instant::now() + SOON;
    while !done() {
        assert!(Instant::now() < by, "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// How it ended.
fn end(preview: &Preview) -> (View, Option<Reason>) {
    // All of them have the same `Play`: one from before knows of its end too, and not how it came.
    let over = |v: &View| match &v.state {
        State::Content(content) => content.partial.is_some(),
        _ => false,
    };
    let view = preview.until(Duration::from_secs(12), over);
    let State::Content(content) = &view.state else {
        unreachable!();
    };
    assert!(content.play.as_ref().unwrap().is_over());
    let partial = content.partial.unwrap();
    assert_eq!(partial.unit, Unit::Time);
    (view, partial.why)
}

#[test]
fn it_does_what_it_is_told_and_nothing_before() {
    let folder = Folder::new("play");
    let preview = Preview::new();
    let mut bytes = b"play ".to_vec();
    bytes.resize(6 << 20, 7);
    let path = folder.file("a.play", bytes);
    let play = play(&preview, &path);
    assert_eq!(play.media().title.as_deref(), Some("a[U+202E]b"));
    assert!(play.picture().is_none());
    assert!(preview
        .during(Duration::from_millis(300))
        .iter()
        .all(|(_, v)| play_of(v).is_some_and(|p| p.now().going == Going::Paused)));
    play.tell(Command::Play);
    preview.until(SOON, |v| {
        play_of(v).is_some_and(|p| p.now().going == Going::Plays)
    });
    play.tell(Command::Speed(50));
    play.tell(Command::Pause);
    play.tell(Command::Seek(5 << 20));
    until("it is there", || play.now().at == 7);
    assert_eq!((play.now().speed, play.now().going), (50, Going::Paused));
    // Everybody else does with it what they want, and at once.
    std::fs::rename(&path, folder.path("b.play")).unwrap();
    folder.file("a.play", "another");
    let (view, why) = end(&preview);
    assert!(why.is_none() && (view.changed || view.gone));
    std::fs::remove_file(folder.path("b.play")).unwrap();
}

#[test]
fn one_that_breaks_or_does_not_answer_stays_as_it_is() {
    let folder = Folder::new("play");
    let hangs = std::thread::spawn(|| {
        let folder = Folder::new("play");
        let preview = Preview::new();
        let play = play(&preview, &folder.file("a.play", "play hang"));
        play.tell(Command::Play);
        assert_eq!(end(&preview).1, Some(Reason::Unreadable));
    });
    let preview = Preview::new();
    let play = play(&preview, &folder.file("a.play", "play exit"));
    play.tell(Command::Play);
    let (view, why) = end(&preview);
    assert_eq!(why, Some(Reason::Unreadable));
    assert!(view.action().is_some());
    hangs.join().unwrap();
}

#[test]
fn a_picture_that_is_none_is_not_taken() {
    let folder = Folder::new("play");
    let preview = Preview::new();
    let play = play(&preview, &folder.file("a.play", "play wrong"));
    assert!(play.picture().is_none());
    play.tell(Command::Play);
    until("it plays all the same", || play.now().going == Going::Plays);
}

#[test]
fn two_kinds_of_files_may_have_one_extension() {
    let folder = Folder::new("play");
    let preview = Preview::new();
    let text = preview.show(folder.file("a.both", "text"));
    assert_eq!(content(&text), b"text");
    play(&preview, &folder.file("b.both", "\0lay"));
    let not = preview.show(folder.file("c.both", "\0lay not"));
    assert_eq!(why(&not), Why::Unplayable(Unplayable::Unknown));
}
