//! Files that play, by the process that ships.
#![cfg(windows)]

mod common;

use std::time::Duration;

use common::*;
use preview_image::held::Held;
use safe_read::play::{Command, Going, Media, Track};
use safe_read::{Reason, State, Unit, Unplayable, Why};

fn at(play: &safe_read::Play) -> f64 {
    play.now().at as f64 / 1e6
}

#[test]
fn a_film_does_as_it_is_told_and_nothing_before() {
    if !has_player() {
        return;
    }
    let preview = Preview::new();
    let play = preview.play(sample("film.mp4"));
    let media = play.media().clone();
    let sound = [Track::Unheard, Track::Plays][usize::from(has_sound())];
    let is = Media {
        size: Some((160, 90)),
        length: Some(2_000_000),
        seeks: true,
        picture: Track::Plays,
        sound,
        sounds: 1,
        title: Some("影片".into()),
        artist: Some("某人".into()),
    };
    assert_eq!(media, is);
    assert!(play.picture().is_some());
    std::thread::sleep(Duration::from_millis(300));
    assert!(common::is(&play, Going::Paused) && play.now().at == 0);
    start(&play);
    wait("it goes on", || at(&play) > 0.2);
    play.tell(Command::Pause);
    wait("it is paused", || common::is(&play, Going::Paused));
    for to in [1.4, 0.3, 1.0] {
        let there = seek(&play, to);
        assert!((there - to).abs() < 0.1, "{to}: {there}");
        assert!(common::is(&play, Going::Paused), "it stays as it was");
    }
    // Only the last of many counts, and all are answered.
    for n in 0..60 {
        play.tell(Command::Seek(n * 20_000));
    }
    assert!((seek(&play, 0.5) - 0.5).abs() < 0.1);
    seek(&play, 1.8);
    play.tell(Command::Play);
    wait("it ends", || common::is(&play, Going::Ended));
    play.tell(Command::Play);
    wait("it begins anew", || {
        common::is(&play, Going::Plays) && at(&play) < 1.0
    });
    play.tell(Command::Repeat(true));
    play.tell(Command::Speed(200));
    seek(&play, 1.7);
    wait("it goes on with its beginning", || at(&play) < 1.0);
    assert_eq!(play.now().speed, 200);
    assert!(!play.is_over());
}

#[test]
fn a_song_has_its_picture_and_who_it_is_by() {
    if !has_player() {
        return;
    }
    let preview = Preview::new();
    let has_sound = has_sound();
    for name in ["song.mp3", "song.m4a", "song.wma", "song.flac", "song.ogg"] {
        let view = preview.show(sample(name));
        if !has_sound {
            // The picture in this one is a film of one picture, which is shown when there is no sound to go with it.
            if let Some(play) = play_of(&view).filter(|_| name == "song.wma") {
                let tracks = (play.media().picture, play.media().sound);
                assert_eq!(tracks, (Track::Plays, Track::Unheard));
                continue;
            }
            let is = Some(Why::Unplayable(Unplayable::Unheard));
            assert_eq!(why(&view), is, "{name}");
            continue;
        }
        let State::Content(content) = &view.state else {
            panic!("{name}: {:?}", view.notes());
        };
        let media = content.play.as_ref().unwrap().media();
        assert_eq!(media.title.as_deref(), Some("歌"), "{name}");
        assert_eq!(media.artist.as_deref(), Some("某人"), "{name}");
        // In this one the picture is a film of one picture, which Windows never shows.
        let track = [Track::None, Track::Cannot][usize::from(name == "song.wma")];
        assert_eq!((media.size, media.picture), (None, track), "{name}");
        let cover = content.parts.first().map(|part| Held::new(part).unwrap());
        let size = cover.map(|cover| cover.size());
        assert_eq!(
            size,
            (!["song.ogg", "song.wma"].contains(&name)).then_some((96, 96)),
            "{name}"
        );
    }
    if !has_sound {
        return;
    }
    let folder = Folder::new();
    let play = preview.play(folder.file("a.wav", wav(3)));
    assert_eq!(play.media().length, Some(3_000_000));
    assert!(play.picture().is_none());
    start(&play);
    wait("it goes on", || at(&play) > 0.1);
}

#[test]
fn one_without_the_other_is_played_and_said() {
    if !has_player() {
        return;
    }
    let preview = Preview::new();
    let of = |name| {
        let media = preview.play(sample(name)).media().clone();
        (media.picture, media.sound, media.size)
    };
    let (is, not) = (Track::Plays, Track::Cannot);
    let (heard, silent) = if has_sound() {
        assert_eq!(of("ten.mp4"), (not, is, None));
        (is, not)
    } else {
        // Which of them is why it is not heard nobody can tell then.
        let is = Some(Why::Unplayable(Unplayable::Unheard));
        assert_eq!(why(&preview.show(sample("ten.mp4"))), is);
        (Track::Unheard, Track::Unheard)
    };
    assert_eq!(of("ac3.mkv"), (is, silent, Some((160, 90))));
    assert_eq!(of("turned.mp4"), (is, heard, Some((90, 160))));
    assert_eq!(of("film.ts"), (is, heard, Some((160, 90))));
    // Stored as 320 x 192 dots, for that is whole blocks. Not every Windows has what it takes to read it.
    let view = preview.show(sample("blocks.mp4"));
    match play_of(&view) {
        Some(play) => assert_eq!(play.media().size, Some((320, 180))),
        None => println!("no film of this kind here: {:?}", why(&view)),
    }
    // What it is called does not matter.
    let folder = Folder::new();
    let film = std::fs::read(sample("film.mp4")).unwrap();
    preview.play(folder.file("a.mkv", film));
}

