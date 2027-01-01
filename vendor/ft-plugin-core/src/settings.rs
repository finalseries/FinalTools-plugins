//! The page of a plug-in's own settings in 我的扩展 (`docs/08-plugins/native.md`, section 3): groups of ready-made rows, which
//! the host draws, moves between, and asks to be confirmed. The plug-in says what there is and what it is set to, and hears
//! what the person set ([`Value`]), once and final: no key on the way there, no menu that was open.
//!
//! The plug-in sends the whole page each time ([`crate::protocol::FromPlugin::Settings`]), and what stands in it is the truth:
//! the host shows a switch turned the moment it is, and the page that comes back says whether it is so.
//!
//! A row, a look or a place of a later host is read as [`Kind::Unknown`], [`Look::Nothing`] or [`Place::Plain`]: the page stays
//! whole. A plug-in asks before it relies on one (the SDK's `takes_…`).

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::blocks::{Layout, MAX_IMAGES};
use crate::moving::{Frames, Moving};
use crate::protocol::{Gauge, Glow, GlowLook, Level, Ring};
use crate::ui::is_id;

/// Pages below the first.
pub const MAX_PAGES: usize = 32;
/// Groups of one page.
pub const MAX_GROUPS: usize = 32;
/// Rows of all pages together.
pub const MAX_ROWS: usize = 500;
/// Options of one row.
pub const MAX_OPTIONS: usize = 64;
/// Options that are shown as segments, side by side.
pub const MAX_SEGMENTS: usize = 5;
/// Looks to choose from in one row.
pub const MAX_STYLES: usize = 16;
/// Characters of a title, an option or a value beside a row.
pub const MAX_LABEL: usize = 80;
/// Characters of a note, a detail or a question.
pub const MAX_NOTE: usize = 400;
/// Characters of a text the person types.
pub const MAX_TYPED: usize = 4_096;
/// Bytes of all pictures of a page together.
pub const MAX_PICTURES: usize = 4 << 20;

/// All of it: the first page, and those that a row of it or of another opens.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Page {
    #[serde(default)]
    pub groups: Vec<Group>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pages: Vec<Sub>,
    /// Why what the person did last did not come about. It stands under the group of that row until the next page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trouble: Option<Trouble>,
    /// The lengths of the pictures in the payload, one after the other.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<u32>,
    /// Those pictures, on the plug-in's side ([`Page::picture`]); the SDK makes the payload of them.
    #[serde(skip)]
    pub pictures: Vec<Vec<u8>>,
}

/// A page that [`Kind::Link`] opens.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Sub {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub groups: Vec<Group>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trouble {
    pub row: String,
    pub text: String,
}

