//! The strip: one line of a background plug-in's over the input window, for something that goes on beside what the person
//! types, such as the music that plays. The plug-in says what is on it ([`crate::protocol::FromPlugin::Strip`]), the host
//! draws it, and tells what was pressed ([`Act`], in [`crate::process::ToProcess::Strip`]). `docs/08-plugins/panel.md`,
//! section 5, says where it stands.

use serde::{Deserialize, Serialize};

use crate::ui::is_id;

use crate::blocks::{Click, Kind, Layout, Node, Stack, Style};
pub use crate::blocks::{Icon, Line, Progress, MAX_LENGTH, MAX_LINES, MAX_PICTURE, MAX_TEXT, STEPS};
/// Characters of a note, a label, a unit.
pub const MAX_LABEL: usize = 32;
pub const MAX_BUTTONS: usize = 5;
pub const MAX_ITEMS: usize = 64;
pub const MAX_ITEM_BUTTONS: usize = 2;
/// What stands on the strip. A press on the picture or the title opens the plug-in.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Strip {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<Box<Layout>>,
    /// How many bytes of the payload are its picture: all of them, or 0 for none.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub picture: u32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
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
    /// `choice` and `buttons` are there only while the pointer is on the strip, with the amount of the one item that holds.
    /// Until then the line that is due stands in their place, the next one under it; it slides to the second line as the
    /// pointer comes. An older host shows the buttons always.
    #[serde(default, skip_serializing_if = "is_no")]
    pub quiet: bool,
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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemButton {
    pub id: String,
    pub label: String,
}

/// What the person did on the strip.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "act", rename_all = "snake_case")]
pub enum Act {
    Pressed {
        button: String,
    },
    /// The progress is to go on from here, in milliseconds.
    Sought {
        at: u32,
    },
    ItemPressed {
        item: String,
        button: String,
    },
    /// The amount of an item, of [`STEPS`]; told while it is dragged too, with `done` as it is let go.
    ItemSet {
        item: String,
        value: u16,
        done: bool,
    },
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
    pub fn height(&self) -> u32 {
        self.layout.as_ref().map_or(72, |tree| tree.height.clamp(40, 128) as u32)
    }
    pub fn clock(&self) -> Option<Progress> {
        self.layout.as_ref().map_or(self.progress, |tree| tree.progress)
    }

