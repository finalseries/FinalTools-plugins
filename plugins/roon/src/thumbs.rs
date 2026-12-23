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
    waiting: usize,
}

struct Place {
    key: String,
    list: u64,
    sent: bool,
}

impl Thumbs {
    /// A list with these covers is to be shown: the ones that are not there yet, as far as there is room.
    pub fn want<'a>(&mut self, keys: impl Iterator<Item = &'a str>) -> Vec<String> {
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
            asked.push(key.to_string());
        }
        self.waiting += asked.len();
        asked
    }

    /// A cover came, or there is none: its number, if it is still wanted; and whether it is time to show what came.
    pub fn came(&mut self, key: &str, there: bool) -> (Option<PictureId>, bool) {
        self.waiting = self.waiting.saturating_sub(1);
        let place = self.places.iter().position(|p| p.key == key && !p.sent);
        let place = place.filter(|place| {
            let place = &mut self.places[*place];
            place.sent = there;
            if !there {
                // The next list with it asks again.
                (place.key, place.list) = (String::new(), 0);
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
            (place.key, place.list) = (String::new(), 0);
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
        assert_eq!(thumbs.want(["a", "b", "a"].into_iter()), ["a", "b"]);
        assert_eq!(thumbs.want(["b", "c"].into_iter()), ["c"]);
        let a = "a".to_string();
        assert_eq!(thumbs.of(Some(&a)), None);
        assert_eq!(thumbs.came("a", true), (Some(PictureId(2)), false));
        assert_eq!(thumbs.came("b", false), (None, false));
        assert_eq!(thumbs.came("x", true), (None, true));
        let picture = PictureId(2);
        assert_eq!(thumbs.of(Some(&a)), Some(Picture::Sent { picture }));
        assert_eq!(thumbs.of(None), None);
        // One that did not come is asked for again by the next list, and so are those that were on their way.
        assert_eq!(thumbs.want(["a", "b"].into_iter()), ["b"]);
        thumbs.lost();
        assert_eq!(thumbs.want(["a", "b"].into_iter()), ["b"]);
    }

    #[test]
    fn the_ones_of_older_lists_give_way() {
        let keys = |from: usize, to: usize| (from..to).map(|n| n.to_string()).collect::<Vec<_>>();
        let mut thumbs = Thumbs::default();
        let (first, second) = (keys(0, 100), keys(50, 70));
        assert_eq!(thumbs.want(first.iter().map(String::as_str)).len(), MOST);
        for key in &first[..MOST] {
            thumbs.came(key, true);
        }
        // Ten of them are there, and ten take the place of the first ones.
        assert_eq!(thumbs.want(second.iter().map(String::as_str)), keys(60, 70));
        assert_eq!(thumbs.of(Some(&first[0])), None);
        assert_eq!(thumbs.came("60", true).0, Some(PictureId(2)));
        assert!(thumbs.of(Some(&first[55])).is_some());
        assert_eq!(thumbs.places.len(), MOST);
    }
}
