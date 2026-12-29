//! What the person likes to hear, and songs they may like as well. What was played here is remembered, with how it went: heard
//! for long enough, passed over at once, chosen by hand. From that come a few songs to ask YouTube for others like them, and of
//! those that come, some are drawn: the likeliest more often than the rest, not many of one musician, a few that are known
//! already, and each with the reason it is there. Who has not heard anything yet gets what the site offers everybody.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use super::api::{seconds, Client, Wrong};
use super::deck::Track;
use crate::{lock, random, win};

/// Songs that are remembered. Those that say least of the person go first.
const MOST: usize = 1000;
const DAY: u64 = 24 * 60 * 60;
/// After so long a song says half as much. What one likes to hear changes faster than what one likes to see.
const HALF: f64 = 90.0 * DAY as f64;
/// What each says of a song, and between what the sum stays.
const HEARD: f64 = 1.0;
const CHOSEN: f64 = 0.5;
const SKIPPED: f64 = -1.0;
const LEAST: f64 = -4.0;
const LARGEST: f64 = 12.0;
/// Passed over twice, it is not offered until that is long ago.
const UNWANTED: f64 = -1.5;
/// It was heard more than once, and is worth hearing again.
const LOVED: f64 = 1.8;
/// A song that YouTube was told is liked, which says as much as one that was heard.
const LIKED: f64 = 1.0;

/// Songs in one list.
const LIST: usize = 30;
/// Asked for others like them.
const SEEDS: usize = 4;
/// While there is nothing to go by, so many of what the site offers are.
const GUESSES: usize = 2;
const OF_ONE_MUSICIAN: usize = 2;
const LIKE_ONE_SONG: usize = 10;
/// Songs in a list that the person knows, and how long none of them was heard.
const KNOWN: usize = 6;
const RESTED: u64 = 3 * DAY;
/// How much chance there is in it. The points are around one.
const CHANCE: f64 = 0.15;
/// With fewer that were not shown yet, the site is asked for more.
const FEW: usize = 12;
/// What it said is good for so long, and one list is.
const FRESH: u64 = DAY / 2;
const STAYS: u64 = 2 * 60 * 60;
/// Lists that are kept, for what is still on the screen, and in order not to show the same again.
const LISTS: usize = 8;

/// A song, with what became of it.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
struct Song {
    track: Track,
    /// All that was said of it, as much as it was worth at `last`.
    weight: f64,
    /// How often it was heard, and when something was said of it last.
    heard: u32,
    last: u64,
    /// The person does not want to be offered it.
    never: bool,
}

impl Song {
    fn weight(&self, now: u64) -> f64 {
        self.weight * 0.5f64.powf(now.saturating_sub(self.last) as f64 / HALF)
    }
}

/// What the site said, from which lists are drawn.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
struct Pool {
    when: u64,
    /// It was asked for somebody who signed in.
    signed: bool,
    /// Offered on the first page, for this person or for everybody.
    home: Vec<Track>,
    /// Songs the person told YouTube they like.
    liked: Vec<Track>,
    /// Songs with others like them, how much each says, and whether it is one of the person's.
    alike: Vec<(Track, f64, bool, Vec<Track>)>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
struct Taste {
    songs: Vec<Song>,
    pool: Pool,
}

/// A song that may be liked, and why.
#[derive(Clone, Debug, PartialEq)]
pub struct Pick {
    pub track: Track,
    pub why: String,
}

/// Whoever sings it first.
fn musician(track: &Track) -> String {
    let by = track.artist.split([',', '、', '&', '/', '，']).next();
    by.unwrap_or_default().trim().to_lowercase()
}

/// The same for one song, which the site has several times.
fn name(track: &Track) -> String {
    let title = track.title.to_lowercase();
    let title: String = title.chars().filter(|c| !c.is_whitespace()).collect();
    format!("{title}\n{}", musician(track))
}

/// Without what is added in brackets, which would leave no room for the rest of the line.
fn short(title: &str) -> &str {
    let all = title.trim();
    let short = all.split(['(', '（', '[', '【']).next().unwrap_or_default();
    match short.trim() {
        "" => all,
        short => short,
    }
}

/// From nothing to nearly one.
fn part(of: f64) -> f64 {
    let of = of.max(0.0);
    of / (of + 3.0)
}

/// Some of these, each as likely as its number says, and none twice.
fn draw<T>(mut from: Vec<(T, f64)>, count: usize, chance: &mut dyn FnMut() -> f64) -> Vec<T> {
    let mut drawn = Vec::new();
    while drawn.len() < count && !from.is_empty() {
        let mut at = chance() * from.iter().map(|f| f.1).sum::<f64>();
        let n = from.iter().position(|f| {
            at -= f.1;
            at < 0.0
        });
        drawn.push(from.swap_remove(n.unwrap_or(from.len() - 1)).0);
    }
    drawn
}

impl Taste {
    fn song(&self, track: &Track) -> Option<&Song> {
        let (id, name_) = (&track.id, name(track));
        let same = |s: &&Song| s.track.id == *id || name(&s.track) == name_;
        self.songs.iter().find(same)
    }