    /// Adapt the original fields at the boundary. Only the old capsule opens another window.
    pub fn blocks(&self) -> std::borrow::Cow<'_, Layout> {
        if let Some(tree) = &self.layout {
            return std::borrow::Cow::Borrowed(tree);
        }
        let cover = Node::new(Kind::Image { index: 0 }).fixed(52).high(52).click(Click::Open);
        let mut title = vec![Node::text(&self.title, Style::Heading)];
        let detail = Node::text(&self.detail, Style::Detail);
        if self.quiet {
            title.push(Node::hover(Node::default(), detail));
        } else if !self.detail.is_empty() {
            title.push(detail);
        }
        let mut second = vec![];
        if !self.note.is_empty() {
            second.push(Node::text(&self.note, Style::Badge));
        }
        if self.quiet {
            // At rest the place is all that stands beside `detail`, a line lower.
            let place = self.choice.as_ref().map_or("", |c| &c.label);
            let rest = [self.detail.as_str(), place].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
            let rest: String = rest.chars().take(MAX_TEXT).collect();
            second.push(Node::hover(Node::text(rest, Style::Secondary).fill(), Node::new(Kind::Cue { rest: false }).fill()));
        } else {
            second.push(Node::new(Kind::Lines { three: false, fallback: Box::new(Node::text(&self.text, Style::Body)) }).fill());
        }
        let title = Node::new(Kind::Row(Stack { children: title, gap: 7, justify: crate::blocks::Align::Start, ..Stack::default() }));
        let meta = Node::column(2, vec![title.high(18), Node::row(6, second).high(18)]).fill().click(Click::Open);
        let capsule = self.choice.as_ref().map(|c| Node::new(Kind::Capsule { text: c.label.clone() }).click(Click::List));
        let icon = |icon, strong, disabled| Node::new(Kind::Icon { icon, mask: None, strong, disabled }).fixed(if strong { 32 } else { 28 });
        let buttons = self.buttons.iter().map(|b| icon(b.icon, b.strong, !b.enabled).click(Click::Press(b.id.clone())));
        let controls = if self.quiet {
            let mut held = self.choice.iter().flat_map(|c| &c.items).filter(|i| i.on);
            // Of several each has its own in the list.
            let amount = held.next().filter(|_| held.next().is_none()).and_then(|i| Some((i.id.clone(), i.amount.as_ref()?.value)));
            let slider = amount.map(|(id, value)| {
                let slider = Node::new(Kind::Slider { id, value, muted: false, neutral: true, wheel: STEPS / 50 }).fixed(74);
                Node::row(5, vec![Node::new(Kind::Icon { icon: Icon::Volume, mask: None, strong: false, disabled: false }).fixed(20), slider])
            });
            let over = Node::row(10, [Node::row(5, buttons.collect())].into_iter().chain(slider).chain(capsule).collect());
            Node::hover(Node::new(Kind::Cue { rest: true }), over)
        } else {
            Node::row(5, capsule.into_iter().chain(buttons).chain([icon(Icon::Expand, false, false).click(Click::Open)]).collect())
        };
        let mut body = vec![Node::row(10, vec![meta, controls]).high(38)];
        if self.progress.is_some_and(|p| p.of > 0) {
            body.push(Node::new(Kind::Progress { times: true, remaining: false }).high(11));
        }
        let root = Node::new(Kind::Row(Stack {
            children: vec![cover, Node::column(3, body).high(52).fill()],
            gap: 12,
            pad: [0, 12, 0, 10],
            ..Stack::default()
        }));
        std::borrow::Cow::Owned(Layout {
            root,
            height: 72,
            progress: self.progress,
            lines: self.lines.clone(),
            images: vec![self.picture],
            edge: false,
        })
    }

    /// Within the limits, every id good and its own among its like, and the picture as long as the payload.
    pub fn fits(&self, payload_len: usize) -> bool {
        if let Some(tree) = &self.layout {
            return tree.fits(payload_len)
                && self.picture as usize == payload_len
                && self.title.is_empty()
                && self.detail.is_empty()
                && self.note.is_empty()
                && self.text.is_empty()
                && self.lines.is_empty()
                && self.buttons.is_empty()
                && self.choice.is_none()
                && !self.quiet
                && self.progress.is_none();
        }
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
        if let Some(tree) = &self.layout {
            return match act {
                Act::Pressed { button } => tree.offers_press(button),
                Act::Sought { at } => tree.progress.is_some_and(|p| p.seeks && *at <= p.of),
                Act::ItemSet { item, value, .. } => *value <= STEPS && tree.has_slider(item),
                Act::ItemPressed { .. } => false,
            };
        }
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
            layout: None,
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
            quiet: false,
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
            |s| {
                s.choice.as_mut().unwrap().items =
                    (0..=MAX_ITEMS).map(|n| Item { id: n.to_string(), title: "a".into(), ..Item::default() }).collect()
            },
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
    fn a_quiet_strip_has_its_buttons_under_the_pointer_only() {
        let split = |s: &Strip| {
            let mut found = None;
            s.blocks().root.visit(&mut |n| {
                if let Kind::Hover { idle, over } = &n.kind {
                    found = Some((idle.clone(), over.clone()));
                }
            });
            found
        };
        assert!(split(&strip()).is_none());
        let quiet = Strip { quiet: true, ..strip() };
        assert!(quiet.fits(3) && quiet.blocks().fits(3));
        let (idle, over) = split(&quiet).unwrap();
        let clicks = |n: &Node| {
            let mut all = 0;
            n.visit(&mut |n| all += usize::from(n.click.is_some()));
            all
        };
        // Two buttons and the place. The picture opens the panel.
        assert_eq!((clicks(&idle), clicks(&over)), (0, 3));
        // Beside the title at rest, from the left as the line is that takes its place.
        let mut widths = vec![];
        quiet.blocks().root.visit(&mut |n| {
            if let Kind::Hover { idle, .. } = &n.kind {
                widths.extend(matches!(&idle.kind, Kind::Text { .. }).then_some(idle.width));
            }
        });
        assert_eq!(widths, [crate::blocks::Width::Fill]);
        // How loud it is, where one item alone holds.
        let slides = |on: &[bool]| {
            let item = |(n, on): (usize, &bool)| Item { id: format!("i{n}"), title: "a".into(), on: *on, amount: Some(Amount { value: 5, text: String::new() }), ..Item::default() };
            let items = on.iter().enumerate().map(item).collect();
            let s = Strip { choice: Some(Choice { label: "a".into(), title: String::new(), items }), ..quiet.clone() };
            let tree = s.blocks().into_owned();
            (0..on.len()).filter(|n| tree.has_slider(&format!("i{n}"))).collect::<Vec<_>>()
        };
        assert_eq!([slides(&[false, true]), slides(&[true, true]), slides(&[false, false])], [vec![1], vec![], vec![]]);
        let long = "长".repeat(MAX_TEXT);
        let choice = Some(Choice { label: long.clone(), ..quiet.choice.clone().unwrap() });
        let full = Strip { detail: long, choice, ..quiet.clone() };
        assert!(full.fits(3) && full.blocks().fits(3), "both as long as they may be");
        assert!(Strip { choice: None, ..quiet.clone() }.blocks().fits(3));
        // It is not sent when it is not so: an older host is told nothing new.
        let sent = |s: &Strip| serde_json::to_value(s).unwrap().get("quiet").cloned();
        assert_eq!((sent(&strip()), sent(&quiet)), (None, Some(true.into())));
        let layout = Some(Box::new(quiet.blocks().into_owned()));
        assert!(!Strip { layout, picture: 3, quiet: true, ..Strip::default() }.fits(3), "a layout says it itself");
    }

    #[test]
    fn what_a_later_host_knows_is_passed_over() {
        let s: Strip = serde_json::from_str(r#"{"title":"a","later":1,"buttons":[{"id":"b","icon":"rocket","label":"c"}]}"#).unwrap();
        assert_eq!((s.buttons[0].icon, s.buttons[0].enabled), (Icon::Dot, true));
        assert_eq!(serde_json::from_str::<Strip>(&serde_json::to_string(&strip()).unwrap()).unwrap(), strip());
        assert_eq!(serde_json::to_string(&Strip { title: "a".into(), ..Strip::default() }).unwrap(), r#"{"title":"a"}"#);
    }

    #[test]
    fn blocks_are_bounded_even_on_inactive_branches() {
        use crate::blocks::*;
        let check = |root| Strip { layout: Some(Box::new(Layout::new(96, root))), ..Strip::default() }.fits(0);
        let text = Node::text("fine", Style::Body);
        assert!(check(Node::row(0, vec![text.clone(); MAX_NODES - 1])));
        assert!(!check(Node::row(0, vec![text.clone(); MAX_NODES])));
        assert!(!check(Node::hover(text.clone(), Node::text("x".repeat(201), Style::Body))));
        let mut n = text;
        for _ in 1..MAX_DEPTH {
            n = Node::row(0, vec![n]);
        }
        assert!(check(n.clone()));
        assert!(!check(Node::row(0, vec![n])));
        let future: Strip = serde_json::from_str(r#"{"layout":{"height":200,"root":{"kind":"future","more":true}}}"#).unwrap();
        assert!(future.fits(0));
        assert_eq!(future.height(), 128);
        assert_eq!(Strip { layout: Some(Box::new(Layout::new(-1, Node::row(0, vec![])))), ..Strip::default() }.height(), 40);
    }

    #[test]
    fn old_fields_become_one_layout() {
        let old = strip();
        let tree = old.blocks();
        assert_eq!(tree.height, 72);
        assert_eq!(tree.progress, old.progress);
        assert_eq!(tree.lines, old.lines);
        assert!(tree.offers_press("play"));
        assert!(!tree.offers_press("next"));
        assert!(tree.fits(3));
        let bare = Strip { picture: 0, ..strip() };
        assert!(bare.fits(0) && bare.blocks().fits(0), "without a picture its box is blank");
    }
}
