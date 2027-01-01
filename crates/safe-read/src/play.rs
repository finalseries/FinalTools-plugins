//! A file that plays: what it is, how far it is, and what it is told to do. The process that reads it plays it as well, and
//! nothing is heard before it is told to.

use std::os::windows::io::{AsHandle, BorrowedHandle, OwnedHandle};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::location::visible;

/// Has this done by what plays in that run.
pub(crate) type Tell = Arc<dyn Fn(u64, Command) + Send + Sync>;

/// No title is longer, in characters.
const LONGEST: usize = 1_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    /// From where it is, or from the beginning if it is at its end.
    Play,
    Pause,
    /// To so many microseconds from the beginning. It pauses there if it did before.
    Seek(u64),
    /// In percent.
    Volume(u32),
    Mute(bool),
    /// In percent: 100 is as fast as it was made.
    Speed(u32),
    /// From the beginning again after the end.
    Repeat(bool),
}

/// What there is of the sound of a file, or of its picture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Track {
    #[default]
    None,
    Plays,
    /// It is there, and Windows does not play it.
    Cannot,
    /// It is there, and this computer has nothing to be heard on.
    Unheard,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Media {
    /// As it is seen: the right way up, with dots as wide as high. None if there is only sound.
    pub size: Option<(u32, u32)>,
    /// In microseconds, if anybody knows.
    pub length: Option<u64>,
    pub seeks: bool,
    pub picture: Track,
    pub sound: Track,
    /// How many there are of that, of which one is heard.
    pub sounds: u32,
    pub title: Option<String>,
    pub artist: Option<String>,
}

