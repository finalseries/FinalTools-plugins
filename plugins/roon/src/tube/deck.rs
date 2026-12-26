//! What is played, one after the other, when no server keeps that: the songs, which of them it is at, and how it goes on.

use std::collections::HashSet;

use crate::random;
use crate::zones::Again;

/// Songs that were played and are kept to go back to.
const PLAYED: usize = 100;
/// Songs in all. Who adds more than that does not listen to them.
const MOST: usize = 1000;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Track {
    /// YouTube's, of eleven characters.
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    /// In seconds, where it was told.
    pub length: Option<f64>,
    /// See [`super::api::picture`].
    pub image: Option<String>,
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
        let at = (self.at + 1).min(self.items.len());
        // With no room left the oldest gives way.
        if self.items.len() >= MOST {
            self.items.pop();
        }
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
        match self.again {
            Again::LoopOne if !pressed => Some(self.at),
            _ if self.at + 1 < self.items.len() => Some(self.at + 1),
            Again::Loop | Again::LoopOne if !self.items.is_empty() => Some(0),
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
    fn it_goes_on_as_it_is_set() {
        let mut deck = Deck::default();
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
