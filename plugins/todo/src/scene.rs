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
