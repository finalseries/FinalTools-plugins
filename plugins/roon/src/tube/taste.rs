//! What the person likes to hear. What was played here is remembered, with how it went: heard for long enough, passed over at
//! once, chosen by hand, or given a heart. From the songs comes what the person thinks of their musicians. What is offered
//! for that is drawn in [`super::guess`], and how much of each sort is told here, by what became of it before.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use super::deck::Track;
use super::guess::Pool;
use crate::chinese::simplified;

/// Songs that are remembered. Those that say least of the person go first.
const MOST: usize = 1000;
pub const DAY: u64 = 24 * 60 * 60;
/// After so long a song says half as much. What one likes to hear changes faster than what one likes to see.
const HALF: f64 = 90.0 * DAY as f64;
/// What each says of a song, and between what the sum stays.
pub const HEARD: f64 = 1.0;
pub const CHOSEN: f64 = 0.5;
pub const SKIPPED: f64 = -1.0;
const LEAST: f64 = -4.0;
const LARGEST: f64 = 12.0;
/// A heart says as much as three times heard, and does not fade.
const LOVE: f64 = 3.0;
/// Passed over twice, it is not offered until that is long ago.
const UNWANTED: f64 = -1.5;
/// All that is known of a musician says that the person does not want to hear them.
const TURNED: f64 = -2.0;
/// A song that YouTube was told is liked, which says as much as one that was heard.
const LIKED: f64 = 1.0;
/// What was offered is not offered again for so long, and so much of it is remembered.
const RESTS: u64 = 3 * DAY;
const SHOWN: usize = 900;

/// Why something is offered: it is like what the person hears, it is of somebody whom others hear with that, or it is of a
/// sort that they never hear.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub enum Sort {
    Near,
    Bridge,
    New,
}

impl Sort {
    pub const ALL: [Sort; 3] = [Sort::Near, Sort::Bridge, Sort::New];

    /// The heading over them, which [`super::shelf::heading`] has the words of.
    pub fn heading(self) -> &'static str {
        match self {
            Sort::Near => "near",
            Sort::Bridge => "bridge",
            Sort::New => "new",
        }
    }

    /// How much of a list it is before anything is known of how it is taken.
    fn share(self) -> f64 {
        match self {
            Sort::Near => 0.6,
            Sort::Bridge | Sort::New => 0.2,
        }
    }
}

/// What a song is to the person, for a sentence that names it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Call {
    #[default]
    Heard,
    Often,
    Loved,
    /// They told YouTube so.
    Liked,
}

/// How often something of a sort was heard or given a heart, and how often passed over.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
struct Tally {
    good: u32,
    bad: u32,
}

/// Something that was offered.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
struct Shown {
    name: String,
    sort: Sort,
    when: u64,
}

/// A song, with what became of it.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Song {
    pub track: Track,
    /// See [`name`]. Among a thousand of them one is looked for often.
    name: String,
    /// All that was said of it, as much as it was worth at `last`.
    weight: f64,
    /// How often it was heard, and when something was said of it last.
    pub heard: u32,
    pub last: u64,
    /// The person does not want to be offered it.
    pub never: bool,
    /// When it was given a heart.
    pub loved: Option<u64>,
}

impl Song {
    /// The person heard it, or likes it. One that was only passed over may come again.
    pub fn is_known(&self) -> bool {
        self.heard > 0 || self.loved.is_some()
    }

    /// How much it says that the person likes it.
    fn says(&self, now: u64) -> f64 {
        let love = self.loved.map_or(0.0, |_| LOVE);
        self.faded(now) + love
    }

    fn faded(&self, now: u64) -> f64 {
        self.weight * 0.5f64.powf(now.saturating_sub(self.last) as f64 / HALF)
    }
}

/// What the person thinks of somebody, from their songs.
#[derive(Clone, Debug, PartialEq)]
pub struct Musician {
    pub name: String,
    /// Their page, where that is known.
    pub id: Option<String>,
    pub image: Option<String>,
    pub weight: f64,
    /// Songs of theirs that were heard, and those with a heart.
    pub heard: usize,
    pub loved: usize,
    /// The one that is liked best, how much that is, and what to call it.
    pub best: (String, f64, Call),
}

