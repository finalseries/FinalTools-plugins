//! The strip: one line of a background plug-in's over the input window, for something that goes on beside what the person
//! types, such as the music that plays. The plug-in says what is on it ([`crate::protocol::FromPlugin::Strip`]), the host
//! draws it, and tells what was pressed ([`Act`], in [`crate::process::ToProcess::Strip`]). `docs/08-plugins/panel.md`,
//! section 5, says where it stands.

use serde::{Deserialize, Serialize};

use crate::ui::is_id;

/// Bytes of its picture.
pub const MAX_PICTURE: usize = 1 << 20;
/// Characters of its title, of what stands beside that, of its second line and of one of [`Strip::lines`].
pub const MAX_TEXT: usize = 200;
/// Characters of a note, a label, a unit.
pub const MAX_LABEL: usize = 32;
pub const MAX_LINES: usize = 1_000;
pub const MAX_BUTTONS: usize = 5;
pub const MAX_ITEMS: usize = 64;
pub const MAX_ITEM_BUTTONS: usize = 2;
/// The longest [`Progress`], in milliseconds: a day.
pub const MAX_LENGTH: u32 = 86_400_000;

/// What stands on the strip. A press on the picture or the title opens the plug-in.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Strip {
    /// How many bytes of the payload are its picture: all of them, or 0 for none.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub picture: u32,
    pub title: String,
    /// Beside the title, and the first to be cut.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
    /// The second line, unless one of `lines` is due.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// What the second line says from a moment of `progress` on, in the order of the moments. The host changes them by its own
    /// clock, so nothing is sent for each.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<Line>,
    /// A word before the second line, such as 直播.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<Progress>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choice: Option<Choice>,
    /// In the order they stand.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub buttons: Vec<Button>,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

fn yes() -> bool {
    true
}

fn is_yes(b: &bool) -> bool {
    *b
}

fn is_no(b: &bool) -> bool {
    !*b
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    /// In milliseconds of the progress.
    pub at: u32,
    /// Nothing for a while without words: the strip's own `text` stands there.
    pub text: String,
}

/// How far something is, in milliseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    /// Now, as this is sent. The host counts on from there while `moves`.
    pub at: u32,
    /// The whole of it; 0 when it has no end.
    pub of: u32,
    #[serde(default)]
    pub moves: bool,
    /// The person may put it elsewhere ([`Act::Sought`]).
    #[serde(default)]
    pub seeks: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Button {
    pub id: String,
    pub icon: Icon,
    /// What it does, said while the pointer is on it.
    pub label: String,
    /// The one the strip is about.
    #[serde(default, skip_serializing_if = "is_no")]
    pub strong: bool,
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub enabled: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Icon {
    Play,
    Pause,
    Stop,
    Previous,
    Next,
    Close,
    Check,
    Add,
    /// One of a later host.
    #[default]
    #[serde(other)]
    Dot,
}

/// Where it goes on: a capsule with the one that holds, and under it, once pressed, a list of what else there is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub label: String,
    /// Over the list.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    pub items: Vec<Item>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
    /// It is the one, or one of those, that hold.
    #[serde(default, skip_serializing_if = "is_no")]
    pub on: bool,
    /// How loud, how bright, how fast.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amount: Option<Amount>,
    /// What can be done with it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub buttons: Vec<ItemButton>,
}

/// `value` in the 1000 steps from the least to the most there is, and what is said for it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Amount {
    pub value: u16,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
}

/// Steps of an [`Amount`].
pub const STEPS: u16 = 1_000;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemButton {
    pub id: String,
    pub label: String,
}

/// What the person did on the strip.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "act", rename_all = "snake_case")]
pub enum Act {
    Pressed { button: String },
    /// The progress is to go on from here, in milliseconds.
    Sought { at: u32 },
    ItemPressed { item: String, button: String },
    /// The amount of an item, of [`STEPS`]; told while it is dragged too, with `done` as it is let go.
    ItemSet { item: String, value: u16, done: bool },
}

impl Act {
    /// Whether `newer` makes this one needless, as long as nothing took it up.
    pub fn gives_way(&self, newer: &Act) -> bool {
        match (self, newer) {
            (Act::Sought { .. }, Act::Sought { .. }) => true,
            (Act::ItemSet { item, done: false, .. }, Act::ItemSet { item: of, .. }) => item == of,
            _ => false,
        }
    }
}

fn says(text: &str, max: usize) -> bool {
    text.chars().count() <= max && !text.chars().any(char::is_control)
}

fn named(text: &str, max: usize) -> bool {
    says(text, max) && !text.trim().is_empty()
}

