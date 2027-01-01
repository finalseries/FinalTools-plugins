//! Whether the screen stays on. Windows tells that only of all programs together, so this is the only test here.
#![cfg(windows)]

mod common;

use std::io::Write;
use std::time::Duration;

use common::*;
use safe_read::play::{Command, Going};
use windows::Win32::System::Power::{
    CallNtPowerInformation, SystemExecutionState, ES_DISPLAY_REQUIRED,
};

/// Whether anybody keeps it on.
fn is_kept_on() -> bool {
    let mut state = 0_u32;
    let to = (&raw mut state).cast();
    // SAFETY: as much is written as there is room for.
    let asked = unsafe { CallNtPowerInformation(SystemExecutionState, None, 0, Some(to), 4) };
    asked.ok().unwrap();
    state & ES_DISPLAY_REQUIRED.0 != 0
}

#[test]
fn the_screen_stays_on_only_while_a_film_plays() {
    if !has_player() {
        return;
    }
    if is_kept_on() {
        let said = "NOT TESTED HERE: something else keeps the screen on\n";
        let _ = std::io::stderr().write_all(said.as_bytes());
        return;
    }
    let preview = Preview::new();
    let off = || !is_kept_on();
    let film = preview.play(sample("film.mp4"));
    assert!(off(), "nothing plays yet");
    film.tell(Command::Repeat(true));
    for _ in 0..2 {
        start(&film);
        wait("it is kept on", is_kept_on);
        film.tell(Command::Pause);
        wait("not while it is paused", off);
    }
    film.tell(Command::Repeat(false));
    start(&film);
    wait("it is kept on again", is_kept_on);
    wait("it ends", || is(&film, Going::Ended));
    wait("not after its end", off);
    if has_sound() {
        let folder = Folder::new();
        let song = preview.play(folder.file("a.wav", wav(5)));
        start(&song);
        wait("it plays", || song.now().at > 300_000);
        std::thread::sleep(Duration::from_millis(100));
        assert!(off() && is(&song, Going::Plays), "nobody looks at a song");
    }
    // Something else is looked at, and then nothing any more.
    for _ in 0..2 {
        let film = preview.play(sample("film.mp4"));
        film.tell(Command::Repeat(true));
        start(&film);
        wait("it is kept on", is_kept_on);
        preview.show(sample("locked.mp4"));
        wait("not for what is gone", off);
    }
    let film = preview.play(sample("film.mp4"));
    film.tell(Command::Repeat(true));
    start(&film);
    wait("it is kept on", is_kept_on);
    drop(preview);
    wait("not after all of it", off);
}
