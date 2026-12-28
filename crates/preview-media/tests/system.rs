//! What becomes of what plays when the file or the computer is not as it should be.
#![cfg(windows)]

mod common;

use common::*;
use safe_read::play::{Command, Going, Now};

const SECOND: u64 = 1_000_000;

#[test]
fn one_that_ends_early_says_so_and_stays_where_it_ended() {
    if !has_player() {
        return;
    }
    let folder = Folder::new();
    let preview = Preview::new();
    // All that is played is there, and of its last box only the beginning.
    let film = std::fs::read(sample("film.mp4")).unwrap();
    assert!(!preview.play(sample("film.mp4")).now().short);
    let play = preview.play(folder.file("a.mp4", [&film[..], b"\0\0\x10\0free"].concat()));
    wait("it is said at once", || play.now().short);
    // This one says that it is ten times as long as it is.
    let mut film = std::fs::read(sample("ac3.mkv")).unwrap();
    let at = film
        .windows(3)
        .position(|w| w == [0x44, 0x89, 0x88])
        .unwrap()
        + 3;
    let length = f64::from_be_bytes(film[at..at + 8].try_into().unwrap());
    film[at..at + 8].copy_from_slice(&(length * 10.0).to_be_bytes());
    let play = preview.play(folder.file("a.mkv", film));
    let length = play.media().length.unwrap();
    assert!(!play.now().short);
    start(&play);
    wait("it ends", || is(&play, Going::Ended));
    let ended = play.now();
    let is_there = |at: u64| at > length / 20 && at < length / 8;
    assert!(ended.short && is_there(ended.at), "{ended:?} of {length}");
    // There is nothing to go to.
    for part in [60, 97] {
        seek(&play, (length * part / 100) as f64 / 1e6);
        wait("it is where it ended", || {
            is(&play, Going::Ended) && is_there(play.now().at)
        });
    }
    // To its beginning, as every other one: also one that cannot go anywhere, as its end is not there.
    let film = std::fs::read(sample("ac3.mkv")).unwrap();
    let cut = preview_of(&folder, &film[..film.len() * 2 / 3]);
    assert!(play.media().seeks && !cut.1.media().seeks);
    start(&cut.1);
    wait("it ends", || is(&cut.1, Going::Ended));
    for play in [&play, &cut.1] {
        let ended = play.now().at;
        play.tell(Command::Play);
        wait("it begins anew", || {
            is(play, Going::Plays) && play.now().at < ended / 2
        });
        wait("it goes on", || play.now().at > ended / 2);
        assert!(play.now().short && !play.is_over());
    }
    // Only where it was to go last counts, and what it was told last.
    let second = length / 10 / 2;
    play.tell(Command::Play);
    seek(&play, 0.1);
    wait("it plays", || is(&play, Going::Plays));
    play.tell(Command::Seek(length * 9 / 10));
    play.tell(Command::Seek(second / 2));
    wait("it plays there", || {
        is(&play, Going::Plays) && play.now().at > second / 2
    });
    assert!(play.now().at < second * 2);
    wait("both end", || {
        is(&play, Going::Ended) && is(&cut.1, Going::Ended)
    });
    for play in [&play, &cut.1] {
        play.tell(Command::Play);
        play.tell(Command::Pause);
        wait("it is at its beginning", || {
            is(play, Going::Paused) && play.now().at < second / 2
        });
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert!(is(play, Going::Paused));
    }
}

fn preview_of(folder: &Folder, bytes: &[u8]) -> (Preview, safe_read::Play) {
    let preview = Preview::new();
    let play = preview.play(folder.file("cut.mkv", bytes));
    (preview, play)
}

#[test]
fn where_it_cannot_go_exactly_it_says_so() {
    if !has_player() {
        return;
    }
    let preview = Preview::new();
    let play = preview.play(sample("film.ts"));
    for command in [Command::Pause, Command::Play] {
        start(&play);
        play.tell(command);
        for to in [1.2, 0.0, 0.6, 1.7, 0.2] {
            let there = seek(&play, to);
            // Its beginning is where it begins.
            let is_near = (there - to).abs() <= 0.55 || to == 0.0;
            assert!(is_near || play.now().near, "{to}: {there}");
        }
    }
    let film = preview.play(sample("film.mp4"));
    for to in [1.5, 0.5] {
        seek(&film, to);
        assert!(!film.now().near);
    }
}