fn distinct<'a>(ids: impl Iterator<Item = &'a str>) -> bool {
    let mut seen = std::collections::HashSet::new();
    ids.into_iter().all(|id| is_id(id) && seen.insert(id))
}

impl Strip {
    /// Within the limits, every id good and its own among its like, and the picture as long as the payload.
    pub fn fits(&self, payload_len: usize) -> bool {
        let items = self.choice.as_ref().map_or(&[][..], |c| &c.items);
        self.picture as usize == payload_len
            && payload_len <= MAX_PICTURE
            && named(&self.title, MAX_TEXT)
            && says(&self.detail, MAX_TEXT)
            && says(&self.text, MAX_TEXT)
            && says(&self.note, MAX_LABEL)
            && self.lines.len() <= MAX_LINES
            && self.lines.iter().all(|l| says(&l.text, MAX_TEXT))
            && self.lines.is_sorted_by_key(|l| l.at)
            && self.progress.is_none_or(|p| p.of <= MAX_LENGTH && p.at <= MAX_LENGTH)
            && self.buttons.len() <= MAX_BUTTONS
            && self.buttons.iter().all(|b| named(&b.label, MAX_LABEL))
            && distinct(self.buttons.iter().map(|b| b.id.as_str()))
            && self.choice.as_ref().is_none_or(|c| named(&c.label, MAX_TEXT) && says(&c.title, MAX_TEXT))
            && items.len() <= MAX_ITEMS
            && distinct(items.iter().map(|i| i.id.as_str()))
            && items.iter().all(Item::fits)
    }

    /// Whether this still offers what was done: it may have changed since it was drawn.
    pub fn offers(&self, act: &Act) -> bool {
        let item = |id: &str| self.choice.as_ref().and_then(|c| c.items.iter().find(|i| i.id == id));
        match act {
            Act::Pressed { button } => self.buttons.iter().any(|b| b.id == *button && b.enabled),
            Act::Sought { at } => self.progress.is_some_and(|p| p.seeks && *at <= p.of),
            Act::ItemPressed { item: id, button } => item(id).is_some_and(|i| i.buttons.iter().any(|b| b.id == *button)),
            Act::ItemSet { item: id, value, .. } => *value <= STEPS && item(id).is_some_and(|i| i.amount.is_some()),
        }
    }

    /// The second line at `at` of the progress, and which of the lines that is.
    pub fn line_at(&self, at: u32) -> (Option<usize>, &str) {
        let k = self.lines.partition_point(|l| l.at <= at).checked_sub(1);
        match k.map(|k| self.lines[k].text.as_str()) {
            Some(text) if !text.trim().is_empty() => (k, text),
            _ => (k, &self.text),
        }
    }
}