/// Rows in one frame, with what they come to shown over them and a note under them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Group {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<Preview>,
    #[serde(default)]
    pub rows: Vec<Row>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Row {
    /// By which the plug-in hears of it; one row in all pages.
    pub id: String,
    pub title: String,
    /// Under the title, smaller.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
    /// The row stands there and cannot be used: what it depends on is off.
    #[serde(default, skip_serializing_if = "is_no")]
    pub off: bool,
    #[serde(flatten)]
    pub kind: Kind,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Kind {
    Switch {
        on: bool,
    },
    /// A few short options side by side.
    Segments {
        options: Vec<Choice>,
        chosen: String,
    },
    /// One of several: a menu behind the one that is chosen or, `listed`, each on a line of its own with a mark at that one.
    Choice {
        options: Vec<Choice>,
        chosen: String,
        #[serde(default, skip_serializing_if = "is_no")]
        listed: bool,
    },
    /// One of several looks, each drawn as it will be.
    Styles {
        options: Vec<Style>,
        chosen: String,
    },
    /// A line the person types. Told when they are done with it.
    Text {
        value: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        hint: String,
    },
    /// A key or a password. The plug-in is told it once and says from then on only that it has it; an empty one takes it away.
    Secret {
        filled: bool,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        hint: String,
    },
    /// Keys held together, as [`is_hotkey`] writes them; none when empty. The plug-in registers them itself, and says in
    /// [`Page::trouble`] when another program has them.
    Hotkey {
        value: String,
    },
    /// Something the person has done. Without a `label` the whole row is the button.
    Button {
        #[serde(default, skip_serializing_if = "String::is_empty")]
        label: String,
        /// It takes something away.
        #[serde(default, skip_serializing_if = "is_no")]
        danger: bool,
        /// It is being done.
        #[serde(default, skip_serializing_if = "is_no")]
        busy: bool,
        /// Asked first.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        confirm: Option<Confirm>,
    },
    /// Opens the page of this id.
    Link {
        page: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        value: String,
        #[serde(default)]
        level: Level,
    },
    /// Says something and does nothing.
    Info {
        #[serde(default, skip_serializing_if = "String::is_empty")]
        value: String,
        #[serde(default)]
        level: Level,
    },
    /// Opens the plug-in's panel with this text for it, for what takes more than rows: an editor, a big picture. The host does
    /// it; the plug-in hears of an `Open` and an `Input`.
    Panel {
        #[serde(default, skip_serializing_if = "String::is_empty")]
        input: String,
    },
    /// One of a later host: its title stands there, and that FinalTools is to be updated for it.
    #[default]
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub id: String,
    pub title: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Style {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub preview: Preview,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Confirm {
    /// What will be gone, and what stays.
    pub text: String,
    /// What the button that does it says.
    pub action: String,
}

/// What the settings come to, drawn by what draws it in earnest. Nothing in it can be pressed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Preview {
    #[serde(default)]
    pub place: Place,
    #[serde(flatten)]
    pub look: Look,
}

/// Where that will be, drawn faintly around it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    /// Over the input window.
    AboveInput,
    /// At the end of the input row.
    InputRow,
    #[default]
    #[serde(other)]
    Plain,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "look", rename_all = "snake_case")]
pub enum Look {
    /// A strip. Its pictures are the page's: it names none itself, and an index is one into those.
    Layout { layout: Box<Layout> },
    /// What stands at the end of the input row, with its glow; its icon is a picture of the page, or the plug-in's own. What
    /// moves around it is named here and not in the gauge.
    Gauge {
        gauge: Box<Gauge>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        icon: Option<usize>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        moving: Option<Moving>,
    },
    /// A picture of the page, and another for the dark theme.
    Picture {
        index: usize,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        dark: Option<usize>,
    },
    /// One that moves.
    Moving(Moving),
    #[default]
    #[serde(other)]
    Nothing,
}

/// What the person set a row to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Value {
    On(bool),
    /// The option of this id.
    Chosen(String),
    /// What they typed: a text, a secret, or the keys of a [`Kind::Hotkey`].
    Text(String),
    /// A button, confirmed where that was asked for.
    Pressed,
}

impl Value {
    pub fn on(&self) -> Option<bool> {
        if let Value::On(on) = self { Some(*on) } else { None }
    }

    /// The option or the text.
    pub fn text(&self) -> Option<&str> {
        match self {
            Value::Chosen(text) | Value::Text(text) => Some(text),
            Value::On(_) | Value::Pressed => None,
        }
    }
}

/// Why a page is refused, with the row, the page or the option it is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    /// More pages, groups, rows, options or pictures than there may be.
    TooMany(String),
    Id(String),
    /// Two rows, two pages or two options of one row have it.
    Repeated(String),
    /// Too long, empty where something has to be said, or with a control character.
    Text(String),
    /// What is chosen is no option, or a row without any.
    Chosen(String),
    /// A row leads to a page that is not there.
    Link(String),
    /// Not keys by [`is_hotkey`].
    Hotkey(String),
    /// Not a layout or a gauge the host takes, or a picture that is not there.
    Preview(String),
    /// The payload is not as long as the pictures together.
    Pictures,
}

fn is_no(b: &bool) -> bool {
    !*b
}

/// What a row or an option says: one line of at most `max` characters.
fn says(text: &str, max: usize) -> bool {
    text.chars().count() <= max && !text.chars().any(char::is_control)
}

fn named(text: &str) -> bool {
    !text.trim().is_empty() && says(text, MAX_LABEL)
}

