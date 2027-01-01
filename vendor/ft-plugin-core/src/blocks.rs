//! A small flex tree. It describes content and local choices, never a window or a script.
use crate::moving::Moving;
use crate::ui::is_id;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub const MAX_NODES: usize = 1024;
pub const MAX_DEPTH: usize = 16;
pub const MAX_IMAGES: usize = 16;
pub const MAX_TEXT: usize = 200;
pub const MAX_LINES: usize = 1000;
/// The marks of all lines together ([`Line::sung`]).
pub const MAX_SUNG: usize = 20_000;
pub const MAX_LENGTH: u32 = 86_400_000;
pub const STEPS: u16 = 1000;
pub const MAX_PICTURE: usize = 1 << 20;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Layout {
    pub height: i32,
    pub root: Node,
    #[serde(default)]
    pub progress: Option<Progress>,
    #[serde(default)]
    pub lines: Vec<Line>,
    /// The lengths of consecutive pictures in the payload. The first supplies the tint.
    #[serde(default)]
    pub images: Vec<u32>,
    #[serde(default)]
    pub edge: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Node {
    #[serde(default)]
    pub width: Width,
    #[serde(default)]
    pub high: u16,
    #[serde(default)]
    pub click: Option<Click>,
    #[serde(flatten)]
    pub kind: Kind,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Width {
    #[default]
    Auto,
    Fill,
    Fixed(u16),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Align {
    Start,
    #[default]
    Center,
    End,
    Stretch,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Style {
    Title,
    Strong,
    #[default]
    Body,
    Secondary,
    Quiet,
    Small,
    Badge,
    #[serde(skip)]
    Heading,
    #[serde(skip)]
    Detail,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Click {
    Open,
    Press(String),
    Toggle(String),
    #[serde(skip)]
    List,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stack {
    pub children: Vec<Node>,
    pub gap: u16,
    /// Top, right, bottom, left.
    pub pad: [u16; 4],
    pub align: Align,
    pub justify: Align,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Kind {
    Row(Stack),
    Column(Stack),
    Scroll {
        id: String,
        children: Vec<Node>,
    },
    Divider {
        #[serde(default)]
        horizontal: bool,
    },
    Image {
        index: usize,
    },
    /// One of the pictures that moves, all of it in sight. A host from before it leaves it out, and says so in its `Hello`.
    Moving(Moving),
    Text {
        text: String,
        #[serde(default)]
        style: Style,
    },
    Icon {
        icon: Icon,
        #[serde(default)]
        mask: Option<usize>,
        #[serde(default)]
        strong: bool,
        #[serde(default)]
        disabled: bool,
    },
    Capsule {
        text: String,
    },
    Slider {
        id: String,
        value: u16,
        #[serde(default)]
        muted: bool,
        #[serde(default)]
        neutral: bool,
        #[serde(default)]
        wheel: u16,
    },
    Progress {
        #[serde(default)]
        remaining: bool,
        #[serde(default)]
        times: bool,
    },
    Lines {
        #[serde(default)]
        three: bool,
        #[serde(default)]
        fallback: Box<Node>,
    },
    /// Room for the line that is due, on the right at rest and on the left under the pointer. Only of a quiet strip.
    #[serde(skip)]
    Cue {
        rest: bool,
    },
    Hover {
        idle: Box<Node>,
        over: Box<Node>,
    },
    View {
        key: String,
        reset_ms: u16,
        closed: Box<Node>,
        open: Box<Node>,
    },
    #[default]
    #[serde(other)]
    Empty,
}

impl Node {
    pub fn new(kind: Kind) -> Self {
        Self { kind, ..Self::default() }
    }
    pub fn row(gap: u16, children: Vec<Node>) -> Self {
        Self::new(Kind::Row(Stack { gap, children, ..Stack::default() }))
    }
    pub fn column(gap: u16, children: Vec<Node>) -> Self {
        Self::new(Kind::Column(Stack { gap, children, align: Align::Stretch, ..Stack::default() }))
    }
    pub fn text(text: impl Into<String>, style: Style) -> Self {
        Self::new(Kind::Text { text: text.into(), style })
    }
    pub fn hover(idle: Node, over: Node) -> Self {
        Self::new(Kind::Hover { idle: Box::new(idle), over: Box::new(over) })
    }
    pub fn view(key: &str, reset_ms: u16, closed: Node, open: Node) -> Self {
        Self::new(Kind::View { key: key.into(), reset_ms, closed: Box::new(closed), open: Box::new(open) })
    }
    pub fn click(mut self, c: Click) -> Self {
        self.click = Some(c);
        self
    }
    pub fn fill(mut self) -> Self {
        self.width = Width::Fill;
        self
    }
    pub fn fixed(mut self, n: u16) -> Self {
        self.width = Width::Fixed(n);
        self
    }
    pub fn high(mut self, n: u16) -> Self {
        self.high = n;
        self
    }

    pub fn visit(&self, f: &mut impl FnMut(&Node)) {
        f(self);
        self.children().for_each(|n| n.visit(f));
    }
    fn children(&self) -> impl Iterator<Item = &Node> {
        let (many, a, b): (&[Node], Option<&Node>, Option<&Node>) = match &self.kind {
            Kind::Row(Stack { children, .. }) | Kind::Column(Stack { children, .. }) | Kind::Scroll { children, .. } => (children, None, None),
            Kind::Hover { idle, over } | Kind::View { closed: idle, open: over, .. } => (&[], Some(idle), Some(over)),
            Kind::Lines { fallback, .. } => (&[], Some(fallback), None),
            _ => (&[], None, None),
        };
        many.iter().chain(a).chain(b)
    }
}

fn says(s: &str) -> bool {
    s.chars().count() <= MAX_TEXT && !s.chars().any(char::is_control)
}

fn check<'a>(n: &'a Node, images: &[u32], depth: usize, count: &mut usize, ids: &mut HashSet<&'a str>) -> bool {
    *count += 1;
    if *count > MAX_NODES || depth > MAX_DEPTH || n.high > 128 || matches!(n.width, Width::Fixed(0 | 641..)) {
        return false;
    }
    if let Some(Click::Toggle(s) | Click::Press(s)) = &n.click {
        if !is_id(s) {
            return false;
        }
    }
    let ok = match &n.kind {
        Kind::Row(s) | Kind::Column(s) => s.gap <= 128 && s.pad.iter().all(|&x| x <= 128),
        Kind::Scroll { id, .. } => is_id(id) && ids.insert(id),
        Kind::Slider { id, value, wheel, .. } => is_id(id) && ids.insert(id) && *value <= STEPS && *wheel <= STEPS,
        Kind::Image { index } => *index < images.len(),
        Kind::Moving(m) => m.fits(images.len()),
        Kind::Icon { mask, .. } => mask.is_none_or(|i| i < images.len() && images[i] <= 65536),
        Kind::Capsule { text } | Kind::Text { text, .. } => says(text),
        Kind::View { key, .. } => is_id(key) && ids.insert(key),
        _ => true,
    };
    ok && n.children().all(|child| check(child, images, depth + 1, count, ids))
}

impl Layout {
    pub fn new(height: i32, root: Node) -> Self {
        Self { height, root, progress: None, lines: vec![], images: vec![], edge: false }
    }
    pub fn fits(&self, len: usize) -> bool {
        len <= MAX_PICTURE && self.images.len() <= MAX_IMAGES && self.images.iter().copied().map(u64::from).sum::<u64>() == len as u64 && self.fits_among(&self.images)
    }

    /// As [`Layout::fits`], where the pictures it shows are these of something it is a part of.
    pub(crate) fn fits_among(&self, images: &[u32]) -> bool {
        if !lines_fit(&self.lines)
            || self.lines.last().is_some_and(|l| l.at > MAX_LENGTH)
            || self.progress.is_some_and(|p| p.at > MAX_LENGTH || p.of > MAX_LENGTH)
        {
            return false;
        }
        let mut ids = HashSet::new();
        let mut count = 0;
        check(&self.root, images, 1, &mut count, &mut ids)
    }
    /// What of it moves.
    pub fn moving(&self) -> Vec<Moving> {
        let mut found = Vec::new();
        self.root.visit(&mut |n| if let Kind::Moving(m) = n.kind { found.push(m) });
        found
    }
    pub fn offers_press(&self, id: &str) -> bool {
        let mut found = false;
        self.root.visit(&mut |n| {
            found |= matches!(&n.click,Some(Click::Press(s)) if s==id) && !matches!(n.kind, Kind::Icon { disabled: true, .. } | Kind::Empty)
        });
        found
    }
    pub fn has_slider(&self, id: &str) -> bool {
        let mut found = false;
        self.root.visit(&mut |n| found |= matches!(&n.kind,Kind::Slider{id:s,..} if s==id));
        found
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    /// In milliseconds of the progress.
    pub at: u32,
    /// Nothing for a while without words: the fallback `text` stands there.
    pub text: String,
    /// How much of the text is sung by when, where that is known: milliseconds after `at`, and how many of its characters. It
    /// goes evenly from one mark to the next, so a word has one where it begins and one where it ends.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sung: Vec<(u32, u16)>,
    /// The same in the person's language, or nothing.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub under: String,
}

impl Line {
    fn fits(&self) -> bool {
        let long = self.text.chars().count();
        says(&self.text)
            && says(&self.under)
            && self.sung.is_sorted_by(|a, b| a.0 <= b.0 && a.1 <= b.1)
            && self.sung.last().is_none_or(|m| m.0 <= MAX_LENGTH && usize::from(m.1) <= long)
    }
}

/// Whether the lines, each of which fits, are not too much together.
pub(crate) fn lines_fit(lines: &[Line]) -> bool {
    lines.len() <= MAX_LINES
        && lines.is_sorted_by_key(|l| l.at)
        && lines.iter().map(|l| l.sung.len()).sum::<usize>() <= MAX_SUNG
        && lines.iter().all(Line::fits)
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
    /// The person may put it elsewhere (a seek).
    #[serde(default)]
    pub seeks: bool,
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
    Minus,
    Mute,
    Volume,
    Down,
    Expand,
    /// One of a later host.
    #[default]
    #[serde(other)]
    Dot,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sixty_four_rows_fit_with_two_actions_and_individual_sliders() {
        let rows = (0..64)
            .map(|i| {
                let text = Node::column(0, vec![Node::text(format!("Output {i}"), Style::Strong), Node::text("Current activity", Style::Body)]);
                let slider = Node::new(Kind::Slider { id: format!("amount-{i}"), value: 500, neutral: true, muted: false, wheel: 20 });
                let action = |kind: &str| Node::new(Kind::Capsule { text: kind.into() }).click(Click::Press(format!("{kind}-{i}")));
                Node::row(4, vec![text, slider, action("add"), action("remove")])
            })
            .collect();
        let mut tree = Layout::new(96, Node::new(Kind::Scroll { id: "rows".into(), children: rows }));
        assert!(tree.fits(0) && tree.has_slider("amount-63") && tree.offers_press("add-63"));
        assert!(!tree.has_slider("amount-64"));
        let json = serde_json::to_vec(&tree).unwrap();
        assert_eq!(tree, serde_json::from_slice(&json).unwrap());
        if let Kind::Scroll { children, .. } = &mut tree.root.kind {
            children.push(children[0].clone());
        }
        assert!(!tree.fits(0), "duplicate slider id");
    }

    #[test]
    fn a_line_tells_when_its_words_are_sung_and_what_they_mean() {
        let of = |sung: &[(u32, u16)]| Line { at: 5, text: "一二 三".into(), sung: sung.to_vec(), under: "one two".into() };
        for good in [&[][..], &[(0, 0), (300, 2), (300, 3), (900, 4)]] {
            assert!(lines_fit(&[of(good)]));
        }
        for bad in [&[(0, 5)][..], &[(300, 1), (200, 2)], &[(0, 2), (10, 1)], &[(MAX_LENGTH + 1, 1)]] {
            assert!(!lines_fit(&[of(bad)]), "{bad:?}");
        }
        assert!(!lines_fit(&[Line { under: "x".repeat(MAX_TEXT + 1), ..of(&[]) }]));
        assert!(!lines_fit(&vec![of(&[(0, 1); 201]); 100]), "20,100 marks");
        let line = of(&[(0, 0), (300, 4)]);
        let json = serde_json::to_string(&line).unwrap();
        assert_eq!(json, r#"{"at":5,"text":"一二 三","sung":[[0,0],[300,4]],"under":"one two"}"#);
        assert_eq!(serde_json::from_str::<Line>(&json).unwrap(), line);
        let plain = r#"{"at":5,"text":"一"}"#;
        assert_eq!(serde_json::to_string(&serde_json::from_str::<Line>(plain).unwrap()).unwrap(), plain);
    }

    #[test]
    fn pictures_are_bounded_and_references_checked() {
        let icon = Node::new(Kind::Icon { icon: Icon::Dot, mask: Some(1), strong: false, disabled: false });
        let mut tree = Layout::new(64, Node::row(0, vec![Node::new(Kind::Image { index: 0 }), icon]));
        tree.images = vec![12, 2];
        assert!(tree.fits(14));
        assert!(!tree.fits(12));
        tree.images = vec![0, 2];
        assert!(tree.fits(2), "one of no bytes leaves its box blank");
        tree.images = vec![12];
        assert!(!tree.fits(12));
        tree.images = vec![1, 65537];
        assert!(!tree.fits(65538));
        tree.images = vec![MAX_PICTURE as u32, 1];
        assert!(!tree.fits(MAX_PICTURE + 1));
        tree.images = vec![1; MAX_IMAGES + 1];
        assert!(!tree.fits(MAX_IMAGES + 1));
    }
}