    /// The one there is of it, or a new one.
    fn own(&mut self, track: &Track, now: u64) -> &mut Song {
        let is = self.song(track).map(|s| s.track.id.clone());
        let at = is.and_then(|id| self.songs.iter().position(|s| s.track.id == id));
        let at = at.unwrap_or_else(|| {
            if self.songs.len() >= MOST {
                let says = |s: &Song| {
                    if s.never {
                        f64::MAX
                    } else {
                        s.weight(now).abs()
                    }
                };
                let least = self.songs.iter().enumerate();
                let least = least.min_by(|a, b| says(a.1).total_cmp(&says(b.1)));
                let least = least.map_or(0, |(n, _)| n);
                self.songs.swap_remove(least);
            }
            self.songs.push(Song {
                track: track.clone(),
                last: now,
                ..Song::default()
            });
            self.songs.len() - 1
        });
        &mut self.songs[at]
    }

    fn says(&mut self, track: &Track, by: f64, now: u64) -> &mut Song {
        let song = self.own(track, now);
        song.weight = (song.weight(now) + by).clamp(LEAST, LARGEST);
        song.last = now;
        song
    }

    fn unwanted(&self, track: &Track, now: u64) -> bool {
        let song = self.song(track);
        song.is_some_and(|s| s.never || s.weight(now) <= UNWANTED)
    }