/// Keys held together: one or more of `ctrl`, `alt`, `shift` and `win`, in this order, and one key, joined by `+`, all in
/// lower case, such as `ctrl+alt+p`, `win+f2` or `ctrl+space`. `shift` alone is not enough, for it types.
pub fn is_hotkey(text: &str) -> bool {
    let mut held: Vec<&str> = text.split('+').collect();
    let key = held.pop().unwrap_or_default();
    let is_modifier = |s: &&str| ["ctrl", "alt", "shift", "win"].iter().position(|m| m == s);
    let order: Option<Vec<usize>> = held.iter().map(is_modifier).collect();
    let is_key = (1..=16).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()) && is_modifier(&key).is_none();
    is_key && held != ["shift"] && order.is_some_and(|o| !o.is_empty() && o.windows(2).all(|w| w[0] < w[1]))
}

impl Kind {
    /// Whether the person may set such a row to this.
    fn takes(&self, value: &Value) -> bool {
        match (self, value) {
            (Kind::Switch { .. }, Value::On(_)) => true,
            (Kind::Button { busy, .. }, Value::Pressed) => !busy,
            (Kind::Segments { options, .. } | Kind::Choice { options, .. }, Value::Chosen(id)) => options.iter().any(|o| o.id == *id),
            (Kind::Styles { options, .. }, Value::Chosen(id)) => options.iter().any(|o| o.id == *id),
            (Kind::Text { .. } | Kind::Secret { .. }, Value::Text(text)) => says(text, MAX_TYPED),
            (Kind::Hotkey { .. }, Value::Text(text)) => text.is_empty() || is_hotkey(text),
            _ => false,
        }
    }
}

impl Page {
    pub fn new() -> Page {
        Page::default()
    }

    pub fn group(mut self, group: Group) -> Page {
        self.groups.push(group);
        self
    }

    /// The page that [`Group::link`] opens by this id.
    pub fn page(mut self, id: &str, title: &str, groups: Vec<Group>) -> Page {
        self.pages.push(Sub { id: id.into(), title: title.into(), groups });
        self
    }

    /// A picture (PNG, JPEG or WebP) for the previews, and the number they know it by.
    pub fn picture(&mut self, bytes: &[u8]) -> usize {
        self.pictures.push(bytes.to_vec());
        self.pictures.len() - 1
    }

    /// The groups of every page.
    pub fn all_groups(&self) -> impl Iterator<Item = &Group> {
        self.groups.iter().chain(self.pages.iter().flat_map(|p| &p.groups))
    }

    /// What of it moves.
    pub fn moving(&self) -> Vec<Moving> {
        let looks = |r: &Row| if let Kind::Styles { options, .. } = &r.kind { options.iter().map(|o| o.preview.clone()).collect() } else { Vec::new() };
        let previews = self.all_groups().flat_map(|g| g.preview.iter().cloned().chain(g.rows.iter().flat_map(looks)));
        previews
            .flat_map(|p| match p.look {
                Look::Layout { layout } => layout.moving(),
                Look::Gauge { moving, .. } => moving.into_iter().collect(),
                Look::Moving(m) => vec![m],
                Look::Picture { .. } | Look::Nothing => Vec::new(),
            })
            .collect()
    }

    pub fn row(&self, id: &str) -> Option<&Row> {
        self.all_groups().flat_map(|g| &g.rows).find(|r| r.id == id)
    }

    /// Whether the person may set the row `id` to this now.
    pub fn takes(&self, id: &str, value: &Value) -> bool {
        self.row(id).is_some_and(|r| !r.off && r.kind.takes(value))
    }

