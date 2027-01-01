//! What is played, one after the other, when no server keeps that: the songs, which of them it is at, and how it goes on.

use std::collections::HashSet;

use lang::Lang;
use serde::{Deserialize, Serialize};

use crate::random;
use crate::zones::Again;

/// Songs that were played and are kept to go back to.
const PLAYED: usize = 100;
/// Songs in all. Who adds more than that does not listen to them.
const MOST: usize = 1000;

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Track {
    /// YouTube's, of eleven characters.
    pub id: String,
    pub title: String,
    pub artist: String,
    /// Whoever sings it first and the id of their page, where it was told.
    pub by: Option<(String, String)>,
    pub album: String,
    /// In seconds, where it was told.
    pub length: Option<f64>,
    /// See [`super::api::picture`].
    pub image: Option<String>,
    /// It has a picture that moves. Of a song without one YouTube shows the cover.
    pub film: bool,
}

impl Track {
    /// Its title, to be read. The site writes in it who else sings, in the language songs are asked for in.
    pub fn title(&self) -> String {
        match lang::current() {
            Lang::Zh => self.title.clone(),
            Lang::En => in_english(&self.title),
        }
    }

    /// Who sings it, to be read.
    pub fn artist(&self) -> String {
        let first = self.by.as_ref().map(|b| b.0.as_str());
        match lang::current() {
            Lang::Zh => self.artist.clone(),
            Lang::En => several(&self.artist, first),
        }
    }
}

// One language: what the site writes in Chinese.
/// `Closer（合作音乐人：Halsey）` as `Closer (feat. Halsey)`.
fn in_english(title: &str) -> String {
    let guests = title.split_once("（合作音乐人：").and_then(|(own, rest)| {
        // A name may have such marks in it.
        let mut open = 1;
        let end = rest.char_indices().find(|(_, c)| {
            open += match c {
                '（' => 1,
                '）' => -1,
                _ => 0,
            };
            open == 0
        });
        let (by, after) = rest.split_at(end?.0);
        Some((own, (by, after.strip_prefix('）')?)))
    });
    match guests {
        Some((own, (by, rest))) => format!("{own} (feat. {}){rest}", several(by, None)),
        None => title.into(),
    }
}

// One language: what the site writes between names in Chinese.
/// `A、B和C` as `A, B & C`. A name may have that word in it, so that it stands between two only right after `first`, who is the
/// first of them, or with Latin letters or digits on both sides. Where that does not tell, all of it stays as it is.
fn several(names: &str, first: Option<&str>) -> String {
    let first = first.filter(|f| !f.is_empty());
    let (before, rest) = match first.and_then(|f| Some((f, names.strip_prefix(f)?))) {
        Some((one, "")) => return one.into(),
        Some((one, rest)) => match (rest.strip_prefix('和'), rest.strip_prefix('、')) {
            // With nothing else between them there are two.
            (Some(other), _) if !other.is_empty() && !other.contains('、') => {
                return format!("{one} & {other}");
            }
            (_, Some(more)) => (format!("{one}, "), more),
            _ => (String::new(), names),
        },
        None => (String::new(), names),
    };
    // It stands before the last one only.
    let (others, last) = rest.rsplit_once('、').unwrap_or(("", rest));
    let latin = |c: Option<char>| {
        let is_latin = |c: char| c.is_ascii() || ('\u{c0}'..='\u{24f}').contains(&c);
        c.is_some_and(|c| c.is_alphanumeric() && is_latin(c))
    };
    let sides = |(at, word): (usize, &str)| (&last[..at], &last[at + word.len()..]);
    let all = last.match_indices('和').map(sides);
    let may_be = all.filter(|(one, other)| !one.is_empty() && !other.is_empty());
    let (sure, unsure): (Vec<_>, Vec<_>) = may_be
        .partition(|(one, other)| latin(one.chars().next_back()) && latin(other.chars().next()));
    let last = match (&sure[..], &unsure[..]) {
        ([], []) => last.to_string(),
        ([(one, other)], _) => format!("{one} & {other}"),
        _ => return names.into(),
    };
    let others = others.split_terminator('、').map(|one| format!("{one}, "));
    format!("{before}{}{last}", others.collect::<String>())
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// No other has it, also of the same song. They grow in the order the songs were added in.
    pub id: u64,
    pub track: Track,
}

