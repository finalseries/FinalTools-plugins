//! What the process with the cards is told, and what it says back: one JSON object in a line.

use serde::{Deserialize, Serialize};

use crate::day::Moment;

/// Cards that are up at a time; of the others only how many there are.
pub const MOST: usize = 4;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scene {
    pub dark: bool,
    /// Whether one that is new is heard.
    pub sound: bool,
    pub cards: Vec<Card>,
    /// How many more there are.
    pub more: usize,
    /// When the newest of all came to be due; none without any.
    pub last: Option<Moment>,
}

impl Scene {
    /// Whether something came to be due since `before`. It may be behind the others; and one that only came up from there, as another
    /// was seen to, is no news.
    pub fn is_news(&self, before: &Scene) -> bool {
        let count = |s: &Scene| s.cards.len() + s.more;
        count(self) > count(before)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Card {
    pub of: Of,
    pub title: String,
    /// When it is due: 今天 15:00.
    pub due: String,
    /// What 明天 makes of it: 明天 15:00.
    pub tomorrow: String,
}

/// Which task, and when it came to be due: what is pressed on a card is about that, and not about another day it was given meanwhile.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Of {
    pub id: String,
    pub at: Moment,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Act {
    Done(Of),
    /// Told again in ten minutes.
    Later(Of),
    Tomorrow(Of),
    /// Seen, and nothing else.
    Close(Of),
    /// All that were due by then, those that are not up too.
    CloseAll(Moment),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_behind_the_others_is_news_and_one_coming_up_from_there_is_not() {
        let scene = |ids: &[&str], more| Scene {
            cards: ids
                .iter()
                .map(|id| Card {
                    of: Of {
                        id: (*id).into(),
                        at: Moment {
                            day: crate::day::Day(20_000),
                            minute: 900,
                        },
                    },
                    title: "做饭".into(),
                    due: "今天 15:00".into(),
                    tomorrow: "明天 15:00".into(),
                })
                .collect(),
            more,
            ..Scene::default()
        };
        let four = scene(&["a", "b", "c", "d"], 0);
        let five = scene(&["a", "b", "c", "d"], 1);
        assert!(five.is_news(&four));
        assert!(!scene(&["b", "c", "d", "e"], 0).is_news(&five));
        assert!(!five.is_news(&five));
        assert!(scene(&["a", "b"], 0).is_news(&scene(&["a"], 0)));
    }
}