    /// The shape check the host runs on every page.
    pub fn check(&self, payload: usize) -> Result<(), Fault> {
        let many = |what: &str, n: usize, max: usize| if n > max { Err(Fault::TooMany(what.into())) } else { Ok(()) };
        many("pages", self.pages.len(), MAX_PAGES)?;
        many("rows", self.all_groups().map(|g| g.rows.len()).sum(), MAX_ROWS)?;
        many("pictures", self.images.len(), MAX_IMAGES)?;
        if payload > MAX_PICTURES || self.images.iter().map(|&n| u64::from(n)).sum::<u64>() != payload as u64 || self.images.contains(&0) {
            return Err(Fault::Pictures);
        }
        let mut pages = HashSet::new();
        for p in &self.pages {
            check_id(&p.id, &mut pages)?;
            if !named(&p.title) {
                return Err(Fault::Text(p.id.clone()));
            }
        }
        many("groups", self.groups.len().max(self.pages.iter().map(|p| p.groups.len()).max().unwrap_or(0)), MAX_GROUPS)?;
        let mut rows = HashSet::new();
        for g in self.all_groups() {
            if !says(&g.title, MAX_LABEL) || !says(&g.note, MAX_NOTE) {
                return Err(Fault::Text(g.title.chars().take(MAX_LABEL).collect()));
            }
            if g.preview.as_ref().is_some_and(|p| !p.fits(&self.images)) {
                return Err(Fault::Preview(g.title.clone()));
            }
            for r in &g.rows {
                check_id(&r.id, &mut rows)?;
                self.check_row(r, &pages)?;
            }
        }
        match &self.trouble {
            Some(t) if !rows.contains(t.row.as_str()) => Err(Fault::Id(t.row.clone())),
            Some(t) if !says(&t.text, MAX_NOTE) || t.text.is_empty() => Err(Fault::Text(t.row.clone())),
            _ => Ok(()),
        }
    }

    fn check_row(&self, r: &Row, pages: &HashSet<&str>) -> Result<(), Fault> {
        let id = || r.id.clone();
        let texts = |ok: bool| if ok { Ok(()) } else { Err(Fault::Text(r.id.clone())) };
        texts(named(&r.title) && says(&r.detail, MAX_NOTE))?;
        let choices = |options: &[Choice], chosen: &str, max: usize| check_options(&r.id, options.iter().map(|o| (o.id.as_str(), o.title.as_str())), chosen, max);
        match &r.kind {
            Kind::Switch { .. } | Kind::Unknown => Ok(()),
            Kind::Segments { options, chosen } => choices(options, chosen, MAX_SEGMENTS),
            Kind::Choice { options, chosen, .. } => choices(options, chosen, MAX_OPTIONS),
            Kind::Styles { options, chosen } => {
                check_options(&r.id, options.iter().map(|o| (o.id.as_str(), o.title.as_str())), chosen, MAX_STYLES)?;
                options.iter().all(|o| o.preview.fits(&self.images)).then_some(()).ok_or_else(|| Fault::Preview(id()))
            }
            Kind::Text { value, hint } => texts(says(value, MAX_TYPED) && says(hint, MAX_LABEL)),
            Kind::Secret { hint, .. } => texts(says(hint, MAX_LABEL)),
            Kind::Hotkey { value } => (value.is_empty() || is_hotkey(value)).then_some(()).ok_or_else(|| Fault::Hotkey(id())),
            Kind::Button { label, confirm, .. } => texts(says(label, MAX_LABEL) && confirm.as_ref().is_none_or(|c| named(&c.action) && !c.text.is_empty() && says(&c.text, MAX_NOTE))),
            Kind::Link { page, value, .. } => {
                texts(says(value, MAX_LABEL))?;
                pages.contains(page.as_str()).then_some(()).ok_or_else(|| Fault::Link(id()))
            }
            Kind::Info { value, .. } => texts(says(value, MAX_NOTE)),
            Kind::Panel { input } => texts(says(input, MAX_TYPED)),
        }
    }
}

fn check_id<'a>(id: &'a str, seen: &mut HashSet<&'a str>) -> Result<(), Fault> {
    if !is_id(id) {
        return Err(Fault::Id(id.chars().take(MAX_LABEL).collect()));
    }
    seen.insert(id).then_some(()).ok_or_else(|| Fault::Repeated(id.into()))
}

/// The options of a row, by id and title: at least one, `chosen` among them. Nothing chosen yet is told by an empty one.
fn check_options<'a>(row: &str, options: impl ExactSizeIterator<Item = (&'a str, &'a str)>, chosen: &str, max: usize) -> Result<(), Fault> {
    if options.len() > max {
        return Err(Fault::TooMany(row.into()));
    }
    let mut seen = HashSet::new();
    for (id, title) in options {
        check_id(id, &mut seen)?;
        if !named(title) {
            return Err(Fault::Text(row.into()));
        }
    }
    let ok = !seen.is_empty() && (chosen.is_empty() || seen.contains(chosen));
    ok.then_some(()).ok_or_else(|| Fault::Chosen(row.into()))
}