impl Media {
    /// Whoever reads the file may have been taken over by it.
    pub(crate) fn seen(mut self) -> Media {
        for text in [&mut self.title, &mut self.artist] {
            let all = text.take().unwrap_or_default();
            let some: String = all.trim().chars().take(LONGEST).collect();
            *text = (!some.is_empty()).then(|| visible(&some));
        }
        self
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Going {
    #[default]
    Paused,
    Plays,
    /// It would play, and waits for more of the file.
    Loads,
    Ended,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Now {
    /// In microseconds.
    pub at: u64,
    pub going: Going,
    /// In percent.
    pub speed: u32,
    /// Some of it is missing: it ends before its end.
    pub short: bool,
    /// It has a sound, and since it began there is nothing left to be heard on.
    pub unheard: bool,
    /// Where it was told to go last it cannot go, only near it.
    pub near: bool,
    /// It stopped, and can only begin again: what it was heard on was gone, and it cannot go to where it was.
    pub lost: bool,
}

impl Default for Now {
    fn default() -> Now {
        Now {
            at: 0,
            going: Going::Paused,
            speed: 100,
            short: false,
            unheard: false,
            near: false,
            lost: false,
        }
    }
}

impl Now {
    /// What is said of it beside where it is.
    pub(crate) fn news(&self) -> (Going, bool, bool, bool) {
        (self.going, self.short, self.unheard, self.lost)
    }
}

/// What plays. One and the same for all who have it.
#[derive(Clone)]
pub struct Play(Arc<Line>);

struct Line {
    run: u64,
    media: Media,
    picture: Option<OwnedHandle>,
    tell: Tell,
    state: Mutex<State>,
}

struct State {
    now: Now,
    since: Instant,
    /// How much it was told and has not done yet.
    asked: u32,
    over: bool,
}

impl Play {
    pub(crate) fn new(run: u64, media: Media, picture: Option<OwnedHandle>, tell: Tell) -> Play {
        Play(Arc::new(Line {
            run,
            media: media.seen(),
            picture,
            tell,
            state: Mutex::new(State {
                now: Now::default(),
                since: Instant::now(),
                asked: 0,
                over: false,
            }),
        }))
    }

    /// One without a process behind it: `tell` hears what it is told, and [`Play::heard`] says what came of it.
    pub fn by_hand(media: Media, tell: impl Fn(Command) + Send + Sync + 'static) -> Play {
        Play::new(0, media, None, Arc::new(move |_, command| tell(command)))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn media(&self) -> &Media {
        &self.0.media
    }

    /// The surface Windows shows it on, for DirectComposition: it is there also after the process has ended, with what was
    /// seen last.
    pub fn picture(&self) -> Option<BorrowedHandle<'_>> {
        self.0.picture.as_ref().map(AsHandle::as_handle)
    }

    /// Does not wait. After [`Play::is_over`] nothing comes of it.
    pub fn tell(&self, command: Command) {
        {
            let mut state = self.state();
            if state.over {
                return;
            }
            state.asked = state.asked.saturating_add(1);
        }
        (self.0.tell)(self.0.run, command);
    }

    /// Where it is, reckoned from when that was heard last.
    pub fn now(&self) -> Now {
        self.reckoned(&self.state())
    }

    fn reckoned(&self, state: &State) -> Now {
        let mut now = state.now;
        if now.going == Going::Plays && !state.over {
            // It is heard of more often than that.
            let since = state.since.elapsed().min(Duration::from_secs(1));
            let more = since.as_micros() as u64 * u64::from(now.speed) / 100;
            now.at = now.at.saturating_add(more);
            now.at = now.at.min(self.0.media.length.unwrap_or(u64::MAX));
        }
        now
    }

    /// Nothing more comes of it: its file is gone, or something went wrong.
    pub fn is_over(&self) -> bool {
        self.state().over
    }

    /// Where it is, and how much more of what it was told is done. False if it was not told so much.
    pub fn heard(&self, now: Now, done: u32) -> bool {
        let mut state = self.state();
        if state.over || done > state.asked {
            return false;
        }
        state.asked -= done;
        (state.now, state.since) = (now, Instant::now());
        true
    }

    pub fn end(&self) {
        let mut state = self.state();
        let now = self.reckoned(&state);
        (state.now, state.asked, state.over) = (now, 0, true);
        state.now.going = Going::Paused;
    }

    /// Something it was told is not done yet: how it goes is as it was before that.
    pub fn is_waited_for(&self) -> bool {
        self.state().asked > 0
    }
}

impl PartialEq for Play {
    fn eq(&self, other: &Play) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Play {}

impl std::fmt::Debug for Play {
    fn fmt(&self, to: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let state = self.state();
        write!(to, "Play({:?}, {} asked", state.now, state.asked)?;
        write!(to, "{})", if state.over { ", over" } else { "" })
    }
}

/// `1:02`, or `1:00:02` from an hour on.
pub fn clock(micros: u64) -> String {
    let all = micros / 1_000_000;
    let (hours, minutes, seconds) = (all / 3_600, all / 60 % 60, all % 60);
    match hours {
        0 => format!("{minutes}:{seconds:02}"),
        _ => format!("{hours}:{minutes:02}:{seconds:02}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_day_does_not_begin_anew() {
        for (seconds, text) in [
            (0, "0:00"),
            (62, "1:02"),
            (3_599, "59:59"),
            (3_600, "1:00:00"),
            (26 * 3_600 + 61, "26:01:01"),
        ] {
            assert_eq!(clock(seconds * 1_000_000 + 999_999), text);
        }
    }

    #[test]
    fn what_it_was_not_told_it_cannot_have_done() {
        let told = Arc::new(Mutex::new(Vec::new()));
        let to = told.clone();
        let play = Play::by_hand(Media::default(), move |c| to.lock().unwrap().push(c));
        let now = |at| Now {
            at,
            ..Now::default()
        };
        assert!(play.heard(now(5), 0) && !play.heard(now(5), 1));
        play.tell(Command::Seek(7));
        play.tell(Command::Pause);
        assert!(play.is_waited_for() && play.heard(now(7), 2) && !play.is_waited_for());
        assert_eq!(play.now(), now(7));
        play.end();
        play.tell(Command::Play);
        assert!(play.is_over() && !play.heard(now(8), 0));
        assert_eq!(play.now().at, 7);
        assert_eq!(*told.lock().unwrap(), [Command::Seek(7), Command::Pause]);
    }

    #[test]
    fn it_goes_on_between_two_words_but_not_past_its_end() {
        let media = Media {
            length: Some(1_000),
            ..Media::default()
        };
        let play = Play::by_hand(media, |_| {});
        let going = Going::Plays;
        let of = |at, speed| Now {
            at,
            going,
            speed,
            ..Now::default()
        };
        assert!(play.heard(of(0, 200), 0));
        std::thread::sleep(Duration::from_millis(5));
        assert_eq!(play.now().at, 1_000);
        // Whoever says it may say anything.
        let play = Play::by_hand(Media::default(), |_| {});
        assert!(play.heard(of(u64::MAX, u32::MAX), 0));
        std::thread::sleep(Duration::from_millis(5));
        assert_eq!(play.now().at, u64::MAX);
    }

    #[test]
    fn what_a_file_calls_itself_is_seen_as_it_is() {
        let media = Media {
            title: Some(format!(" a\u{202E}b\0{}", "c".repeat(5_000))),
            artist: Some(" \n".into()),
            ..Media::default()
        };
        let media = media.seen();
        let title = media.title.unwrap();
        assert!(title.starts_with("a[U+202E]b[U+0000]ccc") && title.len() < 1_100);
        assert_eq!(media.artist, None);
    }
}