    /// How much each song says that the person likes: what was heard here, and what they told YouTube.
    fn likes(&self, liked: &[Track], now: u64) -> Vec<(Track, f64)> {
        let own = self.songs.iter().filter(|s| !s.never);
        let mut all: Vec<(Track, f64)> = own.map(|s| (s.track.clone(), s.weight(now))).collect();
        let mut at: HashMap<String, usize> = HashMap::new();
        for (n, (track, _)) in all.iter().enumerate() {
            at.insert(name(track), n);
        }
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

    /// Songs to ask for others like them, of a musician each, and how much they say.
    fn seeds(
        &self,
        liked: &[Track],
        now: u64,
        chance: &mut dyn FnMut() -> f64,
    ) -> Vec<(Track, f64)> {
        let likes = self.likes(liked, now).into_iter();
        let drawn = draw(
            likes.map(|(t, w)| ((t, w), w)).collect(),
            usize::MAX,
            chance,
        );
        let mut seen = HashSet::new();
        let one = |(track, _): &(Track, f64)| seen.insert(musician(track));
        drawn.into_iter().filter(one).take(SEEDS).collect()
    }

    /// How many could be in a list that were in none of those before.
    fn left(&self, shown: &HashSet<String>) -> usize {
        let all = self.pool.alike.iter().flat_map(|a| &a.3);
        let all = all.chain(&self.pool.home);
        let new = all.filter(|t| !shown.contains(&name(t)) && self.song(t).is_none());
        new.map(name).collect::<HashSet<_>>().len()
    }

    fn list(
        &self,
        shown: &HashSet<String>,
        now: u64,
        chance: &mut dyn FnMut() -> f64,
    ) -> Vec<Pick> {
        struct One {
            track: Track,
            points: f64,
            why: String,
            /// What the largest part of the points is for.
            most: f64,
            seed: Option<usize>,
            known: bool,
        }
        let mut all: HashMap<String, One> = HashMap::new();
        let mut add = |track: &Track, points: f64, why: &dyn Fn() -> String, seed| {
            let new = || One {
                track: track.clone(),
                points: 0.0,
                why: String::new(),
                most: 0.0,
                seed: None,
                known: false,
            };
            let one = all.entry(name(track)).or_insert_with(new);
            one.points += points;
            if points > one.most {
                (one.most, one.why, one.seed) = (points, why(), seed);
            }
        };
        let pool = &self.pool;
        let offered = if pool.signed {
            "YouTube 推荐"
        } else {
            "大家在听"
        };
        for (n, (seed, weight, own, tracks)) in pool.alike.iter().enumerate() {
            let count = tracks.len().max(1) as f64;
            for (place, track) in tracks.iter().enumerate() {
                let near = 1.0 - 0.6 * place as f64 / count;
                let points = near * (0.4 + 0.4 * part(*weight));
                let why = || match own {
                    true => format!("和《{}》相似", short(&seed.title)),
                    false => offered.into(),
                };
                add(track, points, &why, Some(n));
            }
        }
        for track in &pool.home {
            add(track, 0.35, &|| offered.into(), None);
        }
        let likes = self.likes(&pool.liked, now);
        let mut musicians: HashMap<String, f64> = HashMap::new();
        for (track, weight) in &likes {
            *musicians.entry(musician(track)).or_default() += weight;
        }
        let liked: HashSet<String> = pool.liked.iter().map(name).collect();
        // What is known is not offered as something new, and only comes again when it was missed for a while.
        for one in all.values_mut() {
            one.points += 0.3 * part(musicians.get(&musician(&one.track)).copied().unwrap_or(0.0));
        }
        let heard = |t: &Track| self.song(t).is_some() || liked.contains(&name(t));
        all.retain(|_, one| !heard(&one.track));
        for (track, weight) in likes {
            let song = self.song(&track);
            let rested = song.is_none_or(|s| now.saturating_sub(s.last) >= RESTED);
            if !rested || (weight < LOVED && !liked.contains(&name(&track))) {
                continue;
            }
            let why = match song.map_or(0, |s| s.heard) {
                0 => "你在 YouTube 赞过".into(),
                1 => "你听过".into(),
                heard => format!("你听过 {heard} 次"),
            };
            let one = One {
                points: 0.35 + 0.4 * part(weight),
                track,
                why,
                most: 0.0,
                seed: None,
                known: true,
            };
            all.insert(name(&one.track), one);
        }
        all.retain(|name, one| !shown.contains(name) && !self.unwanted(&one.track, now));
        // In an order of their own, so that only chance is what makes two lists differ.
        let mut all: Vec<One> = all.into_values().collect();
        all.sort_by(|a, b| a.track.id.cmp(&b.track.id));
        let weigh = |one: One| {
            let weight = (one.points / CHANCE).exp();
            (one, weight)
        };
        let drawn = draw(all.into_iter().map(weigh).collect(), usize::MAX, chance);
        let (mut by, mut like, mut known) = (HashMap::new(), HashMap::new(), 0);
        let mut picks = Vec::new();
        // Like a song that has given its share already. They are better than a short list.
        let mut more = Vec::new();
        let pick = |one: One| Pick {
            track: one.track,
            why: one.why,
        };
        for one in drawn {
            let of_one = by.entry(musician(&one.track)).or_insert(0);
            let full = one
                .seed
                .is_some_and(|s| like.get(&s) == Some(&LIKE_ONE_SONG));
            if *of_one == OF_ONE_MUSICIAN || (one.known && known == KNOWN) {
                continue;
            }
            *of_one += 1;
            if full {
                more.push(pick(one));
                continue;
            }
            known += usize::from(one.known);
            if let Some(seed) = one.seed {
                *like.entry(seed).or_insert(0) += 1;
            }
            picks.push(pick(one));
            if picks.len() == LIST {
                break;
            }
        }
        let room = LIST - picks.len();
        picks.extend(more.into_iter().take(room));
        picks
    }
}

/// A list that was drawn, by its number.
struct Drawn {
    number: u64,
    when: u64,
    picks: Vec<Pick>,
}

/// It, with its file. The songs are told by the thread that plays, and lists are asked for by others.
pub struct Guess {
    file: PathBuf,
    taste: Mutex<Taste>,
    /// Held while the site is asked, so that two do not ask the same. Never taken by the thread that plays.
    asks: Mutex<()>,
    lists: Mutex<Vec<Drawn>>,
    /// Counts who signs in and out: what comes late is of somebody else.
    persons: Mutex<u64>,
}

impl Guess {
    pub fn new(file: PathBuf) -> Guess {
        let open = std::fs::read(&file).ok().and_then(|all| win::unseal(&all));
        let taste = open.and_then(|open| serde_json::from_slice(&open).ok());
        Guess {
            file,
            taste: Mutex::new(taste.unwrap_or_default()),
            asks: Mutex::default(),
            lists: Mutex::default(),
            persons: Mutex::default(),
        }
    }

