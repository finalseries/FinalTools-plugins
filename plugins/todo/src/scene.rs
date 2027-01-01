//! What the process with the cards is told, and what it says back: one JSON object in a line.

use serde::{Deserialize, Serialize};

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
    pub id: String,
    pub title: String,
    /// When it is due: 今天 15:00.
    pub due: String,
    /// What 明天 makes of it: 明天 15:00.
    pub tomorrow: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Act {
    Done(String),
    /// Told again in ten minutes.
    Later(String),
    Tomorrow(String),
    /// Seen, and nothing else.
    Close(String),
    /// All there are, those that are not up too.
    CloseAll,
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
                    id: (*id).into(),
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