impl Preview {
    pub fn layout(place: Place, layout: Layout) -> Preview {
        Preview { place, look: Look::Layout { layout: Box::new(layout) } }
    }

    /// The end of the input row with the plug-in's icon, or the picture `icon` of the page.
    pub fn gauge(gauge: Gauge, icon: Option<usize>) -> Preview {
        Preview { place: Place::InputRow, look: Look::Gauge { gauge: Box::new(gauge), icon, moving: None } }
    }

    /// Of a gauge: what moves around it, in place of its glow ([`Gauge::moving`]). Those are pictures of the page.
    pub fn around(mut self, index: usize, dark: Option<usize>, frames: Frames) -> Preview {
        if let Look::Gauge { moving, .. } = &mut self.look {
            *moving = Some(Moving { index, dark, frames });
        }
        self
    }

    /// As [`Preview::picture`], for one that moves.
    pub fn moving(index: usize, dark: Option<usize>, frames: Frames) -> Preview {
        Preview { place: Place::Plain, look: Look::Moving(Moving { index, dark, frames }) }
    }

    /// Picture `index` of the page by itself, and `dark` in its place under the dark theme.
    pub fn picture(index: usize, dark: Option<usize>) -> Preview {
        Preview { place: Place::Plain, look: Look::Picture { index, dark } }
    }

    fn fits(&self, images: &[u32]) -> bool {
        let there = |i: usize| i < images.len();
        match &self.look {
            Look::Layout { layout } => layout.images.is_empty() && layout.fits_among(images),
            Look::Gauge { gauge, icon, moving } => gauge.icon == 0 && gauge.moving.is_none() && gauge.looks_right() && icon.is_none_or(there) && moving.is_none_or(|m| m.fits(images.len())),
            Look::Moving(m) => m.fits(images.len()),
            Look::Picture { index, dark } => there(*index) && dark.is_none_or(there),
            Look::Nothing => true,
        }
    }
}

impl Style {
    /// A strip that looks like this.
    pub fn new(id: &str, title: &str, layout: Layout) -> Style {
        Style { id: id.into(), title: title.into(), preview: Preview::layout(Place::Plain, layout) }
    }

    /// A gauge that asks to be seen like this, with little time left.
    pub fn glow(id: &str, title: &str, look: GlowLook) -> Style {
        let gauge = Gauge { rings: vec![Ring { value: 30, level: Level::Warning, mark: None }], glow: Some(Glow { step: 2, left: 20, of: 72, look }), ..Gauge::default() };
        Style { id: id.into(), title: title.into(), preview: Preview { place: Place::Plain, ..Preview::gauge(gauge, None) } }
    }

    /// One with a picture of the plug-in's own around it.
    pub fn around(id: &str, title: &str, index: usize, dark: Option<usize>, frames: Frames) -> Style {
        let style = Style::glow(id, title, GlowLook::default());
        Style { preview: style.preview.around(index, dark, frames), ..style }
    }
}

impl Group {
    pub fn new() -> Group {
        Group::default()
    }

    pub fn titled(title: &str) -> Group {
        Group { title: title.into(), ..Group::default() }
    }

    /// Under the rows.
    pub fn note(mut self, note: &str) -> Group {
        self.note = note.into();
        self
    }

    /// Over the rows, and up to date with them.
    pub fn preview(mut self, preview: Preview) -> Group {
        self.preview = Some(preview);
        self
    }

    pub fn row(mut self, id: &str, title: &str, kind: Kind) -> Group {
        self.rows.push(Row { id: id.into(), title: title.into(), detail: String::new(), off: false, kind });
        self
    }

    /// Of the row added last: what stands under its title.
    pub fn detail(mut self, detail: &str) -> Group {
        if let Some(row) = self.rows.last_mut() {
            row.detail = detail.into();
        }
        self
    }

    /// Of the row added last: whether it can be used.
    pub fn enabled(mut self, enabled: bool) -> Group {
        if let Some(row) = self.rows.last_mut() {
            row.off = !enabled;
        }
        self
    }

    pub fn toggle(self, id: &str, title: &str, on: bool) -> Group {
        self.row(id, title, Kind::Switch { on })
    }