    /// It is of use without the file too, until the plug-in ends.
    fn change(&self, how: impl FnOnce(&mut Taste)) {
        let mut taste = lock(&self.taste);
        how(&mut taste);
        let new = self.file.with_extension("new");
        let sealed = win::seal(&serde_json::to_vec(&*taste).unwrap_or_default());
        let written = sealed.is_some_and(|sealed| {
            std::fs::write(&new, sealed).is_ok() && std::fs::rename(&new, &self.file).is_ok()
        });
        if !written {
            let _ = std::fs::remove_file(&new);
        }
    }

    /// It was heard for long enough to say something.
    pub fn heard(&self, track: &Track) {
        self.change(|t| t.says(track, HEARD, seconds()).heard += 1);
    }

    /// The person went on to the next at once.
    pub fn skipped(&self, track: &Track) {
        self.change(|t| {
            t.says(track, SKIPPED, seconds());
        });
    }

    /// The person asked for this very song.
    pub fn chosen(&self, track: &Track) {
        self.change(|t| t.says(track, CHOSEN, seconds()).never = false);
    }

    pub fn never(&self, track: &Track) {
        self.change(|t| t.own(track, seconds()).never = true);
    }

    pub fn unwanted(&self, track: &Track) -> bool {
        lock(&self.taste).unwanted(track, seconds())
    }

    /// Somebody else is signed in, or nobody. What was heard here stays.
    pub fn other_person(&self) {
        *lock(&self.persons) += 1;
        lock(&self.lists).clear();
        self.change(|t| t.pool = Pool::default());
    }

    /// Nothing is known of the person any more. False when the file may still be there.
    pub fn forget(&self) -> bool {
        *lock(&self.persons) += 1;
        lock(&self.lists).clear();
        *lock(&self.taste) = Taste::default();
        let gone = [&self.file, &self.file.with_extension("new")].map(|file| {
            let gone = std::fs::remove_file(file);
            gone.is_ok() || !file.exists()
        });
        gone == [true, true]
    }

    /// The list with this number, which stays the same, or with none the one there is, until that is old.
    pub fn list(&self, number: u64, client: &Client) -> Result<Vec<Pick>, Wrong> {
        let _asks = lock(&self.asks);
        let now = seconds();
        let there = |d: &&Drawn| match number {
            0 => now.saturating_sub(d.when) < STAYS,
            number => d.number == number,
        };
        let shown = {
            let lists = lock(&self.lists);
            if let Some(drawn) = lists.iter().rev().find(there) {
                return Ok(drawn.picks.clone());
            }
            let all = lists.iter().flat_map(|d| &d.picks);
            all.map(|p| name(&p.track)).collect::<HashSet<String>>()
        };
        let person = *lock(&self.persons);
        let signed = client.is_signed_in();
        let (good, some) = {
            let taste = lock(&self.taste);
            let (pool, own) = (&taste.pool, taste.pool.signed == signed);
            let fresh = own && now.saturating_sub(pool.when) < FRESH;
            // It knew nothing of the person, and something is known by now.
            let blind = !pool.alike.iter().any(|a| a.2);
            let blind = blind && !taste.likes(&pool.liked, now).is_empty();
            let enough = taste.left(&shown) >= FEW;
            (fresh && enough && !blind, own && !pool.home.is_empty())
        };
        if !good {
            match self.ask(client, signed, now) {
                Ok(pool) => {
                    // Held, or it could be kept for whoever comes in between.
                    let persons = lock(&self.persons);
                    if *persons != person {
                        return Err(Wrong::Silent);
                    }
                    self.change(|t| t.pool = pool);
                }
                // An old one is better than none.
                Err(Wrong::Silent | Wrong::Busy) if some => {}
                Err(wrong) => return Err(wrong),
            }
        }
        let mut chance = || (random() >> 75) as f64 / (1u64 << 53) as f64;
        let mut picks = lock(&self.taste).list(&shown, now, &mut chance);
        if picks.len() < FEW {
            // All was shown. It begins anew.
            picks = lock(&self.taste).list(&HashSet::new(), now, &mut chance);
        }
        if picks.is_empty() {
            return Err(Wrong::Silent);
        }
        let mut lists = lock(&self.lists);
        if *lock(&self.persons) != person {
            return Err(Wrong::Silent);
        }
        if lists.len() == LISTS {
            lists.remove(0);
        }
        lists.push(Drawn {
            number,
            when: now,
            picks: picks.clone(),
        });
        Ok(picks)
    }