#[test]
fn what_cannot_be_played_says_why() {
    let folder = Folder::new();
    let preview = Preview::new();
    let of = |name: &str, bytes: &[u8]| why(&preview.show(folder.file(name, bytes)));
    let text = Some(Why::Failed(Reason::Damaged));
    let list = b"#EXTM3U\nhttp://127.0.0.1:9/a.ts\n";
    for name in ["a.mp4", "a.mp3", "a.wmv", "a.ts"] {
        assert_eq!(of(name, list), text, "{name}");
    }
    let other = |why| Some(Why::Unplayable(why));
    let noise: Vec<u8> = (0..90_000_u32)
        .map(|n| (n.wrapping_mul(2_654_435_761) >> 24) as u8)
        .collect();
    assert_eq!(of("b.mp4", &noise), other(Unplayable::Unknown));
    let locked = why(&preview.show(sample("locked.mp4")));
    assert_eq!(locked, other(Unplayable::Protected));
    if has_player() {
        // Its beginning is right, and nothing else.
        let head = [&b"\0\0\0\x18ftypisom\0\0\0\0isomiso2"[..], &noise].concat();
        assert_eq!(of("c.mp4", &head), other(Unplayable::Unknown));
    }
}

#[test]
fn everybody_else_does_with_the_file_what_they_want() {
    if !has_player() {
        return;
    }
    let folder = Folder::new();
    let preview = Preview::new();
    let film = std::fs::read(sample("film.mp4")).unwrap();
    let path = folder.file("a.mp4", &film);
    let play = preview.play(&path);
    start(&play);
    play.tell(Command::Repeat(true));
    wait("it goes on", || at(&play) > 0.2);
    std::fs::rename(&path, folder.0.join("b.mp4")).unwrap();
    std::fs::write(&path, "another").unwrap();
    // A view from before knows of the end too, and not how it came.
    let over = |v: &safe_read::View| match &v.state {
        State::Content(content) => content.partial.is_some(),
        _ => true,
    };
    let view = preview.until(Duration::from_secs(2), over);
    let State::Content(content) = &view.state else {
        panic!("{:?}", view.notes());
    };
    // What was seen last stays.
    let play = content.play.as_ref().unwrap();
    assert!(play.is_over() && play.picture().is_some());
    let partial = content.partial.unwrap();
    assert_eq!((partial.unit, partial.why), (Unit::Time, None));
    assert!(view.gone || view.changed);
    std::fs::remove_file(folder.0.join("b.mp4")).unwrap();
}

/// Some editions of Windows have no player: nothing else is the worse for it.
#[test]
fn without_a_player_everything_else_is_shown() {
    let folder = Folder::new();
    let preview = Preview::with(&["--without"]);
    for name in ["film.mp4", "song.mp3", "ac3.mkv", "film.ts"] {
        let view = preview.show(sample(name));
        let is = Some(Why::Unplayable(Unplayable::NoPlayer));
        assert_eq!(why(&view), is, "{name}");
    }
    let text = why(&preview.show(folder.file("a.mp4", "text")));
    assert_eq!(text, Some(Why::Failed(Reason::Damaged)));
    let picture = b"BM\x3A\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0\x01\0\0\0\x01\0\0\0\x01\0\x18\0";
    let mut picture = picture.to_vec();
    picture.resize(54, 0);
    picture.extend([1, 2, 3, 0]);
    let file = safe_read::Selected::File(folder.file("a.bmp", picture));
    preview.previewer.select(file);
    preview.until(
        SOON,
        |v| matches!(&v.state, State::Content(c) if !c.coming && c.play.is_none()),
    );
}

/// Or the program would not even start there.
#[test]
fn the_program_does_not_name_the_player() {
    let program = std::fs::read(env!("CARGO_BIN_EXE_preview-media-test-worker")).unwrap();
    let has = |name: &[u8]| {
        let mut all = program.windows(name.len());
        all.any(|w| w.eq_ignore_ascii_case(name))
    };
    assert!(has(b"kernel32.dll"), "that is how it would be named");
    for name in [
        "mfplat.dll",
        "mf.dll",
        "mfreadwrite.dll",
        "mfmediaengine.dll",
    ] {
        assert!(!has(name.as_bytes()), "{name}");
    }
}