    /// Two to five short options, by id and what they say.
    pub fn segments<I: ToString, T: ToString>(self, id: &str, title: &str, options: &[(I, T)], chosen: impl ToString) -> Group {
        self.row(id, title, Kind::Segments { options: choices(options), chosen: chosen.to_string() })
    }

    /// A menu.
    pub fn choice<I: ToString, T: ToString>(self, id: &str, title: &str, options: &[(I, T)], chosen: impl ToString) -> Group {
        self.row(id, title, Kind::Choice { options: choices(options), chosen: chosen.to_string(), listed: false })
    }

    /// Each option on a line of its own.
    pub fn list<I: ToString, T: ToString>(self, id: &str, title: &str, options: &[(I, T)], chosen: impl ToString) -> Group {
        self.row(id, title, Kind::Choice { options: choices(options), chosen: chosen.to_string(), listed: true })
    }

    pub fn styles(self, id: &str, title: &str, options: Vec<Style>, chosen: &str) -> Group {
        self.row(id, title, Kind::Styles { options, chosen: chosen.into() })
    }

    pub fn text(self, id: &str, title: &str, value: &str, hint: &str) -> Group {
        self.row(id, title, Kind::Text { value: value.into(), hint: hint.into() })
    }

    pub fn secret(self, id: &str, title: &str, filled: bool, hint: &str) -> Group {
        self.row(id, title, Kind::Secret { filled, hint: hint.into() })
    }

    pub fn hotkey(self, id: &str, title: &str, value: &str) -> Group {
        self.row(id, title, Kind::Hotkey { value: value.into() })
    }

    pub fn button(self, id: &str, title: &str) -> Group {
        self.row(id, title, Kind::Button { label: String::new(), danger: false, busy: false, confirm: None })
    }

    /// One that takes something away, after `text` was agreed to by pressing `action`.
    pub fn danger(self, id: &str, title: &str, text: &str, action: &str) -> Group {
        self.row(id, title, Kind::Button { label: String::new(), danger: true, busy: false, confirm: Some(Confirm { text: text.into(), action: action.into() }) })
    }

    /// Opens [`Page::page`] `page`, with `value` beside it.
    pub fn link(self, id: &str, title: &str, page: &str, value: &str) -> Group {
        self.row(id, title, Kind::Link { page: page.into(), value: value.into(), level: Level::Info })
    }

    pub fn info(self, id: &str, title: &str, value: &str) -> Group {
        self.row(id, title, Kind::Info { value: value.into(), level: Level::Info })
    }

    /// Opens the plug-in's panel with this text for it.
    pub fn panel(self, id: &str, title: &str, input: &str) -> Group {
        self.row(id, title, Kind::Panel { input: input.into() })
    }
}

