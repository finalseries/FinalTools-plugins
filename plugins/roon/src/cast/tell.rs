//! What the page on the TV is told: which song it is, its words, its cover, and where it is. The page counts on by itself, so
//! that it is told where the song is only when that is not where it counted to.

use std::sync::Arc;
use std::time::{Duration, Instant};

use lang::tr;
use serde_json::{json, Value};

use crate::kept::Look;
use crate::lyrics::sheet::{By, Sheet, Verse};
use crate::lyrics::Words;
use crate::player::Player;
use crate::socket::base64;
use crate::zones::{Lines, State};

/// The page takes this for a sign that somebody is still there.
const STILL: Duration = Duration::from_secs(10);
/// The page is told anew where the song is when it is this far off.
const OFF: u32 = 300;
/// A message goes in parts of no more bytes than this: as a text in a text they may become twice as many, and the TV takes 64 KB.
const PART: usize = 30_000;
/// A cover that is larger is left out. None is.
const LARGE: usize = 3 << 20;

#[derive(Clone, Debug, PartialEq)]
struct Song {
    /// With the same name twice in a row it is another one.
    number: u64,
    lines: Lines,
    /// How long it is. A stream has no end.
    of: Option<u32>,
}

/// Its words. The page waits for them before it does without.
#[derive(Clone)]
enum Sung {
    Waits,
    None,
    There(Arc<Sheet>, Shows),
}

/// What of a line is shown beside its words.
#[derive(Clone, Copy, PartialEq)]
struct Shows {
    means: bool,
    ruby: bool,
    roman: bool,
    duet: bool,
    effects: bool,
}

impl From<Look> for Shows {
    fn from(look: Look) -> Shows {
        Shows {
            means: look.meaning,
            ruby: look.ruby,
            roman: look.roman,
            duet: look.duet,
            effects: look.effects,
        }
    }
}

impl PartialEq for Sung {
    fn eq(&self, other: &Sung) -> bool {
        match (self, other) {
            (Sung::Waits, Sung::Waits) | (Sung::None, Sung::None) => true,
            (Sung::There(a, shown), Sung::There(b, shows)) => Arc::ptr_eq(a, b) && shown == shows,
            _ => false,
        }
    }
}

/// Where the song is, and since when.
#[derive(Clone, Copy)]
struct Place {
    state: State,
    at: u32,
    since: Instant,
}

/// What the page knows.
#[derive(Default)]
pub struct Teller {
    /// What a song without a name was called.
    unnamed: &'static str,
    /// The inner one is none while nothing plays.
    song: Option<Option<Song>>,
    sung: Option<Sung>,
    cover: Option<Option<Arc<Vec<u8>>>>,
    big: Option<bool>,
    place: Option<Place>,
    /// The position the player had last, and since when. A server tells whole seconds.
    had: Option<(u64, u32, Instant)>,
    parts: u32,
}

fn ms(seconds: f64) -> u32 {
    (seconds.max(0.) * 1000.) as u32
}

fn verse(v: &Verse, shows: Shows) -> Value {
    let mut line = json!({"at": v.at, "text": v.text});
    if !v.sung.is_empty() {
        line["sung"] = json!(v.sung);
    }
    if shows.ruby && !v.ruby.is_empty() {
        line["ruby"] = json!(v.ruby);
    }
    if shows.roman && !v.roman.is_empty() {
        line["roman"] = json!(v.roman);
    }
    if shows.means && !v.under.is_empty() {
        line["under"] = json!(v.under);
    }
    if shows.duet && v.right {
        line["right"] = json!(true);
    }
    if shows.effects {
        if v.lasts > 0 {
            line["lasts"] = json!(v.lasts);
        }
        if let Some(behind) = &v.behind {
            line["behind"] = json!({"from": behind.from, "sung": behind.sung});
        }
        if v.chorus {
            line["chorus"] = json!(true);
        }
    }
    line
}

/// The lines of a song. Who sings each is told where that is not always the same: by a number, or -1 for all of them.
fn lines(sheet: &Sheet, shows: Shows) -> Value {
    let shared = shows.effects && sheet.is_shared();
    let line = |v: &Verse| {
        let mut line = verse(v, shows);
        if shared {
            line["by"] = match v.by {
                By::One(n) => json!(n),
                By::All => json!(-1),
            };
        }
        line
    };
    sheet.verses.iter().map(line).collect()
}

/// As the page shows a picture. None when it is none.
fn picture(bytes: &[u8]) -> Option<String> {
    let kind = match bytes {
        [0xff, 0xd8, ..] => "jpeg",
        [0x89, b'P', b'N', b'G', ..] => "png",
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => "webp",
        _ => return None,
    };
    let small = bytes.len() <= LARGE;
    small.then(|| format!("data:image/{kind};base64,{}", base64(bytes)))
}