#[derive(Default)]
pub struct Deck {
    items: Vec<Item>,
    at: usize,
    added: u64,
    pub again: Again,
    shuffle: bool,
}

impl Deck {
    fn item(&mut self, track: Track) -> Item {
        self.added += 1;
        let id = self.added;
        Item { id, track }
    }

    fn insert(&mut self, at: usize, tracks: Vec<Track>) {
        let room = MOST.saturating_sub(self.items.len());
        let new: Vec<Item> = tracks
            .into_iter()
            .take(room)
            .map(|t| self.item(t))
            .collect();
        self.items.splice(at..at, new);
    }

    pub fn current(&self) -> Option<&Item> {
        self.items.get(self.at)
    }

    /// The one it is at, and those after it.
    pub fn left(&self) -> &[Item] {
        self.items.get(self.at..).unwrap_or_default()
    }

    /// Whether this song is in it, played already or not.
    pub fn has(&self, id: &str) -> bool {
        self.items.iter().any(|i| i.track.id == id)
    }

    /// These from the first on, and nothing of what was there.
    pub fn play_all(&mut self, tracks: Vec<Track>, mixed: bool) {
        (self.items, self.at) = (Vec::new(), 0);
        self.insert(0, tracks);
        if mixed {
            // The first one too, which `set_shuffle` leaves where it is.
            mix(&mut self.items);
            self.shuffle = true;
        } else if self.shuffle {
            self.set_shuffle(true);
        }
    }

    /// This one now. What was to come comes after it.
    pub fn play_one(&mut self, track: Track) {
        // With no room left the oldest gives way, or the last when none was played yet.
        if self.items.len() >= MOST {
            if self.at > 0 {
                self.items.remove(0);
                self.at -= 1;
            } else {
                self.items.pop();
            }
        }
        let at = (self.at + 1).min(self.items.len());
        self.insert(at, vec![track]);
        self.at = at.min(self.items.len().saturating_sub(1));
        self.forget();
    }

    pub fn add_next(&mut self, tracks: Vec<Track>) {
        let at = (self.at + 1).min(self.items.len());
        self.insert(at, tracks);
    }

    pub fn add_last(&mut self, tracks: Vec<Track>) {
        self.insert(self.items.len(), tracks);
    }

    /// Only the songs that are not in it, each once.
    pub fn add_new(&mut self, mut tracks: Vec<Track>) {
        let mut seen = HashSet::new();
        tracks.retain(|t| !self.has(&t.id) && seen.insert(t.id.clone()));
        self.add_last(tracks);
    }

    /// Where it goes on by itself, or for the person who wants the next one.
    fn after(&self, pressed: bool) -> Option<usize> {
        self.current()?;
        match self.again {
            Again::LoopOne if !pressed => Some(self.at),
            _ if self.at + 1 < self.items.len() => Some(self.at + 1),
            Again::Loop | Again::LoopOne => Some(0),
            _ => None,
        }
    }

    pub fn has_next(&self) -> bool {
        self.after(true).is_some()
    }

    /// What will be wanted when this one is over.
    pub fn ahead(&self) -> Option<&Track> {
        self.after(false).map(|n| &self.items[n].track)
    }

    /// Goes on; false at the end.
    pub fn next(&mut self, pressed: bool) -> bool {
        let Some(at) = self.after(pressed) else {
            return false;
        };
        self.at = at;
        if self.again == Again::Disabled {
            self.forget();
        }
        true
    }

    pub fn previous(&mut self) -> bool {
        let may = self.at > 0;
        self.at -= usize::from(may);
        may
    }

    /// Goes to one of [`Self::left`].
    pub fn jump(&mut self, id: u64) -> bool {
        let at = self.left().iter().position(|i| i.id == id);
        self.at += at.unwrap_or(0);
        at.is_some()
    }

    pub fn shuffles(&self) -> bool {
        self.shuffle
    }

    /// What is to come in any order, or in the one it was added in.
    pub fn set_shuffle(&mut self, on: bool) {
        self.shuffle = on;
        let from = (self.at + 1).min(self.items.len());
        let next = &mut self.items[from..];
        match on {
            true => mix(next),
            false => next.sort_by_key(|i| i.id),
        }
    }