impl Item {
    fn fits(&self) -> bool {
        named(&self.title, MAX_TEXT)
            && says(&self.detail, MAX_TEXT)
            && self.amount.as_ref().is_none_or(|a| a.value <= STEPS && says(&a.text, MAX_LABEL))
            && self.buttons.len() <= MAX_ITEM_BUTTONS
            && self.buttons.iter().all(|b| named(&b.label, MAX_LABEL))
            && distinct(self.buttons.iter().map(|b| b.id.as_str()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strip() -> Strip {
        let button = |id: &str, icon| Button { id: id.into(), icon, label: "按".into(), strong: false, enabled: true };
        Strip {
            picture: 3,
            title: "琥珀色黄昏".into(),
            detail: "林予晴".into(),
            text: "专辑".into(),
            lines: vec![Line { at: 1_000, text: "一".into() }, Line { at: 2_000, text: String::new() }, Line { at: 3_000, text: "三".into() }],
            note: "暂停".into(),
            progress: Some(Progress { at: 0, of: 5_000, moves: true, seeks: true }),
            choice: Some(Choice {
                label: "客厅".into(),
                title: "音箱".into(),
                items: vec![Item {
                    id: "a".into(),
                    title: "客厅".into(),
                    on: true,
                    amount: Some(Amount { value: STEPS, text: "-20 dB".into() }),
                    buttons: vec![ItemButton { id: "go".into(), label: "转到这里".into() }],
                    ..Item::default()
                }],
            }),
            buttons: vec![button("back", Icon::Previous), button("play", Icon::Pause)],
        }
    }

    #[test]
    fn a_strip_keeps_its_limits() {
        assert!(strip().fits(3));
        assert!(Strip { title: "a".into(), ..Strip::default() }.fits(0));
        let bad: [fn(&mut Strip); 17] = [
            |s| s.title = " ".into(),
            |s| s.title = "x".repeat(MAX_TEXT + 1),
            |s| s.detail = "a\nb".into(),
            |s| s.text = "\u{7}".into(),
            |s| s.note = "x".repeat(MAX_LABEL + 1),
            |s| s.lines.swap(0, 2),
            |s| s.lines = vec![Line { at: 0, text: String::new() }; MAX_LINES + 1],
            |s| s.progress = Some(Progress { of: MAX_LENGTH + 1, ..Progress::default() }),
            |s| s.buttons[1].id = "back".into(),
            |s| s.buttons[1].id = "b ad".into(),
            |s| s.buttons[0].label.clear(),
            |s| s.buttons = (0..=MAX_BUTTONS).map(|n| Button { id: n.to_string(), ..s.buttons[0].clone() }).collect(),
            |s| s.choice.as_mut().unwrap().label.clear(),
            |s| s.choice.as_mut().unwrap().items = (0..=MAX_ITEMS).map(|n| Item { id: n.to_string(), title: "a".into(), ..Item::default() }).collect(),
            |s| s.choice.as_mut().unwrap().items.push(Item { id: "a".into(), title: "b".into(), ..Item::default() }),
            |s| s.choice.as_mut().unwrap().items[0].amount = Some(Amount { value: STEPS + 1, text: String::new() }),
            |s| s.choice.as_mut().unwrap().items[0].buttons = vec![ItemButton { id: "x".into(), label: "x".into() }; 2],
        ];
        for (n, spoil) in bad.into_iter().enumerate() {
            let mut s = strip();
            spoil(&mut s);
            assert!(!s.fits(3), "{n}");
        }
        for len in [0, 2, 4] {
            assert!(!strip().fits(len), "{len}");
        }
        assert!(!Strip { picture: MAX_PICTURE as u32 + 1, ..strip() }.fits(MAX_PICTURE + 1));
    }

    #[test]
    fn the_second_line_follows_the_progress() {
        let s = strip();
        let at = |ms| s.line_at(ms);
        assert_eq!((at(0), at(999)), ((None, "专辑"), (None, "专辑")));
        assert_eq!((at(1_000), at(1_999)), ((Some(0), "一"), (Some(0), "一")));
        assert_eq!((at(2_500), at(9_000)), ((Some(1), "专辑"), (Some(2), "三")));
    }

    #[test]
    fn only_what_stands_there_is_told() {
        let s = strip();
        let press = |b: &str| Act::Pressed { button: b.into() };
        let set = |item: &str, value| Act::ItemSet { item: item.into(), value, done: true };
        let go = |item: &str, button: &str| Act::ItemPressed { item: item.into(), button: button.into() };
        for ok in [press("play"), Act::Sought { at: 5_000 }, set("a", STEPS), go("a", "go")] {
            assert!(s.offers(&ok), "{ok:?}");
        }
        for no in [press("next"), Act::Sought { at: 5_001 }, set("a", STEPS + 1), set("b", 0), go("a", "no"), go("b", "go")] {
            assert!(!s.offers(&no), "{no:?}");
        }
        let mut off = strip();
        off.buttons[1].enabled = false;
        off.progress = Some(Progress { seeks: false, ..off.progress.unwrap() });
        assert!(!off.offers(&press("play")) && !off.offers(&Act::Sought { at: 0 }));
    }

    #[test]
    fn an_old_place_of_what_is_dragged_gives_way_to_a_newer_one() {
        let set = |item: &str, value, done| Act::ItemSet { item: item.into(), value, done };
        assert!(set("a", 1, false).gives_way(&set("a", 2, true)));
        assert!(!set("a", 1, false).gives_way(&set("b", 2, false)) && !set("a", 1, true).gives_way(&set("a", 2, false)));
        assert!(Act::Sought { at: 1 }.gives_way(&Act::Sought { at: 2 }));
        let press = Act::Pressed { button: "next".into() };
        assert!(!press.gives_way(&press), "two presses are two");
    }

    #[test]
    fn what_a_later_host_knows_is_passed_over() {
        let s: Strip = serde_json::from_str(r#"{"title":"a","later":1,"buttons":[{"id":"b","icon":"rocket","label":"c"}]}"#).unwrap();
        assert_eq!((s.buttons[0].icon, s.buttons[0].enabled), (Icon::Dot, true));
        assert_eq!(serde_json::from_str::<Strip>(&serde_json::to_string(&strip()).unwrap()).unwrap(), strip());
        assert_eq!(serde_json::to_string(&Strip { title: "a".into(), ..Strip::default() }).unwrap(), r#"{"title":"a"}"#);
    }
}