#[test]
fn it_waits_for_what_does_not_come_and_goes_on_then() {
    if !has_player() || !has_sound() {
        return;
    }
    let folder = Folder::new();
    let preview = Preview::with(&["--rigged", folder.0.to_str().unwrap()]);
    let play = preview.play(folder.file("a.wav", wav(900)));
    start(&play);
    wait("it goes on", || play.now().at > SECOND / 5);
    let stall = folder.file("stall", "");
    play.tell(Command::Seek(600 * SECOND));
    wait("it waits", || is(&play, Going::Loads));
    // Paused it is paused, whatever it waits for.
    play.tell(Command::Pause);
    wait("it is paused", || is(&play, Going::Paused));
    play.tell(Command::Play);
    wait("it waits still", || is(&play, Going::Loads));
    std::fs::remove_file(stall).unwrap();
    wait("it goes on from there", || {
        is(&play, Going::Plays) && play.now().at > 600 * SECOND + SECOND / 5
    });
    assert!(play.now().at < 605 * SECOND);
}

#[test]
fn a_film_goes_on_unheard_and_a_song_waits() {
    if !has_player() || !has_sound() {
        return;
    }
    let folder = Folder::new();
    let rigged = ["--rigged", folder.0.to_str().unwrap()];
    let (films, songs) = (Preview::with(&rigged), Preview::with(&rigged));
    let film = films.play(sample("film.mp4"));
    film.tell(Command::Repeat(true));
    let song = songs.play(folder.file("a.wav", wav(60)));
    for play in [&film, &song] {
        start(play);
        wait("it goes on", || play.now().at > SECOND / 5);
    }
    let picture = film.picture();
    let before = song.now().at;
    let mute = folder.file("mute", "");
    wait("both say so", || film.now().unheard && song.now().unheard);
    wait("the film goes on", || is(&film, Going::Plays));
    assert!(picture.is_some());
    let paused = song.now();
    assert_eq!(paused.going, Going::Paused);
    assert!(paused.at >= before && paused.at < before + 5 * SECOND);
    song.tell(Command::Play);
    seek(&song, 20.0);
    assert!(is(&song, Going::Paused), "nobody would hear it");
    // Back again.
    std::fs::remove_file(mute).unwrap();
    let is_heard = |now: Now| !now.unheard;
    wait("both know", || is_heard(film.now()) && is_heard(song.now()));
    wait("the film goes on still", || is(&film, Going::Plays));
    assert!(is(&song, Going::Paused), "not by itself");
    song.tell(Command::Play);
    wait("it goes on from there", || {
        song.now().at > 20 * SECOND + SECOND / 5
    });
    assert!(song.now().at < 25 * SECOND && !film.is_over());
}

#[test]
fn it_begins_anew_when_what_it_is_heard_on_fails() {
    if !has_player() || !has_sound() {
        return;
    }
    // Each has its own folder, so that no other one takes what is meant for it.
    let new = || {
        let folder = Folder::new();
        let preview = Preview::with(&["--rigged", folder.0.to_str().unwrap()]);
        (folder, preview)
    };
    let fail = |folder: &Folder| {
        let file = folder.file("fail", "");
        wait("it fails", || !file.exists());
    };
    let (folder, preview) = new();
    let play = preview.play(folder.file("a.wav", wav(60)));
    start(&play);
    seek(&play, 20.0);
    fail(&folder);
    // It goes on by itself, from there.
    let on = 21 * SECOND;
    wait("it goes on", || {
        is(&play, Going::Plays) && play.now().at > on
    });
    assert!(play.now().at < 25 * SECOND && !play.now().unheard);

    // Only seen, it fails again: that does not end it.
    let (folder, preview) = new();
    let film = preview.play(sample("film.mp4"));
    film.tell(Command::Repeat(true));
    start(&film);
    folder.file("mute", "");
    wait("it is only seen", || film.now().unheard);
    fail(&folder);
    std::thread::sleep(std::time::Duration::from_millis(300));
    wait("it is seen still", || is(&film, Going::Plays));
    assert!(film.now().unheard && !film.now().short);

    // This one cannot go to where it was, so it does not go on: its end is missing, and its sound is one that is heard.
    let whole = std::fs::read(sample("long.mkv")).unwrap();
    let (folder, preview) = new();
    let play = preview.play(folder.file("a.mkv", &whole[..whole.len() - 1]));
    assert!(!play.media().seeks);
    start(&play);
    wait("it goes on", || play.now().at > SECOND);
    fail(&folder);
    wait("it says so", || play.now().lost);
    let now = play.now();
    assert!(now.going == Going::Ended && now.at >= SECOND);
    play.tell(Command::Play);
    wait("it begins again", || {
        is(&play, Going::Plays) && play.now().at < SECOND / 2
    });
    assert!(!play.now().lost && !play.is_over());
}