impl Musician {
    /// The person heard them, or likes something of theirs. Who was only passed over is as new as before.
    pub fn is_known(&self) -> bool {
        self.heard > 0 || self.loved > 0 || self.weight > 0.0
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Taste {
    songs: Vec<Song>,
    /// What the site said, from which lists are drawn.
    pub pool: Pool,
    /// For each of [`Sort::ALL`].
    tallies: [Tally; 3],
    /// The latest is the last.
    shown: Vec<Shown>,
}

/// Whoever sings it first, as they are written.
fn first(track: &Track) -> &str {
    if let Some((name, _)) = &track.by {
        return name;
    }
    // One language: what stands between names in one that the site gives.
    let by = track.artist.split([',', '、', '&', '/', '，']).next();
    by.unwrap_or_default().trim()
}

/// To be found again by: the site writes the same in both Chinese scripts.
fn plain(text: &str) -> String {
    let text = match text.is_ascii() {
        true => text.to_lowercase(),
        false => simplified(text).to_lowercase(),
    };
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

/// What a musician is called. Their other name, in Latin letters, is not everywhere beside the one they have.
pub fn called(name: &str) -> String {
    let name = short(name);
    let own = name.split_whitespace().filter(|w| !w.is_ascii());
    match own.collect::<String>().as_str() {
        "" => plain(name),
        own => plain(own),
    }
}

pub fn musician(track: &Track) -> String {
    called(first(track))
}

/// The same for one song, which the site has several times.
pub fn name(track: &Track) -> String {
    format!("{}\n{}", plain(&track.title), musician(track))
}

/// Without what is added in brackets, which would leave no room for the rest of the line.
pub fn short(title: &str) -> &str {
    let all = title.trim();
    // One language: brackets in titles of songs.
    let short = all.split(['(', '（', '[', '【']).next().unwrap_or_default();
    match short.trim() {
        "" => all,
        short => short,
    }
}

/// From nothing to nearly one.
pub fn part(of: f64) -> f64 {
    let of = of.max(0.0);
    of / (of + 3.0)
}

impl Taste {
    pub fn song(&self, track: &Track) -> Option<&Song> {
        let (id, name_) = (&track.id, name(track));
        let same = |s: &&Song| s.track.id == *id || s.name == name_;
        self.songs.iter().find(same)
    }

    /// The one there is of it, or a new one.
    fn own(&mut self, track: &Track, now: u64) -> &mut Song {
        let is = self.song(track).map(|s| s.track.id.clone());
        let at = is.and_then(|id| self.songs.iter().position(|s| s.track.id == id));
        let at = at.unwrap_or_else(|| {
            if self.songs.len() >= MOST {
                // What the person said in so many words is not forgotten for what they only heard.
                let says = |s: &Song| match s.never || s.loved.is_some() {
                    true => f64::MAX,
                    false => s.says(now).abs(),
                };
                let least = self.songs.iter().enumerate();
                let least = least.min_by(|a, b| says(a.1).total_cmp(&says(b.1)));
                let least = least.map_or(0, |(n, _)| n);
                self.songs.swap_remove(least);
            }
            self.songs.push(Song {
                track: track.clone(),
                name: name(track),
                last: now,
                ..Song::default()
            });
            self.songs.len() - 1
        });
        let song = &mut self.songs[at];
        if song.track.by.is_none() {
            // It was not told where it was found first.
            song.track.by.clone_from(&track.by);
        }
        song
    }

    fn add(&mut self, track: &Track, by: f64, now: u64) -> &mut Song {
        let song = self.own(track, now);
        song.weight = (song.faded(now) + by).clamp(LEAST, LARGEST);
        song.last = now;
        song
    }

    /// What became of something that was offered says how much of its sort is wanted.
    fn tell(&mut self, track: &Track, good: bool, now: u64) {
        let name = name(track);
        let mut shown = self.shown.iter().rev();
        let is = |s: &&Shown| s.name == name && now.saturating_sub(s.when) < RESTS;
        if let Some(sort) = shown.find(is).map(|s| s.sort) {
            let tally = &mut self.tallies[sort as usize];
            match good {
                true => tally.good += 1,
                false => tally.bad += 1,
            }
        }
    }

    /// It was heard for long enough to say something.
    pub fn heard(&mut self, track: &Track, now: u64) {
        self.add(track, HEARD, now).heard += 1;
        self.tell(track, true, now);
    }

    /// The person went on to the next at once.
    pub fn skipped(&mut self, track: &Track, now: u64) {
        self.add(track, SKIPPED, now);
        self.tell(track, false, now);
    }

    /// The person asked for this very song.
    pub fn chosen(&mut self, track: &Track, now: u64) {
        self.add(track, CHOSEN, now).never = false;
    }

    /// It has a heart from here on, or none any more.
    pub fn love(&mut self, track: &Track, on: bool, now: u64) {
        if !on && self.song(track).is_none() {
            return;
        }
        let song = self.own(track, now);
        let was = song.loved.is_some();
        song.loved = on.then(|| song.loved.unwrap_or(now));
        song.never &= !on;
        if on && !was {
            self.tell(track, true, now);
        }
        self.tidy();
    }

    /// What was said and taken back is as if it had never been said.
    fn tidy(&mut self) {
        let says = |s: &Song| s.is_known() || s.never || s.weight != 0.0;
        self.songs.retain(says);
    }

    pub fn is_loved(&self, track: &Track) -> bool {
        self.song(track).is_some_and(|s| s.loved.is_some())
    }

    /// It is not to be offered any more, or may be again.
    pub fn never(&mut self, track: &Track, on: bool, now: u64) {
        if !on && self.song(track).is_none() {
            return;
        }
        let song = self.own(track, now);
        song.never = on;
        if on {
            song.loved = None;
            self.tell(track, false, now);
        } else {
            // Nor does it count that it was passed over.
            song.weight = song.weight.max(0.0);
        }
        self.tidy();
    }

    pub fn unwanted(&self, track: &Track, now: u64) -> bool {
        let song = self.song(track);
        song.is_some_and(|s| s.never || s.says(now) <= UNWANTED)
    }

    /// How much each song says that the person likes: what was heard here, and what they told YouTube.
    pub fn likes(&self, now: u64) -> Vec<(Track, f64)> {
        let own = self.songs.iter().filter(|s| !s.never);
        let mut all: Vec<(Track, f64)> = own.map(|s| (s.track.clone(), s.says(now))).collect();
        let mut at: HashMap<String, usize> = HashMap::new();
        for (n, (track, _)) in all.iter().enumerate() {
            at.insert(name(track), n);
        }
        let liked = &self.pool.liked;
        for track in liked.iter().filter(|t| !self.unwanted(t, now)) {
            match at.get(&name(track)) {
                Some(&n) => all[n].1 += LIKED,
                None => {
                    at.insert(name(track), all.len());
                    all.push((track.clone(), LIKED));
                }
            }
        }
        all.retain(|(_, weight)| *weight > 0.05);
        all
    }

    /// What the person thinks of each musician they heard, good or bad.
    pub fn musicians(&self, now: u64) -> HashMap<String, Musician> {
        let mut all: HashMap<String, Musician> = HashMap::new();
        let mut add = |track: &Track, says: f64, heard: bool, loved: bool, call: Call| {
            if first(track).is_empty() {
                return;
            }
            let one = all.entry(musician(track)).or_insert_with(|| Musician {
                name: first(track).into(),
                id: None,
                image: None,
                weight: 0.0,
                heard: 0,
                loved: 0,
                best: (String::new(), f64::MIN, Call::Heard),
            });
            one.weight += says;
            one.heard += usize::from(heard);
            one.loved += usize::from(loved);
            one.id = one.id.take().or(track.by.clone().map(|b| b.1));
            if says > one.best.1 {
                one.best = (short(&track.title).into(), says, call);
                one.image = track.image.clone().or(one.image.take());
            }
        };
        for song in &self.songs {
            let says = match song.never {
                true => SKIPPED,
                false => song.says(now),
            };
            let call = match song.heard {
                _ if song.loved.is_some() => Call::Loved,
                0..3 => Call::Heard,
                _ => Call::Often,
            };
            let (heard, loved) = (song.heard > 0, song.loved.is_some());
            add(&song.track, says, heard, loved, call);
        }
        for track in &self.pool.liked {
            if self.song(track).is_none() {
                add(track, LIKED, false, false, Call::Liked);
            }
        }
        all
    }

    /// Passed over again and again, and nothing of theirs is liked.
    pub fn turned(of: &Musician) -> bool {
        of.weight <= TURNED
    }

    /// How much of a list each of [`Sort::ALL`] is to be. What is taken well comes more often, and none goes for ever.
    pub fn shares(&self) -> [f64; 3] {
        let one = |sort: Sort| {
            let Tally { good, bad } = self.tallies[sort as usize];
            // Many of each make it no surer than this, or it could never turn again.
            let of = f64::from(good + bad).max(1.0);
            let few = (20.0 / of).min(1.0);
            let (good, bad) = (f64::from(good) * few, f64::from(bad) * few);
            sort.share() * (good + 1.0) / (good + bad + 2.0)
        };
        let all = Sort::ALL.map(one);
        let sum: f64 = all.iter().sum();
        all.map(|s| s / sum)
    }

    /// What was offered lately.
    pub fn shown(&self, now: u64) -> HashSet<String> {
        let lately = |s: &&Shown| now.saturating_sub(s.when) < RESTS;
        let lately = self.shown.iter().filter(lately);
        lately.map(|s| s.name.clone()).collect()
    }

    pub fn show(&mut self, all: impl Iterator<Item = (String, Sort)>, now: u64) {
        self.shown.retain(|s| now.saturating_sub(s.when) < RESTS);
        let new = all.map(|(name, sort)| Shown {
            name,
            sort,
            when: now,
        });
        self.shown.extend(new);
        let over = self.shown.len().saturating_sub(SHOWN);
        self.shown.drain(..over);
    }

    /// The songs with a heart, the latest first, and those that are not to be offered.
    pub fn hearts(&self) -> Vec<Track> {
        let mut all: Vec<&Song> = self.songs.iter().filter(|s| s.loved.is_some()).collect();
        all.sort_by_key(|s| std::cmp::Reverse(s.loved));
        all.into_iter().map(|s| s.track.clone()).collect()
    }

    pub fn nevers(&self) -> Vec<Track> {
        let mut all: Vec<&Song> = self.songs.iter().filter(|s| s.never).collect();
        all.sort_by_key(|s| std::cmp::Reverse(s.last));
        all.into_iter().map(|s| s.track.clone()).collect()
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub const NOW: u64 = 2_000_000_000;

    pub fn track(id: &str, by: &str) -> Track {
        Track {
            id: id.into(),
            title: id.into(),
            artist: by.into(),
            ..Track::default()
        }
    }

    #[test]
    fn what_was_said_and_taken_back_leaves_nothing() {
        let mut taste = Taste::default();
        let song = track("a", "x");
        for on in [false, true, false] {
            taste.love(&song, on, NOW);
        }
        assert!(taste.song(&song).is_none());
        for on in [false, true, false] {
            taste.never(&song, on, NOW);
        }
        assert!(taste.song(&song).is_none() && taste.musicians(NOW).is_empty());
        // What was heard stays.
        taste.heard(&song, NOW);
        taste.love(&song, true, NOW);
        taste.love(&song, false, NOW);
        assert!(taste.song(&song).is_some_and(Song::is_known));
    }

    #[test]
    fn a_song_is_the_same_in_both_scripts() {
        let one = |title: &str, by: &str| Track {
            title: title.into(),
            ..track("x", by)
        };
        let (old, new) = (one("會呼吸的痛", "梁靜茹"), one("会呼吸的痛 ", "梁静茹"));
        assert_eq!((name(&old), musician(&old)), (name(&new), musician(&new)));
        assert_ne!(musician(&old), musician(&one("a", "Fish")));
        for (one, other) in [
            ("五月天 (Mayday)", "五月天"),
            ("曹格 Gary Chaw", "曹格"),
            ("Gary Chaw", "gary chaw "),
        ] {
            assert_eq!(called(one), called(other));
        }
    }

    #[test]
    fn a_reason_names_the_song_without_what_is_in_brackets() {
        assert_eq!(short("癡情玫瑰花（合作音乐人：洪春風）"), "癡情玫瑰花");
        assert_eq!(short("Runaway (Live) [HD]"), "Runaway");
        assert_eq!(short("（无题）"), "（无题）");
    }

    #[test]
    fn what_was_heard_long_ago_says_less_and_a_heart_does_not() {
        let mut taste = Taste::default();
        let song = track("a", "x");
        taste.heard(&song, NOW);
        let at = |taste: &Taste, days: u64| taste.song(&song).unwrap().says(NOW + days * DAY);
        assert!((at(&taste, 0) - 1.0).abs() < 1e-9 && (at(&taste, 90) - 0.5).abs() < 1e-9);
        taste.love(&song, true, NOW);
        assert!(at(&taste, 900) >= LOVE);
        taste.love(&song, false, NOW);
        assert!((at(&taste, 180) - 0.25).abs() < 1e-9);
    }

    #[test]
    fn a_song_passed_over_twice_is_not_offered_until_later() {
        let mut taste = Taste::default();
        let song = track("a", "x");
        taste.skipped(&song, NOW);
        assert!(!taste.unwanted(&song, NOW));
        taste.skipped(&song, NOW);
        // The same song has another number elsewhere.
        let same = Track {
            id: "b".into(),
            title: " A ".into(),
            ..track("a", "X、Y")
        };
        assert!(taste.unwanted(&song, NOW) && taste.unwanted(&same, NOW));
        assert!(!taste.unwanted(&song, NOW + 90 * DAY));
        taste.never(&song, true, NOW);
        assert!(taste.unwanted(&song, NOW + 900 * DAY));
        assert_eq!(taste.nevers().len(), 1);
        taste.never(&song, false, NOW);
        assert!(!taste.unwanted(&song, NOW) && taste.nevers().is_empty());
        // A heart is a word against all that.
        taste.never(&song, true, NOW);
        taste.love(&song, true, NOW);
        assert!(!taste.unwanted(&song, NOW) && taste.is_loved(&same));
    }

    #[test]
    fn what_says_least_makes_room() {
        let mut taste = Taste::default();
        let song = |n: usize| track(&format!("a{n}"), &format!("by a{n}"));
        for n in 0..MOST {
            taste.add(&song(n), if n == 7 || n == 9 { 0.1 } else { 1.0 }, NOW);
        }
        taste.never(&song(7), true, NOW);
        taste.love(&song(9), true, NOW);
        taste.add(&song(8), -0.9, NOW);
        taste.heard(&track("new", "x"), NOW);
        assert_eq!(taste.songs.len(), MOST);
        assert!(taste.song(&song(8)).is_none());
        assert!(taste.song(&song(7)).is_some() && taste.song(&song(9)).is_some());
    }

    #[test]
    fn a_musician_is_what_their_songs_are() {
        let mut taste = Taste::default();
        for n in 0..3 {
            taste.heard(&track("old (Live)", "One、Two"), NOW + n);
        }
        taste.love(&track("best", "one"), true, NOW);
        for id in ["p", "q", "r"] {
            taste.skipped(&track(id, "bad"), NOW);
        }
        taste.pool.liked = vec![track("l", "three"), track("best", "one")];
        let all = taste.musicians(NOW);
        let one = &all["one"];
        assert_eq!((one.name.as_str(), one.heard, one.loved), ("One", 1, 1));
        assert!(one.weight > 5.9 && !Taste::turned(one));
        assert!(Taste::turned(&all["bad"]));
        assert_eq!(
            (all["three"].best.0.as_str(), all["three"].best.2),
            ("l", Call::Liked)
        );
        assert_eq!(taste.likes(NOW).len(), 3);
    }

    #[test]
    fn what_is_taken_well_comes_more_often() {
        let mut taste = Taste::default();
        let [near, bridge, new] = taste.shares();
        assert!((near - 0.6).abs() < 1e-9 && (bridge - new).abs() < 1e-9);
        let songs: Vec<Track> = (0..60).map(|n| track(&format!("s{n}"), "x")).collect();
        let sort = |n: usize| if n < 30 { Sort::Bridge } else { Sort::New };
        let all = songs.iter().enumerate().map(|(n, t)| (name(t), sort(n)));
        taste.show(all, NOW);
        assert_eq!(taste.shown(NOW).len(), 60);
        for (n, song) in songs.iter().enumerate() {
            match sort(n) {
                Sort::Bridge => taste.heard(song, NOW),
                _ => taste.skipped(song, NOW),
            }
        }
        // What was not offered, or long ago, says nothing of that.
        taste.skipped(&track("other", "y"), NOW);
        taste.skipped(&songs[0], NOW + RESTS);
        assert_eq!(taste.tallies[Sort::Bridge as usize].bad, 0);
        let [_, bridge, new] = taste.shares();
        assert!(bridge > 0.3 && new > 0.005 && new < 0.05, "{bridge} {new}");
        assert!(taste.shown(NOW + RESTS).is_empty());
    }
}