    fn forget(&mut self) {
        let old = self.at.saturating_sub(PLAYED);
        self.items.drain(..old);
        self.at -= old;
    }
}

/// Each order as likely as any other.
fn mix(items: &mut [Item]) {
    for n in (1..items.len()).rev() {
        items.swap(n, (random() % (n as u128 + 1)) as usize);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_site_writes_into_names_is_read_in_english() {
        let read = |title: &str, artist: &str, first: &str| {
            let track = Track {
                title: title.into(),
                artist: artist.into(),
                by: Some((first.into(), "UC1".into())),
                ..Track::default()
            };
            assert_eq!(
                (track.title(), track.artist()),
                (title.into(), artist.into())
            );
            lang::with(Lang::En, || (track.title(), track.artist()))
        };
        for (title, english) in [
            ("Closer（合作音乐人：Halsey）", "Closer (feat. Halsey)"),
            (
                "Alone - in Unity（合作音乐人：Hana Effron、MVX和Chiara Castelli） [Live]",
                "Alone - in Unity (feat. Hana Effron, MVX & Chiara Castelli) [Live]",
            ),
            (
                "Yaye（合作音乐人：Zlatan、Al Xapo）",
                "Yaye (feat. Zlatan, Al Xapo)",
            ),
            ("好心分手（合作音乐人：王力宏）", "好心分手 (feat. 王力宏)"),
            (
                "歌（合作音乐人：甲（乐队））[Live]",
                "歌 (feat. 甲（乐队）)[Live]",
            ),
            (
                "歌（合作音乐人：DJ和(DJ KAZU)）",
                "歌 (feat. DJ和(DJ KAZU))",
            ),
            ("歌（合作音乐人：甲（乐队）", "歌（合作音乐人：甲（乐队）"),
            ("和平（Live）", "和平（Live）"),
            ("半（合作音乐人：甲", "半（合作音乐人：甲"),
        ] {
            assert_eq!(read(title, "", "").0, english);
        }
        for (artist, first, english) in [
            (
                "Dan + Shay和Justin Bieber",
                "Dan + Shay",
                "Dan + Shay & Justin Bieber",
            ),
            ("陈默和林夜", "陈默", "陈默 & 林夜"),
            ("陈默和周和平", "陈默", "陈默 & 周和平"),
            ("Beyoncé、Zoë和Émile", "", "Beyoncé, Zoë & Émile"),
            ("周和平、MVX和Hosea", "周和平", "周和平, MVX & Hosea"),
            ("陈默、林夜", "陈默", "陈默, 林夜"),
            // Nothing tells where one ends here.
            ("陈默、周和平和Hosea", "陈默", "陈默、周和平和Hosea"),
            (
                "陈默、Hosea、林夜和周和平",
                "陈默",
                "陈默、Hosea、林夜和周和平",
            ),
            ("陈默、周和平", "陈默", "陈默、周和平"),
            ("陈默、DJ和平", "陈默", "陈默、DJ和平"),
            ("陈默、林夜和Hosea", "陈默", "陈默、林夜和Hosea"),
            // The word is part of the name.
            ("周和平", "周和平", "周和平"),
            ("和田", "和田", "和田"),
            ("DJ和", "DJ和", "DJ和"),
            ("DJ和和林夜", "DJ和", "DJ和 & 林夜"),
            ("DJ和、林夜和Hosea", "DJ和", "DJ和、林夜和Hosea"),
            ("周和平和林夜", "周和平", "周和平 & 林夜"),
            ("", "", ""),
        ] {
            assert_eq!(read("", artist, first).1, english);
        }
    }

    fn track(id: &str) -> Track {
        Track {
            id: id.into(),
            ..Track::default()
        }
    }

    fn tracks(ids: &str) -> Vec<Track> {
        ids.split(' ').map(track).collect()
    }

    fn left(deck: &Deck) -> String {
        let ids: Vec<&str> = deck.left().iter().map(|i| i.track.id.as_str()).collect();
        ids.join(" ")
    }

    #[test]
    fn a_song_is_played_before_what_was_to_come() {
        let mut deck = Deck::default();
        assert!(!deck.has_next() && !deck.next(true) && !deck.previous());
        deck.play_one(track("a"));
        assert_eq!(left(&deck), "a");
        deck.add_last(tracks("b c"));
        deck.add_next(tracks("x y"));
        assert_eq!(left(&deck), "a x y b c");
        deck.play_one(track("z"));
        assert_eq!(left(&deck), "z x y b c");
        assert!(deck.previous());
        assert_eq!(left(&deck), "a z x y b c");
        let y = deck.left()[3].id;
        assert!(deck.jump(y) && !deck.jump(999));
        assert_eq!(left(&deck), "y b c");
        // A list takes the place of it all.
        deck.play_all(tracks("1 2"), false);
        assert_eq!(left(&deck), "1 2");
        assert!(!deck.previous());
    }

    #[test]
    fn with_no_room_left_what_is_wanted_now_is_played_from_anywhere() {
        let all: Vec<Track> = (0..MOST).map(|n| track(&n.to_string())).collect();
        for at in [0, 1, MOST - 1] {
            let mut deck = Deck::default();
            deck.play_all(all.clone(), false);
            assert!(deck.jump(deck.items[at].id));
            let next = deck.left().get(1).map(|i| i.track.id.clone());
            deck.play_one(track("now"));
            assert_eq!(deck.current().unwrap().track.id, "now");
            assert_eq!(deck.left().get(1).map(|i| i.track.id.clone()), next);
            assert!(deck.previous() && deck.items.len() <= MOST);
            assert_eq!(deck.current().unwrap().track.id, at.to_string());
        }
    }

    #[test]
    fn it_goes_on_as_it_is_set() {
        let mut deck = Deck::default();
        for again in [Again::Disabled, Again::Loop, Again::LoopOne] {
            deck.again = again;
            assert!(deck.ahead().is_none() && !deck.has_next() && !deck.next(false));
        }
        deck.again = Again::Disabled;
        deck.play_all(tracks("a b"), false);
        assert!(deck.next(false) && !deck.has_next());
        assert_eq!(deck.ahead(), None);
        assert!(!deck.next(false));
        assert_eq!(left(&deck), "b", "it stays at the last");
        deck.again = Again::Loop;
        assert_eq!(deck.ahead().unwrap().id, "a");
        assert!(deck.next(false));
        assert_eq!(left(&deck), "a b");
        deck.again = Again::LoopOne;
        assert!(deck.next(false));
        assert_eq!(left(&deck), "a b");
        // Who presses wants another.
        assert!(deck.next(true));
        assert_eq!(left(&deck), "b");
    }

    #[test]
    fn shuffled_it_has_the_same_songs_and_finds_back() {
        let ids: Vec<String> = (0..50).map(|n| format!("{n:02}")).collect();
        let all = ids.join(" ");
        let mut deck = Deck::default();
        deck.play_all(tracks(&all), false);
        deck.set_shuffle(true);
        let mixed = left(&deck);
        assert!(mixed.starts_with("00 ") && mixed != all);
        let mut sorted: Vec<&str> = mixed.split(' ').collect();
        sorted.sort_unstable();
        assert_eq!(sorted.join(" "), all);
        deck.set_shuffle(false);
        assert_eq!(left(&deck), all);
        deck.play_all(tracks(&all), true);
        assert!(deck.shuffles() && left(&deck) != all);
    }

    #[test]
    fn what_is_like_it_is_added_once_and_the_old_is_forgotten() {
        let mut deck = Deck::default();
        deck.play_all(tracks("a b"), false);
        deck.add_new(tracks("b c c a d"));
        assert_eq!(left(&deck), "a b c d");
        for n in 0..300 {
            deck.add_last(vec![track(&n.to_string())]);
            deck.next(true);
        }
        assert_eq!(deck.at, PLAYED);
        deck.add_last((0..2 * MOST).map(|n| track(&n.to_string())).collect());
        assert_eq!(deck.items.len(), MOST);
        // There is always room for what is wanted now.
        deck.play_one(track("now"));
        assert_eq!(deck.current().unwrap().track.id, "now");
        assert!(deck.items.len() <= MOST);
    }
}