    /// One question after the other: YouTube does not like many at once.
    fn ask(&self, client: &Client, signed: bool, now: u64) -> Result<Pool, Wrong> {
        let home = client.home()?;
        // Without them it goes by what was heard here.
        let liked = match signed {
            true => match client.liked() {
                Err(Wrong::Silent) => vec![],
                liked => liked?,
            },
            false => vec![],
        };
        let mut chance = || (random() >> 75) as f64 / (1u64 << 53) as f64;
        let seeds = lock(&self.taste).seeds(&liked, now, &mut chance);
        let mut seeds: Vec<_> = seeds.into_iter().map(|(t, w)| (t, w, true)).collect();
        if seeds.is_empty() {
            let any = home.iter().map(|t| ((t.clone(), 0.0, false), 1.0));
            seeds = draw(any.collect(), GUESSES, &mut chance);
        }
        let mut alike = Vec::new();
        for (seed, weight, own) in seeds {
            match client.similar(&seed.id) {
                Ok(tracks) => alike.push((seed, weight, own, tracks)),
                Err(Wrong::Silent) => {}
                // What there is already is of use.
                Err(Wrong::Busy) => break,
                Err(wrong) => return Err(wrong),
            }
        }
        Ok(Pool {
            when: now,
            signed,
            home,
            liked,
            alike,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::api::tests::line;
    use super::super::api::{Ask, Fetch};
    use super::*;
    use crate::tests::Folder;
    use serde_json::{json, Value};
    use std::sync::Arc;

    const NOW: u64 = 2_000_000_000;

    fn track(id: &str, by: &str) -> Track {
        Track {
            id: id.into(),
            title: id.into(),
            artist: by.into(),
            ..Track::default()
        }
    }

    /// The same numbers each time, all over from nothing to one.
    fn dice() -> impl FnMut() -> f64 {
        let mut at = 0.0;
        move || {
            at = (at + 0.618_033_988_75) % 1.0;
            at
        }
    }

    fn many(of: &str, count: usize) -> Vec<Track> {
        let one = |n| track(&format!("{of}{n}"), &format!("by {of}{n}"));
        (0..count).map(one).collect()
    }

    #[test]
    fn a_reason_names_the_song_without_what_is_in_brackets() {
        assert_eq!(short("癡情玫瑰花（合作音乐人：洪春風）"), "癡情玫瑰花");
        assert_eq!(short("Runaway (Live) [HD]"), "Runaway");
        assert_eq!(short("（无题）"), "（无题）");
    }

    #[test]
    fn what_was_heard_long_ago_says_less() {
        let mut taste = Taste::default();
        let song = track("a", "x");
        taste.says(&song, HEARD, NOW);
        let at = |days: u64| taste.song(&song).unwrap().weight(NOW + days * DAY);
        assert!((at(0) - 1.0).abs() < 1e-9 && (at(90) - 0.5).abs() < 1e-9);
        assert!((at(180) - 0.25).abs() < 1e-9);
    }

    #[test]
    fn a_song_passed_over_twice_is_not_offered_until_later() {
        let mut taste = Taste::default();
        let song = track("a", "x");
        taste.says(&song, SKIPPED, NOW);
        assert!(!taste.unwanted(&song, NOW));
        taste.says(&song, SKIPPED, NOW);
        // The same song has another number elsewhere.
        let same = Track {
            id: "b".into(),
            title: " A ".into(),
            ..track("a", "X、Y")
        };
        assert!(taste.unwanted(&song, NOW) && taste.unwanted(&same, NOW));
        assert!(!taste.unwanted(&song, NOW + 90 * DAY));
        taste.own(&song, NOW).never = true;
        assert!(taste.unwanted(&song, NOW + 900 * DAY));
    }

    #[test]
    fn what_says_least_makes_room() {
        let mut taste = Taste::default();
        for (n, song) in many("a", MOST).iter().enumerate() {
            taste.says(song, if n == 7 { 0.1 } else { 1.0 }, NOW);
        }
        taste.own(&track("a7", "by a7"), NOW).never = true;
        taste.says(&track("a8", "by a8"), -0.9, NOW);
        taste.says(&track("new", "x"), 1.0, NOW);
        assert_eq!(taste.songs.len(), MOST);
        assert!(taste.song(&track("a8", "by a8")).is_none());
        assert!(taste.song(&track("a7", "by a7")).is_some());
    }

    #[test]
    fn seeds_are_what_is_liked_of_a_musician_each() {
        let mut taste = Taste::default();
        for id in ["a", "b", "c"] {
            taste.says(&track(id, "one"), 5.0, NOW);
        }
        taste.says(&track("bad", "two"), SKIPPED, NOW);
        let liked = [track("l", "three"), track("bad", "two")];
        let seeds = taste.seeds(&liked, NOW, &mut dice());
        let mut by: Vec<_> = seeds.iter().map(|s| s.0.artist.as_str()).collect();
        by.sort_unstable();
        assert_eq!(by, ["one", "three"]);
    }

    #[test]
    fn a_list_is_mixed_and_says_why() {
        let mut taste = Taste::default();
        let (old, new) = (track("old", "p"), track("new", "q"));
        for _ in 0..3 {
            taste.says(&old, HEARD, NOW - 10 * DAY).heard += 1;
            taste.says(&new, HEARD, NOW).heard += 1;
        }
        let mut like = many("l", 40);
        like.insert(0, old.clone());
        like.push(new.clone());
        like.extend((0..5).map(|n| track(&format!("m{n}"), "same")));
        taste.pool = Pool {
            when: NOW,
            home: many("h", 40),
            alike: vec![(old, 3.0, true, like)],
            ..Pool::default()
        };
        let list = taste.list(&HashSet::new(), NOW, &mut dice());
        assert_eq!(list.len(), LIST);
        let why = |id: &str| list.iter().find(|p| p.track.id == id).map(|p| &*p.why);
        assert_eq!(why("new"), None, "it was heard just now");
        assert!(why("old").is_none_or(|w| w == "你听过 3 次"));
        let like = list.iter().filter(|p| p.why == "和《old》相似").count();
        assert!((1..=LIKE_ONE_SONG).contains(&like), "{like}");
        assert!(list.iter().any(|p| p.why == "大家在听"));
        let same = list.iter().filter(|p| p.track.artist == "same").count();
        assert!(same <= OF_ONE_MUSICIAN);
        // None of them comes again as long as there are others.
        let shown = list.iter().map(|p| name(&p.track)).collect();
        let next = taste.list(&shown, NOW, &mut dice());
        assert!(!next.is_empty() && next.iter().all(|p| !shown.contains(&name(&p.track))));
    }

    /// Songs like any other, on the first page, and among those that are liked.
    fn site(ask: &Ask) -> Option<(u32, Vec<u8>)> {
        let body: Value = serde_json::from_slice(ask.body.as_ref()?).ok()?;
        let songs = |of: &str, count: usize| -> Vec<Value> {
            let one = |n| {
                let id = format!("{of:_<9}{n:02}");
                line(&id, &format!("{of}{n}"), &[(&id, "")], "3:00")
            };
            (0..count).map(one).collect()
        };
        let answer = match (body["browseId"].as_str(), body["videoId"].as_str()) {
            (Some("FEmusic_home"), _) => json!(songs("home", 20)),
            (Some("VLLM"), _) => json!({"musicPlaylistShelfRenderer": songs("liked", 5)}),
            (_, Some(id)) => json!(songs(&format!("x{}", &id[9..]), 30)),
            _ => return None,
        };
        Some((200, answer.to_string().into_bytes()))
    }

    fn counted() -> (Client, Arc<Mutex<Vec<String>>>) {
        let asked: Arc<Mutex<Vec<String>>> = Arc::default();
        let own = asked.clone();
        let fetch: Fetch = Arc::new(move |ask| {
            let body: Value = serde_json::from_slice(ask.body.as_ref()?).ok()?;
            let what = body["browseId"].as_str().or(body["videoId"].as_str())?;
            lock(&own).push(what.into());
            site(ask)
        });
        (Client::new(fetch, None), asked)
    }

    #[test]
    fn who_heard_nothing_yet_gets_what_everybody_hears() {
        let folder = Folder::new();
        let guess = Guess::new(folder.0.join("taste.bin"));
        let (client, asked) = counted();
        let first = guess.list(0, &client).unwrap();
        assert!(first.iter().all(|p| p.why == "大家在听"));
        assert_eq!(first.len(), LIST);
        assert_eq!(lock(&asked).len(), 1 + GUESSES);
        // It stays, also by another way, and one more is drawn without asking again.
        assert_eq!(guess.list(0, &client).unwrap(), first);
        let next = guess.list(5, &client).unwrap();
        assert!(next.iter().all(|p| !first.contains(p)));
        assert_eq!(guess.list(5, &client).unwrap(), next);
        assert_eq!(guess.list(0, &client).unwrap(), next, "the last one is it");
        assert_eq!(lock(&asked).len(), 1 + GUESSES);
    }

    #[test]
    fn what_was_heard_is_remembered_until_it_is_forgotten() {
        let folder = Folder::new();
        let file = folder.0.join("taste.bin");
        let song = Track {
            id: "aaaaaaaaaaa".into(),
            ..track("月光", "林夜")
        };
        Guess::new(file.clone()).heard(&song);
        // Whoever finds the file does not learn it.
        let sealed = std::fs::read(&file).unwrap();
        assert!(!sealed.windows(11).any(|w| w == b"aaaaaaaaaaa"));
        let guess = Guess::new(file.clone());
        let (client, asked) = counted();
        let list = guess.list(0, &client).unwrap();
        assert_eq!(*lock(&asked), ["FEmusic_home", "aaaaaaaaaaa"]);
        assert!(list.iter().any(|p| p.why == "和《月光》相似"));
        guess.never(&list[0].track);
        assert!(guess.unwanted(&list[0].track));
        assert!(guess.forget() && !file.exists());
        assert!(!guess.unwanted(&list[0].track));
        let list = guess.list(0, &client).unwrap();
        assert!(list.iter().all(|p| p.why == "大家在听"));
    }

    #[test]
    fn what_one_person_likes_is_not_told_to_the_next() {
        let folder = Folder::new();
        let guess = Guess::new(folder.0.join("taste.bin"));
        let account = super::super::Account(vec![("SAPISID".into(), "x".into())]);
        let client = Client::new(Arc::new(site), Some(account));
        let list = guess.list(0, &client).unwrap();
        assert!(list.iter().any(|p| p.why.starts_with("和《liked")));
        // Whether one that is liked is in a list is chance, unless there is nothing else left.
        let rest = {
            let taste = lock(&guess.taste);
            let others = taste.pool.alike.iter().flat_map(|a| &a.3);
            let others = others.chain(&taste.pool.home).map(name).collect();
            taste.list(&others, seconds(), &mut dice())
        };
        assert_eq!(rest.len(), 5);
        assert!(rest.iter().all(|p| p.why == "你在 YouTube 赞过"));
        client.sign(None);
        guess.other_person();
        let list = guess.list(0, &client).unwrap();
        assert!(list.iter().all(|p| p.why == "大家在听"));
    }

    #[test]
    fn without_an_answer_there_is_none_and_an_old_one_is_better() {
        let folder = Folder::new();
        let guess = Guess::new(folder.0.join("taste.bin"));
        let silent = Client::new(Arc::new(|_| None), None);
        assert_eq!(guess.list(0, &silent), Err(Wrong::Silent));
        let (client, _) = counted();
        guess.list(0, &client).unwrap();
        guess.change(|t| t.pool.when = 0);
        assert!(guess.list(9, &silent).is_ok());
    }
}
