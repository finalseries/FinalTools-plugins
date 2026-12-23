//! The small covers in lists. The host keeps 64 pictures of a panel, so the ones shown longest ago give way.

use ft_plugin_guest::core::protocol::PictureId;
use ft_plugin_guest::core::ui::Picture;

/// The large cover has the number 1.
const FIRST: u32 = 2;
const MOST: usize = 60;

#[derive(Default)]
pub struct Thumbs {
    places: Vec<Place>,
    /// Counts the lists, so that none gives way to another of the same list.
    list: u64,
    /// Counts what was asked for, from 1: the same cover may be asked for again while the first answer is on its way.
    asks: u64,
    waiting: usize,
}

struct Place {
    key: String,
    list: u64,
    /// 0 for one that nothing comes for.
    ask: u64,
    sent: bool,
}

impl Place {
    /// The next list with its cover asks again.
    fn clear(&mut self) {
        (self.key, self.list, self.ask) = (String::new(), 0, 0);
    }
}

impl Thumbs {
    /// A list with these covers is to be shown: the ones that are not there yet, as far as there is room, and by which
    /// number to ask for each.
    pub fn want<'a>(&mut self, keys: impl Iterator<Item = &'a str>) -> Vec<(String, u64)> {
        self.list += 1;
        let mut missing: Vec<&str> = Vec::new();
        for key in keys {
            match self.places.iter_mut().find(|p| p.key == key) {
                Some(place) => place.list = self.list,
                None if missing.contains(&key) => {}
                None => missing.push(key),
            }
        }
        let mut asked = Vec::new();
        for key in missing {
            let place = Place {
                key: key.into(),
                list: self.list,
                ask: self.asks + 1,
                sent: false,
            };
            if self.places.len() < MOST {
                self.places.push(place);
            } else {
                let old = self.places.iter_mut().min_by_key(|p| p.list);
                let Some(old) = old.filter(|p| p.list < self.list) else {
                    break;
                };
                *old = place;
            }
            self.asks += 1;
            asked.push((key.to_string(), self.asks));
        }
        self.waiting += asked.len();
        asked
    }

    /// What was asked for by this number came, or there is none: its number, if it is still wanted; and whether it is time to show what came.
    pub fn came(&mut self, ask: u64, there: bool) -> (Option<PictureId>, bool) {
        self.waiting = self.waiting.saturating_sub(1);
        let mut places = self.places.iter();
        let place = places.position(|p| ask > 0 && p.ask == ask && !p.sent);
        let place = place.filter(|place| {
            let place = &mut self.places[*place];
            place.sent = there;
            if !there {
                place.clear();
            }
            there
        });
        // Not a new tree for each of them.
        let show = self.waiting.is_multiple_of(10);
        (place.map(|p| PictureId(FIRST + p as u32)), show)
    }

    /// Nothing that was asked for comes any more.
    pub fn lost(&mut self) {
        // The numbers of the others stay what they are.
        for place in self.places.iter_mut().filter(|p| !p.sent) {
            place.clear();
        }
        self.waiting = 0;
    }

    pub fn of(&self, key: Option<&String>) -> Option<Picture> {
        let place = self
            .places
            .iter()
            .position(|p| Some(&p.key) == key && p.sent)?;
        let picture = PictureId(FIRST + place as u32);
        Some(Picture::Sent { picture })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_is_asked_for_once_and_shown_when_it_is_there() {
        let mut thumbs = Thumbs::default();
        let asked = |key: &str, ask| (key.to_string(), ask);
        let two = [asked("a", 1), asked("b", 2)];
        assert_eq!(thumbs.want(["a", "b", "a"].into_iter()), two);
        assert_eq!(thumbs.want(["b", "c"].into_iter()), [asked("c", 3)]);
        let a = "a".to_string();
        assert_eq!(thumbs.of(Some(&a)), None);
        assert_eq!(thumbs.came(1, true), (Some(PictureId(2)), false));
        assert_eq!(thumbs.came(2, false), (None, false));
        assert_eq!(thumbs.came(9, true), (None, true));
        let picture = PictureId(2);
        assert_eq!(thumbs.of(Some(&a)), Some(Picture::Sent { picture }));
        assert_eq!(thumbs.of(None), None);
        // One that did not come is asked for again by the next list, and so are those that were on their way.
        assert_eq!(thumbs.want(["a", "b"].into_iter()), [asked("b", 4)]);
        thumbs.lost();
        assert_eq!(thumbs.want(["a", "b"].into_iter()), [asked("b", 5)]);
    }

    #[test]
    fn the_ones_of_older_lists_give_way() {
        let keys = |from: usize, to: usize| (from..to).map(|n| n.to_string()).collect::<Vec<_>>();
        let mut thumbs = Thumbs::default();
        let (first, second) = (keys(0, 100), keys(50, 70));
        assert_eq!(thumbs.want(first.iter().map(String::as_str)).len(), MOST);
        for ask in 1..=MOST as u64 {
            thumbs.came(ask, true);
        }
        // Ten of them are there, and ten take the place of the first ones.
        let asked = thumbs.want(second.iter().map(String::as_str));
        let asked: Vec<String> = asked.into_iter().map(|a| a.0).collect();
        assert_eq!(asked, keys(60, 70));
        assert_eq!(thumbs.of(Some(&first[0])), None);
        assert_eq!(thumbs.came(61, true).0, Some(PictureId(2)));
        assert!(thumbs.of(Some(&first[55])).is_some());
        assert_eq!(thumbs.places.len(), MOST);
    }

    #[test]
    fn an_answer_is_for_the_time_it_was_asked() {
        let mut thumbs = Thumbs::default();
        let others: Vec<String> = (0..MOST).map(|n| n.to_string()).collect();
        assert_eq!(thumbs.want(["a"].into_iter())[0].1, 1);
        thumbs.want(others.iter().map(String::as_str));
        // Gone before it came, and asked for again.
        let again = thumbs.want(["a"].into_iter())[0].1;
        assert_eq!(thumbs.came(1, false).0, None);
        assert!(thumbs.came(again, true).0.is_some());
    }
}