fn choices<I: ToString, T: ToString>(options: &[(I, T)]) -> Vec<Choice> {
    options.iter().map(|(id, title)| Choice { id: id.to_string(), title: title.to_string() }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blocks::{Kind as Block, Node};

    fn page() -> Page {
        let options = [("a", "A"), ("b", "B")];
        Page { images: vec![3, 4], ..Page::new() }
            .group(
                Group::titled("G")
                    .preview(Preview::layout(Place::AboveInput, Layout::new(40, Node::new(Block::Image { index: 1 }))))
                    .toggle("on", "On", true)
                    .segments("side", "Side", &options, "a")
                    .choice("menu", "Menu", &options, "")
                    .styles("look", "Look", vec![Style::glow("fuse", "Fuse", GlowLook::Fuse)], "fuse")
                    .enabled(false),
            )
            .group(Group::new().text("name", "Name", "x", "").secret("key", "Key", false, "").hotkey("keys", "Keys", "ctrl+alt+p").danger("clear", "Clear", "All of it goes.", "Clear").link("more", "More", "sub", "3"))
            .page("sub", "Sub", vec![Group::new().button("go", "Go").info("told", "Told", "it").panel("edit", "Edit", "")])
    }

    fn row(page: &mut Page, id: &str) -> Kind {
        page.row(id).unwrap().kind.clone()
    }

    #[test]
    fn a_page_passes_and_round_trips() {
        let page = page();
        assert_eq!(page.check(7), Ok(()));
        let text = serde_json::to_string(&page).unwrap();
        assert_eq!(serde_json::from_str::<Page>(&text).unwrap(), page);
        assert_eq!(Page::new().check(0), Ok(()), "nothing to set yet");
    }

    #[test]
    fn a_row_takes_what_it_offers_while_it_can_be_used() {
        let mut p = page();
        let text = |s: &str| Value::Text(s.into());
        let chosen = |s: &str| Value::Chosen(s.into());
        for (id, value) in [("on", Value::On(false)), ("side", chosen("b")), ("menu", chosen("a")), ("name", text("")), ("key", text("k")), ("keys", text("")), ("keys", text("win+f2")), ("clear", Value::Pressed), ("go", Value::Pressed)] {
            assert!(p.takes(id, &value), "{id} {value:?}");
        }
        for (id, value) in [
            ("on", Value::Pressed),
            ("side", chosen("c")),
            ("side", text("a")),
            ("look", chosen("fuse")),
            ("name", text("a\nb")),
            ("name", text(&"x".repeat(MAX_TYPED + 1))),
            ("keys", text("p")),
            ("more", Value::Pressed),
            ("told", Value::Pressed),
            ("edit", Value::Pressed),
            ("gone", Value::On(true)),
        ] {
            assert!(!p.takes(id, &value), "{id} {value:?}");
        }
        let Kind::Button { busy, .. } = &mut p.pages[0].groups[0].rows[0].kind else { panic!() };
        *busy = true;
        assert!(!p.takes("go", &Value::Pressed), "it is being done");
        assert!(matches!(row(&mut p, "go"), Kind::Button { busy: true, .. }));
    }

    #[test]
    fn a_hotkey_is_what_is_held_in_order_and_one_key() {
        for ok in ["ctrl+a", "alt+space", "ctrl+alt+shift+win+f12", "win+1", "shift+win+a", "ctrl+shift+enter"] {
            assert!(is_hotkey(ok), "{ok}");
        }
        for bad in ["", "a", "+", "ctrl+", "ctrl", "ctrl+alt", "shift+a", "alt+ctrl+a", "ctrl+ctrl+a", "Ctrl+A", "ctrl+a+b", "ctrl + a", "ctrl+;"] {
            assert!(!is_hotkey(bad), "{bad}");
        }
    }

    /// What is done to a page that was right, and what it is refused for then.
    type Case = (Fault, Box<dyn Fn(&mut Page)>);

    #[test]
    fn what_is_wrong_is_named() {
        let mut cases: Vec<Case> = vec![
            (Fault::Id("a b".into()), Box::new(|p| p.groups[0].rows[0].id = "a b".into())),
            (Fault::Repeated("on".into()), Box::new(|p| p.pages[0].groups[0].rows[0].id = "on".into())),
            (Fault::Text("on".into()), Box::new(|p| p.groups[0].rows[0].title = " ".into())),
            (Fault::Text("on".into()), Box::new(|p| p.groups[0].rows[0].detail = "x".repeat(MAX_NOTE + 1))),
            (Fault::Text("G".into()), Box::new(|p| p.groups[0].note = "a\nb".into())),
            (Fault::Text("sub".into()), Box::new(|p| p.pages[0].title = String::new())),
            (Fault::Link("more".into()), Box::new(|p| p.pages[0].id = "other".into())),
            (Fault::Repeated("sub".into()), Box::new(|p| p.pages.push(p.pages[0].clone()))),
            (Fault::Pictures, Box::new(|p| p.images = vec![3, 5])),
            (Fault::Pictures, Box::new(|p| p.images = vec![0, 7])),
            (Fault::Preview("G".into()), Box::new(|p| p.images = vec![7])),
            (Fault::Id("gone".into()), Box::new(|p| p.trouble = Some(Trouble { row: "gone".into(), text: "x".into() }))),
            (Fault::Text("on".into()), Box::new(|p| p.trouble = Some(Trouble { row: "on".into(), text: String::new() }))),
            (Fault::TooMany("pages".into()), Box::new(|p| p.pages = vec![p.pages[0].clone(); MAX_PAGES + 1])),
            (Fault::TooMany("groups".into()), Box::new(|p| p.groups = vec![Group::new(); MAX_GROUPS + 1])),
            (Fault::TooMany("rows".into()), Box::new(|p| p.groups[0].rows = vec![p.groups[0].rows[0].clone(); MAX_ROWS + 1])),
        ];
        let set = |fault: Fault, id: &'static str, kind: Kind| -> Case {
            (fault, Box::new(move |p| p.groups.iter_mut().flat_map(|g| &mut g.rows).find(|r| r.id == id).unwrap().kind = kind.clone()))
        };
        let one = |id: &str, title: &str| vec![Choice { id: id.into(), title: title.into() }];
        let segments = |options, chosen: &str| Kind::Segments { options, chosen: chosen.into() };
        cases.extend([
            set(Fault::Chosen("side".into()), "side", segments(one("a", "A"), "b")),
            set(Fault::Chosen("side".into()), "side", segments(vec![], "")),
            set(Fault::Text("side".into()), "side", segments(one("a", ""), "a")),
            set(Fault::TooMany("side".into()), "side", segments(vec![Choice::default(); MAX_SEGMENTS + 1], "")),
            set(Fault::Repeated("a".into()), "side", segments([one("a", "A"), one("a", "B")].concat(), "a")),
            set(Fault::Hotkey("keys".into()), "keys", Kind::Hotkey { value: "p".into() }),
            set(Fault::Text("clear".into()), "clear", Kind::Button { label: String::new(), danger: true, busy: false, confirm: Some(Confirm::default()) }),
        ]);
        for (fault, spoil) in cases {
            let mut p = page();
            spoil(&mut p);
            assert_eq!(p.check(7), Err(fault));
        }
        assert_eq!(page().check(8), Err(Fault::Pictures));
        let named = Preview::layout(Place::Plain, Layout { images: vec![1], ..Layout::new(40, Node::default()) });
        assert!(!named.fits(&[1]), "its pictures are the page's");
        assert!(!Preview::gauge(Gauge::default(), Some(0)).fits(&[]));
        assert!(!Preview::gauge(Gauge { rings: vec![Ring { value: 101, ..Ring::default() }], ..Gauge::default() }, None).fits(&[]));
    }

    #[test]
    fn what_moves_is_found_wherever_it_is_and_names_pictures_that_are_there() {
        let frames = Frames { count: 24, fps: 12 };
        let moving = |index, dark| Moving { index, dark, frames };
        let block = Node::new(Block::Moving(moving(2, None)));
        let page = |images: Vec<u32>| {
            Page { images, ..Page::new() }
                .group(Group::new().preview(Preview::gauge(Gauge::default(), None).around(0, Some(1), frames)).styles("look", "Look", vec![Style::around("own", "Own", 1, None, frames), Style::new("strip", "Strip", Layout::new(40, block.clone()))], "own"))
                .page("sub", "Sub", vec![Group::new().preview(Preview::moving(3, None, frames))])
        };
        let p = page(vec![1; 4]);
        assert_eq!(p.check(4), Ok(()));
        assert_eq!(p.moving(), [moving(0, Some(1)), moving(1, None), moving(2, None), moving(3, None)]);
        assert_eq!(serde_json::from_str::<Page>(&serde_json::to_string(&p).unwrap()).unwrap(), p);
        assert_eq!(page(vec![1; 3]).check(3), Err(Fault::Preview(String::new())), "the last is not there");
        assert!(!Preview::moving(0, None, Frames { count: 1, fps: 12 }).fits(&[1]));
    }

    #[test]
    fn what_a_later_host_knows_leaves_the_page_whole() {
        let text = r#"{"groups":[{"preview":{"look":"hologram","place":"beside"},"rows":[{"id":"a","title":"A","kind":"colour_wheel","at":3},{"id":"b","title":"B","kind":"switch","on":true}]}],"later":1}"#;
        let page: Page = serde_json::from_str(text).unwrap();
        assert_eq!(page.check(0), Ok(()));
        assert_eq!(page.row("a").unwrap().kind, Kind::Unknown);
        assert_eq!(page.groups[0].preview, Some(Preview::default()));
        assert!(page.takes("b", &Value::On(false)) && !page.takes("a", &Value::Pressed));
    }
}