impl Teller {
    /// What the page does not know yet at `now`, in the order it is to hear it.
    pub fn next(&mut self, player: &Player, now: Instant) -> Vec<String> {
        let mut all = Vec::new();
        let big = player.look().under_first;
        if self.big != Some(big) {
            self.big = Some(big);
            all.push(json!({"t": "look", "big": big}));
        }
        // While a connection is made anew the TV shows what it showed.
        let zone = player.live();
        let lost = zone.is_none() && player.shown().is_some();
        if !lost {
            let playing = zone.and_then(|z| Some((z, z.playing.as_ref()?)));
            let song = playing.map(|(_, p)| Song {
                number: player.song(),
                lines: p.lines.clone(),
                of: p.length.filter(|l| *l > 0.).map(ms),
            });
            let unnamed = tr!("未知曲目", "Unknown Track");
            let is_unnamed = song.as_ref().is_some_and(|s| s.lines.line1.is_none());
            let other = is_unnamed && self.unnamed != unnamed;
            self.unnamed = unnamed;
            if other || self.song.as_ref() != Some(&song) {
                all.push(match &song {
                    Some(song) => json!({
                        "t": "song",
                        "id": song.number,
                        "title": song.lines.line1.as_deref().unwrap_or(unnamed),
                        "artist": song.lines.line2,
                        "album": song.lines.line3,
                        "of": song.of,
                    }),
                    None => json!({"t": "none"}),
                });
                self.song = Some(song);
                (self.sung, self.cover, self.place) = (None, None, None);
            }
            if playing.is_some() {
                all.extend(self.words(player));
                all.extend(self.picture(player));
            }
            if let Some((zone, playing)) = playing {
                let at = ms(playing.position.unwrap_or(0.));
                all.extend(self.place(player.song(), zone.state, at, now));
            }
        }
        let all: Vec<String> = all.iter().map(Value::to_string).collect();
        all.into_iter().flat_map(|one| self.cut(one)).collect()
    }

    fn words(&mut self, player: &Player) -> Option<Value> {
        let sung = match player.words() {
            Some(Words::Timed(sheet)) => Sung::There(sheet.clone(), player.look().into()),
            Some(_) => Sung::None,
            // Of a stream they are not looked for.
            None if player.sung().is_none() => Sung::None,
            None => Sung::Waits,
        };
        if self.sung.as_ref() == Some(&sung) {
            return None;
        }
        let lines = match &sung {
            Sung::Waits => Value::Null,
            Sung::None => json!([]),
            Sung::There(sheet, shows) => self::lines(sheet, *shows),
        };
        let mut told = json!({"t": "words", "lines": lines});
        if matches!(sung, Sung::There(_, Shows { effects: true, .. })) {
            told["effects"] = json!(true);
        }
        self.sung = Some(sung);
        Some(told)
    }

    /// The one from before stays until it is known what comes.
    fn picture(&mut self, player: &Player) -> Option<Value> {
        let cover = player.poster()?;
        let same = match (&self.cover, &cover) {
            (Some(Some(was)), Some(is)) => Arc::ptr_eq(was, is),
            (Some(None), None) => true,
            _ => false,
        };
        if same {
            return None;
        }
        let data = cover.as_ref().and_then(|c| picture(c));
        self.cover = Some(cover);
        Some(json!({"t": "cover", "data": data}))
    }

    fn place(&mut self, song: u64, state: State, told: u32, now: Instant) -> Option<Value> {
        let moves = state == State::Playing;
        // Something else changed within the second.
        let since = match self.had {
            Some((of, at, since)) if moves && of == song && at == told => since,
            _ => now,
        };
        self.had = moves.then_some((song, told, since));
        let gone = |since: Instant| now.saturating_duration_since(since).as_millis() as u32;
        let at = told + gone(since).min(999);
        if let Some(place) = self.place.filter(|p| p.state == state) {
            let counted = if moves {
                place.at + gone(place.since)
            } else {
                place.at
            };
            let still = now.saturating_duration_since(place.since) < STILL;
            if still && counted.abs_diff(at) <= OFF {
                return None;
            }
        }
        self.place = Some(Place {
            state,
            at,
            since: now,
        });
        let state = match state {
            State::Playing => "playing",
            State::Loading => "loading",
            State::Paused => "paused",
            State::Stopped => "stopped",
        };
        Some(json!({"t": "at", "at": at, "state": state}))
    }

    fn cut(&mut self, one: String) -> Vec<String> {
        if one.len() <= PART {
            return vec![one];
        }
        self.parts += 1;
        let mut parts = Vec::new();
        let mut rest = &one[..];
        while !rest.is_empty() {
            let mut ends = rest.len().min(PART);
            while !rest.is_char_boundary(ends) {
                ends -= 1;
            }
            let (part, after) = rest.split_at(ends);
            parts.push(part);
            rest = after;
        }
        let of = parts.len();
        let part = |(n, text): (usize, &&str)| {
            json!({"t": "part", "id": self.parts, "n": n, "of": of, "text": text}).to_string()
        };
        parts.iter().enumerate().map(part).collect()
    }
}
