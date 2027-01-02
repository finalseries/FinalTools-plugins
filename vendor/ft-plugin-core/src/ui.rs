//! The interface a plug-in describes: a tree of fixed components that FinalTools draws under the input row with its
//! own GPUI components (the owner's ruling: the plug-in says what is there and what it says; the host decides how it
//! looks, in the person's theme). This module is the description only; drawing is `ft-ui`'s, in another pull request.
//!
//! Every component has an id the plug-in chooses. What the person does to a component comes back to the plug-in as
//! an [`Event`] naming that id (and, inside a list, the row's and the row button's). A plug-in replaces its whole tree
//! each time anything changes ([`crate::protocol::FromPlugin::Ui`]); trees are small (a panel, not a document) and a
//! whole tree is simpler to reason about on both sides than a diff. The host keeps the text a person is typing into a
//! text field whose `value` did not change between two trees, so a plug-in that redraws on every keystroke does not
//! fight the caret.
//!
//! **A component, once released, stays.** Kinds, fields and events are only added; a field added later has a default, so
//! what an older plug-in sends means what it did. `tests/released.jsonl` holds one of each as it is on the wire, and a test
//! that reads it. A kind this host does not know yet is [`Kind::Unknown`], one line in its place, not the plug-in's end.
//!
//! [`Tree::check`] is the shape check the host runs on every tree before it draws it: a plug-in whose tree fails is
//! told nothing and is stopped, as for any other protocol fault.

use serde::{Deserialize, Serialize};

use crate::document;
use crate::protocol::{FileId, Glow, Level, PictureId, Ring, MAX_RINGS};

/// Components in one tree.
pub const MAX_NODES: usize = 2_000;
/// Nesting of columns and rows, the root counted.
pub const MAX_DEPTH: usize = 16;
pub const MAX_ID: usize = 64;
/// Characters in one text, label, placeholder, title, subtitle or right-hand text.
pub const MAX_TEXT: usize = 4_096;
/// Characters in a text field's value.
pub const MAX_VALUE: usize = 65_536;
/// Rows in one list.
pub const MAX_ROWS: usize = 1_000;
/// Buttons on one row.
pub const MAX_ROW_BUTTONS: usize = 4;
/// Extensions one drop zone accepts.
pub const MAX_ACCEPT: usize = 32;
/// The longest unit a slider writes after its number, in characters.
pub const MAX_UNIT: usize = 8;
/// Options of one choice.
pub const MAX_OPTIONS: usize = 16;
/// Options of one select.
pub const MAX_SELECT: usize = 200;
/// Lines a text area is high.
pub const MAX_LINES: u8 = 16;
/// Characters in a document. Each of its blocks counts as a component.
pub const MAX_DOCUMENT: usize = 32_768;
/// Actions of one panel.
pub const MAX_ACTIONS: usize = 24;
/// Tiles in one gallery.
pub const MAX_TILES: usize = 200;
/// Tiles side by side in a gallery.
pub const MAX_COLUMNS: u8 = 8;
/// Spots on one picture.
pub const MAX_SPOTS: usize = 32;
/// Dials side by side.
pub const MAX_DIALS: usize = 5;
/// Small ones under them.
pub const MAX_SMALL_DIALS: usize = 24;
/// Lines at the foot of a dial.
pub const MAX_DIAL_LINES: usize = 3;
/// Buttons of one dial.
pub const MAX_DIAL_BUTTONS: usize = 2;
/// Switches in one component, and what one of them can be set to.
pub const MAX_SWITCHES: usize = 8;
pub const MAX_SWITCH_CHOICES: usize = 5;
/// Names over the rows of a talk's list.
pub const MAX_GROUPS: usize = 32;
/// Slices of all [`Kind::Rings`] of a tree together, and how many rings they may make around its middle.
pub const MAX_SLICES: usize = 600;
pub const MAX_RINGS_DEEP: usize = 6;
/// The whole way round, which [`Slice::share`] is a part of.
pub const WHOLE: u32 = 1_000_000;
/// The colours [`Slice::hue`] counts.
pub const HUES: u8 = 8;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tree {
    pub root: Node,
}

/// One component. `id` is the plug-in's name for it; `kind` says what it is and what it shows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Node {
    pub id: String,
    #[serde(flatten)]
    pub kind: Kind,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Kind {
    /// Children one under another.
    Column { children: Vec<Node> },
    /// Children side by side.
    Row { children: Vec<Node> },
    Text {
        text: String,
        #[serde(default)]
        style: TextStyle,
    },
    /// A press is [`Event::Clicked`]. `strong` fills it with the accent: what Enter in the input box does, or the one of
    /// several that is on. The one that is on has nothing to do, so it is not `enabled` either; it keeps its colours.
    Button {
        label: String,
        #[serde(default = "yes")]
        enabled: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        strong: bool,
    },
    /// A single line of text the person edits. Each change is [`Event::Changed`]; Enter is [`Event::Submitted`].
    /// `masked` is for a secret such as a service key: the host draws a dot for each character instead of the text,
    /// and the text cannot be copied or cut out of the field. Off when absent, and left out of the JSON when off.
    TextField {
        #[serde(default)]
        value: String,
        #[serde(default)]
        placeholder: String,
        #[serde(default, skip_serializing_if = "is_false")]
        masked: bool,
    },
    /// Where files are dropped (or chosen through the host's file dialog, when the host offers one). `accept` lists
    /// the extensions taken, lower case without the dot; empty takes any file. A drop is [`Event::Dropped`], with
    /// only the files whose extension is accepted; with `multiple` off the host hands over the first one. A panel with one
    /// drop zone takes a drop anywhere for it. `slim` is one line high, for a panel where dropping is not the first thing.
    DropZone {
        label: String,
        #[serde(default)]
        accept: Vec<String>,
        #[serde(default)]
        multiple: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        slim: bool,
    },
    /// A few options side by side, one of them chosen: all are seen, and one press sets any. `label` is before them.
    /// Another chosen is [`Event::Chosen`]; the host marks what the tree says, so the plug-in answers with a tree.
    /// `chosen` is an option's id, or empty for none. `arrows` gives Left and Right in the input box to it while the caret
    /// is at the end of the text there; for the one choice a person makes again and again as they type.
    Choice {
        #[serde(default)]
        label: String,
        options: Vec<RowButton>,
        #[serde(default)]
        chosen: String,
        #[serde(default = "yes")]
        enabled: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        arrows: bool,
    },
    /// Something that is on or off. A press is [`Event::Switched`] with what it is to be; the host draws what the tree says,
    /// as with a choice. `check` draws a box with a tick instead of a switch: for one of several things picked, or
    /// something agreed to, rather than something that is on from now.
    Toggle {
        label: String,
        #[serde(default)]
        on: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        check: bool,
        #[serde(default = "yes")]
        enabled: bool,
    },
    /// One of many options, which show when it is pressed; for a few, a [`Kind::Choice`] shows them all the time. Its events
    /// and its `chosen` are a choice's. `placeholder` stands there while none is chosen.
    Select {
        #[serde(default)]
        label: String,
        options: Vec<RowButton>,
        #[serde(default)]
        chosen: String,
        #[serde(default)]
        placeholder: String,
        #[serde(default = "yes")]
        enabled: bool,
    },
    /// A window of the plug-in's own as the whole panel: only the root of a tree. For what the components cannot draw; for the
    /// person it is the panel, for the host puts it there, moves it with the input window and shows and hides it. `window` is
    /// its handle, of the plug-in's own process, top-level and without a frame. The host's ground shows where it is transparent. It is
    /// never active and never has the keyboard: what is typed in the input box is told as for any panel, and the keys the box has
    /// no use for as [`Event::Key`]. `height` is what it takes under the input row, in logical units, unless the manifest
    /// says `large`. With `back` Esc, and Backspace on the empty box, are told too instead of closing the panel: there is
    /// something in the plug-in to go back from. With `keys` every key is told, and the box takes none, for a plug-in that asks for
    /// a shortcut: only Alt+F4 is still the host's. `action` is one button on the host's bar under the panel, where the window cannot
    /// reach, and is [`Event::Acted`] with this component's id. It has no `shortcut`, for the keys are the window's. A host whose `hello`
    /// did not say `bar` shows the window without it.
    Window {
        window: u64,
        #[serde(default)]
        height: u32,
        #[serde(default, skip_serializing_if = "is_false")]
        back: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        keys: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        action: Option<Action>,
    },
    /// Text of any number of lines the person edits, `lines` of them in sight. Its breaks are `\n` alone, both ways. Each
    /// change is [`Event::Changed`]; Enter is a new line, and Ctrl+Enter is [`Event::Submitted`] on a panel without
    /// [`Kind::Actions`], whose first action it is otherwise.
    TextArea {
        #[serde(default)]
        value: String,
        #[serde(default)]
        placeholder: String,
        #[serde(default = "four")]
        lines: u8,
    },
    /// Formatted text: headings, lists, quotes, code, bold, links ([`crate::document`] says what is written how). A press on
    /// a link is [`Event::LinkClicked`]; opening it is the plug-in's to do.
    Document { text: String },
    /// What can be done on this panel, the first of them the main one. At most one in a tree, and wherever it is there, it is
    /// drawn as a bar under the panel that does not scroll: the first as a button, which Ctrl+Enter presses anywhere and
    /// Enter in the input box, all of them, when there are more, in a menu, which Ctrl+K opens. Each is [`Event::Acted`].
    Actions { actions: Vec<Action> },
    /// Pictures side by side in `columns`, as many rows as they take. A press on a tile, and an arrow key that moves to it,
    /// is [`Event::TileClicked`]; the host marks the tile `chosen` names (empty for none), as with a choice.
    Gallery {
        tiles: Vec<Tile>,
        columns: u8,
        #[serde(default)]
        chosen: String,
    },
    /// Cards of one size side by side, each about one thing of which a part is left: rings around its sign, and a number.
    /// Three or more stand; one or two lie, the rings beside the words. A press on one of its buttons is
    /// [`Event::RowButton`], with the dial as the row. `stays`: this is about one of the dials of the tree before, and the
    /// panel stays as high as it was for that one, which the cards fill (the first that say so, where several do).
    /// `rest`: small cards under them, four side by side, for those there are too many of. The ones above are then less high
    /// and always stand. A small one shows its rings, `title`, and under it `value` with `unit` and the first line of `note`; a press on it is
    /// [`Event::RowClicked`], and it has no buttons. Only to a host whose `Hello` said `stacks`.
    Dials {
        dials: Vec<Dial>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        rest: Vec<Dial>,
        #[serde(default, skip_serializing_if = "is_false")]
        stays: bool,
    },
    /// Things that are on or off, each a card with its sign in a circle, which has a colour while it is on. A press on a card is
    /// [`Event::RowClicked`], with this as the list. The first may have `choices`, ways to be on, and a number: it is then large, with
    /// the next two beside it and the others two by two under them; a press on a choice is [`Event::RowButton`].
    ///
    /// The input box keeps the focus. Its arrows, while nothing is typed there, go from one card to the next, which is
    /// [`Event::Chosen`]; the plug-in answers with `at`, the card that is marked, as its first action says what Enter does
    /// with it. A plug-in that knows one by what is typed marks it too. `hint` is what the box says while it is empty: what
    /// can be typed. Only to a host whose `Hello` said `switches`.
    Switches {
        switches: Vec<Switch>,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        at: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        hint: String,
    },
    /// Rows like the input window's result rows. A press on a row is [`Event::RowClicked`]; a press on a row's
    /// button is [`Event::RowButton`].
    List { rows: Vec<ListRow> },
    /// `value` from 0 to 1, or none for a bar that only moves.
    Progress {
        #[serde(default)]
        value: Option<f32>,
    },
    /// A whole number the person sets by dragging, or with the arrow keys, Page Up and Down, Home and End: from `min` to
    /// `max`, by `step`. Each change is [`Event::Slid`]. `shown` draws the number at the right with `unit` after it, and it
    /// follows the pointer without waiting for the plug-in. `sounds` is for the volume of something that can be heard: how
    /// loud it is now, 0 to 100 of what the volume lets through, 0 while it is silent. It is a light in the filled part, as
    /// long as that is loud, and a new one needs no more than ten trees a second: the host goes from one to the next.
    /// `muted` is for a volume that is kept but not in force: it can be set, and is drawn grey.
    Slider {
        value: i32,
        #[serde(default)]
        min: i32,
        #[serde(default = "hundred")]
        max: i32,
        #[serde(default = "one")]
        step: i32,
        #[serde(default)]
        shown: bool,
        #[serde(default)]
        unit: String,
        #[serde(default = "yes")]
        enabled: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sounds: Option<u8>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        muted: bool,
    },
    /// What one thing is made of, and those parts again: rings around a middle, as for what takes up a drive ([`Rings`]). In a
    /// `large` panel it is as high as there is room. A press on a slice is [`Event::SliceClicked`], one on the middle, where it
    /// leads `back`, [`Event::Clicked`] with this component's id. Only to a host whose `Hello` said `rings`.
    Rings(Box<Rings>),
    /// A picture the plug-in sent ([`crate::protocol::FromPlugin::Picture`]) or a file the person dropped, scaled to
    /// fit; `caption` under it, if any. `large` is for a picture that is what the panel is about. A press on one of its
    /// `spots` is [`Event::SpotClicked`]; where two lie over each other, the later one is pressed.
    Picture {
        picture: Picture,
        #[serde(default)]
        caption: String,
        #[serde(default, skip_serializing_if = "is_false")]
        large: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        spots: Vec<Spot>,
    },
    /// A small picture for a row, such as a logo or a sign, in a box of the same size for all of them. It is drawn in its
    /// own colours, so the plug-in sends one that goes with the person's theme.
    Icon { picture: Picture },
    /// This panel is a talk with one of several. It has nothing of its own to show: it names, by their ids, the components of
    /// the tree that are its parts, and a `large` panel is then drawn as a talk ([`Chat`]). Anywhere else, and in a tree that
    /// has no such parts, it is nothing and they are drawn as they are. At most one in a tree.
    Chat(Box<Chat>),
    /// This panel is a ticket of paper. As a [`Kind::Chat`] it has nothing of its own to show and names the components that are
    /// its parts, which a `large` panel then draws as a ticket ([`Ticket`]). At most one in a tree, and not beside a talk.
    Ticket(Box<Ticket>),
    Divider,
    /// A kind of a later host: drawn as a line that says so. A plug-in does not send this one.
    #[serde(other)]
    Unknown,
}

fn yes() -> bool {
    true
}

fn hundred() -> i32 {
    100
}

fn one() -> i32 {
    1
}

fn four() -> u8 {
    4
}

fn is_false(b: &bool) -> bool {
    !*b
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextStyle {
    #[default]
    Body,
    Title,
    /// Secondary text in the muted colour.
    Hint,
    /// The largest there is, for the one thing the panel is about, such as the word it explains: once in a panel. Only to a host
    /// whose `Hello` said `pastes`: one from before it would end the plug-in.
    Display,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ListRow {
    /// Unique within its list.
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<Picture>,
    pub title: String,
    #[serde(default)]
    pub subtitle: String,
    /// Right-aligned text on the row (a size, a state).
    #[serde(default)]
    pub right: String,
    #[serde(default)]
    pub buttons: Vec<RowButton>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RowButton {
    /// Unique within its row.
    pub id: String,
    pub label: String,
}

/// One card of [`Kind::Dials`]. What is empty takes no room, and what has no room beside the others is cut off, so a plug-in
/// breaks a long line itself.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dial {
    /// Unique within its component. Rings of a dial that was there in the tree before turn from where they were.
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<Picture>,
    /// The outer one first. Without any the sign is drawn faint: nothing is known.
    #[serde(default)]
    pub rings: Vec<Ring>,
    pub title: String,
    /// Whose it is, in the hint style.
    #[serde(default)]
    pub subtitle: String,
    /// The number, large, with `unit` small after it. `level` is its colour: only `error` has one of its own.
    #[serde(default)]
    pub value: String,
    #[serde(default)]
    pub unit: String,
    #[serde(default)]
    pub level: Level,
    /// What the number is, and more about it in the hint style.
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub note: String,
    /// Under a line of their own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<DialLine>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub buttons: Vec<DialButton>,
    /// Under the buttons, in the colour of the glow of the one that glows most.
    #[serde(default)]
    pub foot: String,
    /// What it shows is being asked for again, or old: its rings and its number are paler.
    #[serde(default, skip_serializing_if = "is_false")]
    pub pale: bool,
    /// The card asks to be seen, with light in this colour around it: `info` is blue. Its foot, or the note of a small one, has
    /// the colour too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub halo: Option<Level>,
}

/// One card of [`Kind::Switches`]. What is empty takes no room, and what is too long is cut off.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Switch {
    /// Unique within its component.
    pub id: String,
    pub title: String,
    /// Its sign. Only the shape of the picture counts, which is what is not clear in it: the host gives it its colour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<Picture>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub on: bool,
    /// What it looks like while it is on.
    #[serde(default)]
    pub look: SwitchLook,
    /// How it is, in a few words: until when, or what it is instead.
    #[serde(default)]
    pub note: String,
    /// Of the first alone, and where it has `choices`: a number, or a word, large, with `unit` small after it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub value: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub unit: String,
    /// How much is left of the time it is on, 0 to 100: a ring around its sign. Without it and while it is on the ring is whole.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left: Option<u8>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<SwitchChoice>,
    #[serde(default = "yes")]
    pub enabled: bool,
}

impl Default for Switch {
    fn default() -> Switch {
        Switch { id: String::new(), title: String::new(), icon: None, on: false, look: SwitchLook::default(), note: String::new(), value: String::new(), unit: String::new(), left: None, choices: Vec::new(), enabled: true }
    }
}

/// The colour of a switch that is on says what that means.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SwitchLook {
    /// Something is at work: orange.
    #[default]
    Works,
    /// Something is kept from working: red.
    Stops,
    /// It is merely the other of two ways: the text's own colour.
    #[serde(other)]
    Plain,
}

/// A way for a switch to be on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwitchChoice {
    /// Unique on its switch.
    pub id: String,
    pub label: String,
    /// The one it is on with.
    #[serde(default, skip_serializing_if = "is_false")]
    pub on: bool,
}

/// Something and how much of it, at the two ends of a line.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialLine {
    pub left: String,
    pub right: String,
    #[serde(default)]
    pub level: Level,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialButton {
    /// Unique on its dial.
    pub id: String,
    pub label: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Filled with the accent.
    #[serde(default, skip_serializing_if = "is_false")]
    pub strong: bool,
    /// What it offers is over soon.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glow: Option<Glow>,
}

/// What of a panel is what of a talk. The whole window is in the colours of the one that is asked. For one farther right they
/// come over it from left to right, and for one farther left the other way.
///
/// The parts stand in the tree's column itself, not deeper in it; the rows are those of the list at its side, where it has one.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chat {
    /// The [`Kind::Choice`] of whom to ask. Its options are drawn as their faces.
    pub who: String,
    /// One for each of its options.
    pub faces: Vec<ChatFace>,
    /// The [`Kind::Select`] of the model, or empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub model: String,
    /// Names over the rows of the list at the side, in the order of its rows.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<ChatGroup>,
    /// The row of that list that is this talk, or empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub open: String,
    /// The rows of talks that are being answered.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waiting: Vec<String>,
    /// What was asked and answered, the oldest first. What is in the column and in none of these is drawn after them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub turns: Vec<ChatTurn>,
    /// Nothing is asked yet: the faces are large in the middle.
    #[serde(default, skip_serializing_if = "is_false")]
    pub begins: bool,
    /// The last of the turns is being answered.
    #[serde(default, skip_serializing_if = "is_false")]
    pub busy: bool,
    /// How many questions were taken from the input box: with one more the host empties it, unless something else has been
    /// typed there since Enter or the first action.
    #[serde(default)]
    pub taken: u32,
}

/// One of those who can be asked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatFace {
    /// The option it is.
    pub option: String,
    /// Its sign, square, to be seen on a light ground.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<Picture>,
    pub colours: ChatColours,
}

/// The colours of one, each as red, green and blue. Dark text is read on all but `edge`: the host makes one that is too dark
/// for that lighter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatColours {
    pub ground: [u8; 3],
    /// Lights that drift over the ground.
    pub lights: [[u8; 3]; 4],
    /// What runs around the window's edge while an answer comes.
    pub edge: [[u8; 3]; 4],
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatGroup {
    /// The first row under it.
    pub from: String,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatTurn {
    /// The [`Kind::Text`] that was asked: drawn as one's own words, and cut short where it is long until it is pressed. Empty
    /// for what stands between the turns and nobody asked.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub question: String,
    /// The components that are the answer, in this order, each of them a child of the column.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub answer: Vec<String>,
}

/// What of a panel is what of a ticket: one thing the person makes, such as a link to some files, with a stub that comes off
/// when it is made, and the stubs of those made before.
///
/// The parts stand in the tree's column itself, not deeper in it. What is in the column and named by none of these is drawn
/// between the ticket and the stubs. A drop zone is not drawn: the ticket is where files are dropped.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ticket {
    /// What is on the paper, from its top. The first title is large. A list is names in two columns, and the first button of a
    /// row, a cross, is what takes that one away. A progress is bars at the paper's foot, with the hint before it over them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paper: Vec<String>,
    /// What is on the stub, from its top; its buttons are at its foot. With neither this nor `paper` there is no ticket, and
    /// the stubs have the panel.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stub: Vec<String>,
    /// The stub is off.
    #[serde(default, skip_serializing_if = "is_false")]
    pub torn: bool,
    /// It cannot go on as it is: the hints on the paper are in the warning colour.
    #[serde(default, skip_serializing_if = "is_false")]
    pub stopped: bool,
    /// Texts and buttons of the ticket that waits, which looks out from under this one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub next: Vec<String>,
    /// The [`Kind::List`] whose rows are the stubs of those before, or empty. A row's buttons take the place of its subtitle
    /// and of what is at its right while the pointer or the keyboard is on it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub kept: String,
    /// The rows of that list whose time is over soon: what is at their right is in the warning colour.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub soon: Vec<String>,
    /// Those whose time is over: they are paler.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub over: Vec<String>,
}

/// One thing that can be done on a panel.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Action {
    /// Unique among the actions.
    pub id: String,
    pub label: String,
    /// The keys that do it wherever the focus is: `ctrl+` or `ctrl+shift+` and a letter or a digit ([`shortcut`]), or empty. For one of them
    /// it may be [`ESC`].
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub shortcut: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// It takes something away for good: its label is in the warning colour.
    #[serde(default, skip_serializing_if = "is_false")]
    pub danger: bool,
}

/// An action's keys: whether Shift is held with Ctrl, and the letter or digit. None for what cannot be one: the keys that
/// edit a text or are the window's own ([`TAKEN`]) among them.
pub fn shortcut(keys: &str) -> Option<(bool, char)> {
    let rest = keys.strip_prefix("ctrl+")?;
    let (shift, key) = rest.strip_prefix("shift+").map_or((false, rest), |key| (true, key));
    let mut chars = key.chars();
    let (Some(c), None) = (chars.next(), chars.next()) else { return None };
    ((c.is_ascii_lowercase() || c.is_ascii_digit()) && !TAKEN.contains(&(shift, c))).then_some((shift, c))
}

/// The shortcut of the action that Esc does in place of closing the panel, while it is enabled ([`Tree::esc_action`]). It is on the bar with that
/// key, neither the first action nor in the menu ([`Tree::listed_actions`]). Only to a host whose `Hello` said `rings`: for one from
/// before it this is no shortcut, and the tree a fault.
pub const ESC: &str = "esc";

/// Select all, copy, cut, paste, undo and redo; the actions' menu, and the window's.
pub const TAKEN: [(bool, char); 9] = [(false, 'a'), (false, 'c'), (false, 'x'), (false, 'v'), (false, 'z'), (false, 'y'), (true, 'z'), (false, 'k'), (false, 'm')];

/// One picture of a gallery, or the place of one that is not there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tile {
    /// Unique within its gallery.
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<Picture>,
    /// One line under the picture.
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub state: TileState,
}

/// Rings that show a whole and its parts ([`Kind::Rings`]). A slice that has the same `id` in the next tree goes from where it was
/// to where it is, so opening one, and a whole that is still being counted, need nothing but the next tree. While the pointer is on
/// a slice the middle says that slice's `label` and `value` in place of its own; the plug-in is not told.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rings {
    /// In the middle: what the whole is, how much, and a small line under it. Each may be empty.
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub value: String,
    #[serde(default)]
    pub note: String,
    /// Each after the one it is in. Those in one stand in their order, from the top and clockwise for the first ring.
    #[serde(default)]
    pub slices: Vec<Slice>,
    /// The slice that is marked, or empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub chosen: String,
    /// The middle is a button that leads out to what this whole is in.
    #[serde(default, skip_serializing_if = "is_false")]
    pub back: bool,
    /// It is still being counted.
    #[serde(default, skip_serializing_if = "is_false")]
    pub busy: bool,
    /// The [`Kind::List`] of the tree whose rows are the same things by the same ids, or empty: the pointer on one of the two lights the
    /// other as well.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub list: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Slice {
    /// Unique in its rings.
    pub id: String,
    /// The place in `slices` of the one it is in, which is before it; none for one of the first ring.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub within: Option<u32>,
    /// How much of the whole way round, of [`WHOLE`]. Those in one are together no more than it; what is left stays empty.
    pub share: u32,
    pub label: String,
    #[serde(default)]
    pub value: String,
    /// One of [`HUES`] colours, which the host has. Those further out are paler.
    #[serde(default)]
    pub hue: u8,
    /// Many small things together: grey, and no button.
    #[serde(default, skip_serializing_if = "is_false")]
    pub rest: bool,
}

impl Rings {
    /// Each slice's ring, the first 1; none where the slices are not as they have to be.
    pub fn depths(&self) -> Option<Vec<usize>> {
        let mut depths = Vec::with_capacity(self.slices.len());
        let mut left: Vec<u32> = Vec::with_capacity(self.slices.len());
        let mut whole = WHOLE;
        for (i, slice) in self.slices.iter().enumerate() {
            let within = slice.within.map(|w| w as usize);
            let (depth, room) = match within {
                Some(w) if w < i => (depths[w] + 1, &mut left[w]),
                Some(_) => return None,
                None => (1, &mut whole),
            };
            *room = room.checked_sub(slice.share)?;
            if depth > MAX_RINGS_DEEP || slice.hue >= HUES {
                return None;
            }
            depths.push(depth);
            left.push(slice.share);
        }
        Some(depths)
    }
}

/// A place on a picture that is a button. The plug-in draws what is there; the host shows where the pointer and the keyboard
/// are. Its place is in parts of the picture's own width and height, from its top left corner, so it is the same however
/// large the picture is drawn.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Spot {
    /// Unique on its picture.
    pub id: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    /// The ellipse in this box, and not its corners.
    #[serde(default, skip_serializing_if = "is_false")]
    pub round: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TileState {
    #[default]
    Ready,
    /// Being made: something moves on it.
    Busy,
    /// It did not come: the label is in the warning colour.
    Failed,
}

/// Where a picture's bytes come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "source", rename_all = "snake_case")]
pub enum Picture {
    /// A file the person handed the plug-in (the host has its path and reads it itself).
    File { file: FileId },
    /// Encoded image bytes the plug-in sent with a `Picture` message.
    Sent { picture: PictureId },
}

/// What the person did to a component, named by the ids the plug-in gave, or in the input box.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Event {
    Clicked { id: String },
    /// A text field's value after an edit.
    Changed { id: String, value: String },
    /// Enter in a text field, with its value.
    Submitted { id: String, value: String },
    /// A slider's value. `done` is false while the person drags, and true once they let go and for each key. One that waits
    /// for a busy plug-in gives way to a newer one, so not every value on the way is told; the last always is.
    Slid { id: String, value: i32, done: bool },
    /// Files dropped on a drop zone. Each gets a [`FileId`] the plug-in reads it through; the host keeps the paths.
    Dropped { id: String, files: Vec<DroppedFile> },
    /// A row of a list, a small card of dials, or a switch.
    RowClicked { list: String, row: String },
    /// A button of a list's row, or of a dial, or a choice of a switch.
    RowButton { list: String, row: String, button: String },
    /// Another option of choice or select `id`, or the switch of switches `id` that an arrow key went to.
    Chosen { id: String, option: String },
    /// Toggle `id` is to be on, or off.
    Switched { id: String, on: bool },
    /// Action `action` of the actions `id`.
    Acted { id: String, action: String },
    /// A link in document `id`, by its address.
    LinkClicked { id: String, link: String },
    /// Tile `tile` of gallery `id`.
    TileClicked { id: String, tile: String },
    /// Spot `spot` of picture `id`.
    SpotClicked { id: String, spot: String },
    /// Slice `slice` of rings `id`.
    SliceClicked { id: String, slice: String },
    /// Enter in the input box, with the text there; and the Enter or click that opened the panel, when text followed the
    /// keyword. The same text was told as [`crate::protocol::ToPlugin::Input`] before.
    Entered { text: String },
    /// A key pressed in the input box over the plug-in's own window ([`Kind::Window`]) that the box has no use for: the arrows up
    /// and down, Page Up and Down, Enter, Tab, F1 to F24 and what is held with Ctrl or Alt and edits no text; on the empty box
    /// Left, Right, Home, End, Delete and Space too; and Esc and Backspace as `back` says. `key` is in lower case: `up`,
    /// `pagedown`, `enter`, `space`, `f5`, `l`. `held`: it repeats while it is held down. Every key while the tree says `keys`, and
    /// only then one with the Windows key, `win`.
    Key {
        key: String,
        #[serde(default, skip_serializing_if = "is_false")]
        ctrl: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        alt: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        shift: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        win: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        held: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DroppedFile {
    pub file: FileId,
    /// The file's name with its extension, without its folder.
    pub name: String,
    /// In bytes.
    pub size: u64,
    /// Where it is, for a plug-in that opens it itself. Absent for the rare path that is not Unicode, whose file is
    /// read through the host as every other can be.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

/// Why a tree is refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    /// More than [`MAX_NODES`] components.
    Nodes,
    /// Deeper than [`MAX_DEPTH`].
    Depth,
    /// An id that is not 1 to 64 of ASCII letters, digits, `.`, `_` and `-`.
    Id(String),
    /// A component id used twice, a row id used twice in one list, or a button id used twice on one row.
    Duplicate(String),
    /// A text longer than its limit or holding a control character other than a line break, on the component named.
    Text(String),
    /// A progress value outside 0 to 1 or not a number.
    Progress(String),
    /// A slider whose `min` is not under its `max`, whose `value` is outside them, whose `step` is under 1, whose `sounds`
    /// is over 100 or whose `unit` is longer than [`MAX_UNIT`] or more than one line.
    Slider(String),
    /// An extension that is not 1 to 16 of lower-case ASCII letters and digits, or too many of them.
    Accept(String),
    /// More rows than [`MAX_ROWS`], or more buttons on a row than [`MAX_ROW_BUTTONS`].
    Rows(String),
    /// A choice of no options or more than [`MAX_OPTIONS`] ([`MAX_SELECT`] for a select), or whose `chosen` is none of them.
    Choice(String),
    /// More tiles than [`MAX_TILES`], no columns or more than [`MAX_COLUMNS`], or a `chosen` that is none of the tiles.
    Gallery(String),
    /// A window of no handle, or one that is not the whole tree.
    Window(String),
    /// More spots than [`MAX_SPOTS`], or one that has no size or is not wholly on its picture.
    Spots(String),
    /// More slices than [`MAX_SLICES`] in it and those before it, or more rings than [`MAX_RINGS_DEEP`], one that is in a later one, more in one than there is of it, a
    /// colour there is not, or a `chosen` or a `list` that is not there.
    Rings(String),
    /// No dials or more than [`MAX_DIALS`]; more than [`MAX_SMALL_DIALS`] small ones, or one with a button; one with more rings, lines or buttons than it may have, a ring over 100, or a
    /// button with a glow that does not fit ([`Glow::fits`]).
    Dials(String),
    /// No switches or more than [`MAX_SWITCHES`]; one but the first with a number or a choice; more than [`MAX_SWITCH_CHOICES`]; a number without
    /// choices; more than 100 left; or an `at` that is none of them that can be pressed.
    Switches(String),
    /// A text area of no lines or more than [`MAX_LINES`].
    Lines(String),
    /// A second [`Kind::Chat`], one whose `who`, `model`, rows or turns name what is not there or is of another kind, one
    /// thing named for two parts, or faces that are not one for each option.
    Chat(String),
    /// A second [`Kind::Ticket`] or one beside a [`Kind::Chat`], one that names what is not there or is of another kind, or one
    /// thing named for two parts.
    Ticket(String),
    /// No actions or more than [`MAX_ACTIONS`], a second [`Kind::Actions`], a shortcut that is none, or one given twice.
    Actions(String),
}

/// An id as a plug-in writes it.
pub fn is_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= MAX_ID && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_' || b == b'-')
}

/// An extension a drop zone names: 1 to 16 of `a-z` and `0-9`, no dot.
pub fn is_extension(s: &str) -> bool {
    (1..=16).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

/// Ids as a plug-in writes them, none twice.
fn unique<'a>(ids: impl Iterator<Item = &'a str>) -> Result<(), Fault> {
    let mut seen: Vec<&str> = Vec::new();
    for id in ids {
        if !is_id(id) {
            return Err(Fault::Id(id.into()));
        }
        if seen.contains(&id) {
            return Err(Fault::Duplicate(id.into()));
        }
        seen.push(id);
    }
    Ok(())
}

fn text_ok(s: &str, max: usize) -> bool {
    s.chars().count() <= max && !s.chars().any(|c| c.is_control() && c != '\n')
}

impl Tree {
    /// Whether the panel is a window of the plug-in's own.
    pub fn is_window(&self) -> bool {
        matches!(self.root.kind, Kind::Window { .. })
    }

    /// Whether slider `id` is there, enabled, and reaches `value`. What the person set on an older tree counts no more
    /// otherwise. By its range alone: a number between two steps is a slider's too, for a tree may say one and the keys go
    /// on from there.
    pub fn slides_to(&self, id: &str, value: i32) -> bool {
        matches!(self.find(id).map(|n| &n.kind), Some(Kind::Slider { min, max, enabled: true, .. }) if (min..=max).contains(&&value))
    }

    /// Whether choice or select `id` is there, enabled, and has `option`, or `option` is a switch of switches `id` that can be pressed.
    pub fn offers(&self, id: &str, option: &str) -> bool {
        self.switch(id, option).is_some() || matches!(self.find(id).map(|n| &n.kind), Some(Kind::Choice { options, enabled: true, .. } | Kind::Select { options, enabled: true, .. }) if options.iter().any(|o| o.id == option))
    }

    /// Whether `id` is there and a text is typed in it: a text field or a text area.
    pub fn takes_text(&self, id: &str) -> bool {
        matches!(self.find(id).map(|n| &n.kind), Some(Kind::TextField { .. } | Kind::TextArea { .. }))
    }

    /// Whether `value` can have been typed in `id`: no line break in a text field, which a text area may have been before it.
    pub fn takes_value(&self, id: &str, value: &str) -> bool {
        match self.find(id).map(|n| &n.kind) {
            Some(Kind::TextArea { .. }) => true,
            Some(Kind::TextField { .. }) => !value.contains('\n'),
            _ => false,
        }
    }

    /// Whether toggle `id` is there and enabled.
    pub fn switches(&self, id: &str) -> bool {
        matches!(self.find(id).map(|n| &n.kind), Some(Kind::Toggle { enabled: true, .. }))
    }

    /// The panel's actions and the id of their component.
    pub fn actions(&self) -> Option<(&str, &[Action])> {
        self.root.actions()
    }

    /// The panel's actions but the one for Esc, enabled or not: the first is the main one, and all are in the menu. None without any.
    pub fn listed_actions(&self) -> Option<(&str, Vec<&Action>)> {
        let (id, all) = self.actions()?;
        let listed: Vec<&Action> = all.iter().filter(|a| a.shortcut != ESC).collect();
        (!listed.is_empty()).then_some((id, listed))
    }

    /// The action that Ctrl+Enter does, and Enter in the input box, enabled or not. None where the keys are the plug-in's own window's.
    pub fn first_action(&self) -> Option<(&str, &Action)> {
        let (id, listed) = self.listed_actions().filter(|_| !self.is_window())?;
        Some((id, *listed.first()?))
    }

    /// What Esc does in place of closing the panel, with the id of the panel's actions. None while it is not enabled.
    pub fn esc_action(&self) -> Option<(&str, &Action)> {
        let (id, all) = self.actions()?;
        all.iter().find(|a| a.shortcut == ESC && a.enabled).map(|a| (id, a))
    }

    /// Whether `id` is the panel's actions and has `action`, enabled.
    pub fn acts(&self, id: &str, action: &str) -> bool {
        self.actions().is_some_and(|(at, actions)| at == id && actions.iter().any(|a| a.id == action && a.enabled))
    }

    /// Whether document `id` is there and has a link to `address`.
    pub fn links_to(&self, id: &str, address: &str) -> bool {
        matches!(self.find(id).map(|n| &n.kind), Some(Kind::Document { text }) if document::links_to(&document::parse(text), address))
    }

    /// Whether gallery `id` is there and has `tile`.
    pub fn has_tile(&self, id: &str, tile: &str) -> bool {
        matches!(self.find(id).map(|n| &n.kind), Some(Kind::Gallery { tiles, .. }) if tiles.iter().any(|t| t.id == tile))
    }

    /// Whether dials `id` are there and `dial` of them has `button`, enabled.
    pub fn dial_has(&self, id: &str, dial: &str, button: &str) -> bool {
        matches!(self.find(id).map(|n| &n.kind), Some(Kind::Dials { dials, .. }) if dials.iter().any(|d| d.id == dial && d.buttons.iter().any(|b| b.id == button && b.enabled)))
    }

    /// Whether dials `id` are there with the small card `dial`.
    pub fn small_dial(&self, id: &str, dial: &str) -> bool {
        matches!(self.find(id).map(|n| &n.kind), Some(Kind::Dials { rest, .. }) if rest.iter().any(|d| d.id == dial))
    }

    /// Switch `switch` of switches `id`, if it is there and can be pressed.
    fn switch(&self, id: &str, switch: &str) -> Option<&Switch> {
        match self.find(id).map(|n| &n.kind) {
            Some(Kind::Switches { switches, .. }) => switches.iter().find(|s| s.id == switch && s.enabled),
            _ => None,
        }
    }

    /// What the empty input box says over this tree: the hint of its first switches, or nothing.
    pub fn box_hint(&self) -> &str {
        fn of(node: &Node) -> Option<&str> {
            match &node.kind {
                Kind::Column { children } | Kind::Row { children } => children.iter().find_map(of),
                Kind::Switches { hint, .. } => Some(hint),
                _ => None,
            }
        }
        of(&self.root).unwrap_or_default()
    }

    /// Whether `id` has a card `card` that is a button as a whole: small dials and switches are.
    pub fn is_card(&self, id: &str, card: &str) -> bool {
        self.small_dial(id, card) || self.switch(id, card).is_some()
    }

    /// Whether `id` has a card `card` with `button` on it, enabled: a dial's button or a switch's choice.
    pub fn card_has(&self, id: &str, card: &str, button: &str) -> bool {
        self.dial_has(id, card, button) || self.switch(id, card).is_some_and(|s| s.choices.iter().any(|c| c.id == button))
    }

    /// Whether picture `id` is there and has `spot`.
    pub fn has_spot(&self, id: &str, spot: &str) -> bool {
        matches!(self.find(id).map(|n| &n.kind), Some(Kind::Picture { spots, .. }) if spots.iter().any(|s| s.id == spot))
    }

    /// Whether rings `id` are there and `slice` of them can be pressed.
    pub fn has_slice(&self, id: &str, slice: &str) -> bool {
        matches!(self.find(id).map(|n| &n.kind), Some(Kind::Rings(r)) if r.slices.iter().any(|s| s.id == slice && !s.rest))
    }

    /// Whether `id` are rings whose middle leads back.
    pub fn leads_back(&self, id: &str) -> bool {
        matches!(self.find(id).map(|n| &n.kind), Some(Kind::Rings(r)) if r.back)
    }

    /// The shape check: counts, depth, ids and texts within their limits. Nothing about meaning.
    pub fn check(&self) -> Result<(), Fault> {
        let mut seen = Vec::new();
        let mut count = 0usize;
        self.root.check(1, &mut seen, &mut count)?;
        self.rings_fit(&self.root, &mut 0)?;
        let mut bars = Vec::new();
        self.root.bars(&mut bars);
        if let Some(second) = bars.get(1) {
            return Err(Fault::Actions((*second).into()));
        }
        let mut chats = Vec::new();
        self.root.chats(&mut chats);
        match chats[..] {
            [] => {}
            [(_, chat)] if self.has_parts(chat) => {}
            [(id, _), ..] => return Err(Fault::Chat(id.into())),
        }
        let mut tickets = Vec::new();
        self.root.tickets(&mut tickets);
        match tickets[..] {
            [] => Ok(()),
            [(_, ticket)] if chats.is_empty() && self.is_ticket(ticket) => Ok(()),
            [(id, _), ..] => Err(Fault::Ticket(id.into())),
        }
    }

    /// Each names a list there is, and all of them together have no more slices than one may.
    fn rings_fit(&self, node: &Node, slices: &mut usize) -> Result<(), Fault> {
        match &node.kind {
            Kind::Column { children } | Kind::Row { children } => children.iter().try_for_each(|c| self.rings_fit(c, slices)),
            Kind::Rings(r) => {
                *slices += r.slices.len();
                let named = r.list.is_empty() || matches!(self.find(&r.list).map(|n| &n.kind), Some(Kind::List { .. }));
                (named && *slices <= MAX_SLICES).then_some(()).ok_or_else(|| Fault::Rings(node.id.clone()))
            }
            _ => Ok(()),
        }
    }

    /// The ticket this panel is, if it is one.
    pub fn ticket(&self) -> Option<&Ticket> {
        let mut tickets = Vec::new();
        self.root.tickets(&mut tickets);
        tickets.first().map(|(_, ticket)| *ticket)
    }

    /// Whether all that a ticket names is there, and once.
    fn is_ticket(&self, ticket: &Ticket) -> bool {
        let Kind::Column { children } = &self.root.kind else { return false };
        let kind = |id: &str| children.iter().find(|n| n.id == id).map(|n| &n.kind);
        let part = |id: &String| kind(id).is_some_and(|k| !matches!(k, Kind::Ticket(_) | Kind::Actions { .. } | Kind::DropZone { .. }));
        let waits = |id: &String| matches!(kind(id), Some(Kind::Text { .. } | Kind::Button { .. }));
        let rows: &[ListRow] = match kind(&ticket.kept) {
            Some(Kind::List { rows }) => rows,
            _ if ticket.kept.is_empty() => &[],
            _ => return false,
        };
        let row = |id: &String| rows.iter().any(|r| r.id == *id);
        let some = |ids: &[String]| ids.len() <= rows.len() && ids.iter().all(row);
        let mut named: Vec<&String> = [&ticket.paper, &ticket.stub, &ticket.next].into_iter().flatten().collect();
        named.extend(Some(&ticket.kept).filter(|k| !k.is_empty()));
        let many = named.len();
        let there = many <= MAX_NODES && named.iter().all(|id| part(id)) && ticket.next.iter().all(waits);
        named.sort_unstable();
        named.dedup();
        there && named.len() == many && some(&ticket.soon) && some(&ticket.over)
    }

    /// The talk this panel is, if it is one.
    pub fn chat(&self) -> Option<&Chat> {
        let mut chats = Vec::new();
        self.root.chats(&mut chats);
        chats.first().map(|(_, chat)| *chat)
    }

    /// Whether all that a talk names is there, and once: the parts in the column that is the talk, and the rows in the list at
    /// its side. Without such a list it names no rows.
    fn has_parts(&self, chat: &Chat) -> bool {
        let (beside, column) = match &self.root.kind {
            Kind::Row { children } => match &children[..] {
                [Node { kind: Kind::List { rows }, .. }, Node { kind: Kind::Column { children }, .. }] => (&rows[..], children),
                _ => (&[][..], children),
            },
            Kind::Column { children } => (&[][..], children),
            _ => return false,
        };
        let kind = |id: &str| column.iter().find(|n| n.id == id).map(|n| &n.kind);
        let Some(Kind::Choice { options, .. }) = kind(&chat.who) else { return false };
        let faces = chat.faces.len() == options.len() && options.iter().zip(&chat.faces).all(|(o, f)| o.id == f.option);
        let model = chat.model.is_empty() || matches!(kind(&chat.model), Some(Kind::Select { .. }));
        let rows: Vec<&str> = beside.iter().map(|r| r.id.as_str()).collect();
        let row = |id: &str| rows.contains(&id);
        let named = chat.groups.len() <= MAX_GROUPS && chat.groups.iter().all(|g| row(&g.from) && text_ok(&g.label, MAX_TEXT));
        let mut at = 0;
        let in_order = chat.groups.iter().all(|g| {
            let next = rows[at..].iter().position(|r| *r == g.from);
            at += next.map_or(0, |n| n + 1);
            next.is_some()
        });
        let waiting = chat.waiting.len() <= rows.len() && chat.waiting.iter().all(|r| row(r)) && (chat.open.is_empty() || row(&chat.open));
        let mut parts: Vec<&str> = Vec::new();
        for turn in &chat.turns {
            if !turn.question.is_empty() && !matches!(kind(&turn.question), Some(Kind::Text { .. })) {
                return false;
            }
            parts.extend(Some(turn.question.as_str()).filter(|q| !q.is_empty()));
            parts.extend(turn.answer.iter().map(String::as_str));
        }
        parts.push(&chat.who);
        parts.extend(Some(chat.model.as_str()).filter(|m| !m.is_empty()));
        let many = parts.len();
        let there = many <= MAX_NODES && parts.iter().all(|p| kind(p).is_some_and(|k| !matches!(k, Kind::Chat(_) | Kind::Actions { .. })));
        parts.sort_unstable();
        parts.dedup();
        faces && model && named && in_order && waiting && there && parts.len() == many
    }

    /// The component with this id, if any.
    pub fn find(&self, id: &str) -> Option<&Node> {
        self.root.find(id)
    }
}

impl Node {
    fn check(&self, depth: usize, seen: &mut Vec<String>, count: &mut usize) -> Result<(), Fault> {
        *count += 1;
        if *count > MAX_NODES {
            return Err(Fault::Nodes);
        }
        if depth > MAX_DEPTH {
            return Err(Fault::Depth);
        }
        if !is_id(&self.id) {
            return Err(Fault::Id(self.id.clone()));
        }
        if seen.contains(&self.id) {
            return Err(Fault::Duplicate(self.id.clone()));
        }
        seen.push(self.id.clone());
        let text = |s: &str, max: usize| text_ok(s, max).then_some(()).ok_or_else(|| Fault::Text(self.id.clone()));
        match &self.kind {
            Kind::Column { children } | Kind::Row { children } => {
                for child in children {
                    child.check(depth + 1, seen, count)?;
                }
            }
            Kind::Text { text: t, .. } => text(t, MAX_TEXT)?,
            Kind::Button { label, .. } => text(label, MAX_TEXT)?,
            Kind::TextField { value, placeholder, .. } => {
                text(value, MAX_VALUE)?;
                text(placeholder, MAX_TEXT)?;
                if value.contains('\n') || placeholder.contains('\n') {
                    return Err(Fault::Text(self.id.clone()));
                }
            }
            Kind::DropZone { label, accept, .. } => {
                text(label, MAX_TEXT)?;
                if accept.len() > MAX_ACCEPT {
                    return Err(Fault::Accept(accept[MAX_ACCEPT].clone()));
                }
                if let Some(bad) = accept.iter().enumerate().find(|(i, e)| !is_extension(e) || accept[..*i].contains(e)) {
                    return Err(Fault::Accept(bad.1.clone()));
                }
            }
            Kind::List { rows } => {
                if rows.len() > MAX_ROWS {
                    return Err(Fault::Rows(self.id.clone()));
                }
                let mut row_ids: Vec<&str> = Vec::with_capacity(rows.len());
                for row in rows {
                    if !is_id(&row.id) {
                        return Err(Fault::Id(row.id.clone()));
                    }
                    if row_ids.contains(&row.id.as_str()) {
                        return Err(Fault::Duplicate(row.id.clone()));
                    }
                    row_ids.push(&row.id);
                    text(&row.title, MAX_TEXT)?;
                    text(&row.subtitle, MAX_TEXT)?;
                    text(&row.right, MAX_TEXT)?;
                    if row.buttons.len() > MAX_ROW_BUTTONS {
                        return Err(Fault::Rows(self.id.clone()));
                    }
                    for (i, b) in row.buttons.iter().enumerate() {
                        if !is_id(&b.id) {
                            return Err(Fault::Id(b.id.clone()));
                        }
                        if row.buttons[..i].iter().any(|o| o.id == b.id) {
                            return Err(Fault::Duplicate(b.id.clone()));
                        }
                        text(&b.label, MAX_TEXT)?;
                    }
                }
            }
            Kind::Progress { value } => {
                if let Some(v) = value {
                    if !(0.0..=1.0).contains(v) {
                        return Err(Fault::Progress(self.id.clone()));
                    }
                }
            }
            Kind::Slider { value, min, max, step, unit, sounds, .. } => {
                if sounds.is_some_and(|s| s > 100) || min >= max || !(min..=max).contains(&value) || *step < 1 || !text_ok(unit, MAX_UNIT) || unit.contains(['\n', '\u{2028}', '\u{2029}']) {
                    return Err(Fault::Slider(self.id.clone()));
                }
            }
            Kind::Toggle { label, .. } => text(label, MAX_TEXT)?,
            Kind::Rings(r) => {
                for t in [&r.title, &r.value, &r.note] {
                    text(t, MAX_TEXT)?;
                }
                let mut ids = std::collections::HashSet::new();
                for slice in &r.slices {
                    if !is_id(&slice.id) {
                        return Err(Fault::Id(slice.id.clone()));
                    }
                    if !ids.insert(slice.id.as_str()) {
                        return Err(Fault::Duplicate(slice.id.clone()));
                    }
                    text(&slice.label, MAX_TEXT)?;
                    text(&slice.value, MAX_TEXT)?;
                }
                if r.slices.len() > MAX_SLICES || r.depths().is_none() || !(r.chosen.is_empty() || ids.contains(r.chosen.as_str())) {
                    return Err(Fault::Rings(self.id.clone()));
                }
            }
            Kind::TextArea { value, placeholder, lines } => {
                text(value, MAX_VALUE)?;
                text(placeholder, MAX_TEXT)?;
                if !(1..=MAX_LINES).contains(lines) {
                    return Err(Fault::Lines(self.id.clone()));
                }
            }
            Kind::Document { text: t } => {
                text(t, MAX_DOCUMENT)?;
                *count += document::parse(t).len();
                if *count > MAX_NODES {
                    return Err(Fault::Nodes);
                }
            }
            Kind::Actions { actions } => {
                if !(1..=MAX_ACTIONS).contains(&actions.len()) {
                    return Err(Fault::Actions(self.id.clone()));
                }
                unique(actions.iter().map(|a| a.id.as_str()))?;
                actions.iter().try_for_each(|a| text(&a.label, MAX_TEXT))?;
                let keys: Vec<&str> = actions.iter().map(|a| a.shortcut.as_str()).filter(|k| !k.is_empty()).collect();
                if keys.iter().enumerate().any(|(i, k)| *k != ESC && shortcut(k).is_none() || keys[..i].contains(k)) {
                    return Err(Fault::Actions(self.id.clone()));
                }
            }
            Kind::Choice { label, options, chosen, .. } | Kind::Select { label, options, chosen, .. } => {
                text(label, MAX_TEXT)?;
                let most = if let Kind::Select { placeholder, .. } = &self.kind {
                    text(placeholder, MAX_TEXT)?;
                    MAX_SELECT
                } else {
                    MAX_OPTIONS
                };
                if !(1..=most).contains(&options.len()) {
                    return Err(Fault::Choice(self.id.clone()));
                }
                unique(options.iter().map(|o| o.id.as_str()))?;
                options.iter().try_for_each(|o| text(&o.label, MAX_TEXT))?;
                if !chosen.is_empty() && !options.iter().any(|o| o.id == *chosen) {
                    return Err(Fault::Choice(self.id.clone()));
                }
            }
            Kind::Gallery { tiles, columns, chosen } => {
                if tiles.len() > MAX_TILES || !(1..=MAX_COLUMNS).contains(columns) {
                    return Err(Fault::Gallery(self.id.clone()));
                }
                unique(tiles.iter().map(|t| t.id.as_str()))?;
                tiles.iter().try_for_each(|t| text(&t.label, MAX_TEXT))?;
                if !chosen.is_empty() && !tiles.iter().any(|t| t.id == *chosen) {
                    return Err(Fault::Gallery(self.id.clone()));
                }
            }
            Kind::Dials { dials, rest, .. } => {
                unique(dials.iter().chain(rest).map(|d| d.id.as_str()))?;
                for d in dials.iter().chain(rest) {
                    unique(d.buttons.iter().map(|b| b.id.as_str()))?;
                    let lines = d.lines.iter().flat_map(|l| [&l.left, &l.right]);
                    let texts = [&d.title, &d.subtitle, &d.value, &d.unit, &d.label, &d.note, &d.foot].into_iter().chain(lines);
                    texts.chain(d.buttons.iter().map(|b| &b.label)).try_for_each(|t| text(t, MAX_TEXT))?;
                }
                let fits = |d: &Dial| {
                    d.rings.len() <= MAX_RINGS && d.rings.iter().all(|r| r.fits()) && d.lines.len() <= MAX_DIAL_LINES && d.buttons.len() <= MAX_DIAL_BUTTONS && d.buttons.iter().all(|b| b.glow.is_none_or(|g| g.fits()))
                };
                let small = rest.len() <= MAX_SMALL_DIALS && rest.iter().all(|d| d.buttons.is_empty());
                if !(1..=MAX_DIALS).contains(&dials.len()) || !small || !dials.iter().chain(rest).all(fits) {
                    return Err(Fault::Dials(self.id.clone()));
                }
            }
            Kind::Switches { switches, at, hint } => {
                text(hint, MAX_TEXT)?;
                unique(switches.iter().map(|s| s.id.as_str()))?;
                for s in switches {
                    unique(s.choices.iter().map(|c| c.id.as_str()))?;
                    [&s.title, &s.note, &s.value, &s.unit].into_iter().chain(s.choices.iter().map(|c| &c.label)).try_for_each(|t| text(t, MAX_TEXT))?;
                }
                let plain = |s: &Switch| s.choices.is_empty() && s.value.is_empty() && s.unit.is_empty();
                let first = |s: &Switch| plain(s) || (1..=MAX_SWITCH_CHOICES).contains(&s.choices.len());
                let many = (1..=MAX_SWITCHES).contains(&switches.len()) && switches.iter().take(1).all(first) && switches.iter().skip(1).all(plain);
                if !many || switches.iter().any(|s| s.left.is_some_and(|l| l > 100)) || !at.is_empty() && !switches.iter().any(|s| s.id == *at && s.enabled) {
                    return Err(Fault::Switches(self.id.clone()));
                }
            }
            Kind::Picture { caption, spots, .. } => {
                text(caption, MAX_TEXT)?;
                unique(spots.iter().map(|s| s.id.as_str()))?;
                // What is not a number is in no range. It begins on the picture: a sum loses a length that is next to none.
                let fits = |from: f32, long: f32| (0.0..1.0).contains(&from) && long > 0.0 && from + long <= 1.0;
                if spots.len() > MAX_SPOTS || !spots.iter().all(|s| fits(s.x, s.width) && fits(s.y, s.height)) {
                    return Err(Fault::Spots(self.id.clone()));
                }
            }
            Kind::Window { window, action, .. } => {
                if *window == 0 || depth > 1 {
                    return Err(Fault::Window(self.id.clone()));
                }
                if let Some(action) = action {
                    unique([action.id.as_str()].into_iter())?;
                    text(&action.label, MAX_TEXT)?;
                    if !action.shortcut.is_empty() {
                        return Err(Fault::Actions(self.id.clone()));
                    }
                }
            }
            // What it names is looked at once the whole tree has passed ([`Tree::check`]).
            Kind::Chat(_) | Kind::Ticket(_) | Kind::Icon { .. } | Kind::Divider | Kind::Unknown => {}
        }
        Ok(())
    }

    /// The ids of every [`Kind::Actions`] here, of which a tree has one at most.
    fn bars<'a>(&'a self, out: &mut Vec<&'a str>) {
        match &self.kind {
            Kind::Column { children } | Kind::Row { children } => children.iter().for_each(|c| c.bars(out)),
            Kind::Actions { .. } => out.push(&self.id),
            _ => {}
        }
    }

    fn chats<'a>(&'a self, out: &mut Vec<(&'a str, &'a Chat)>) {
        match &self.kind {
            Kind::Column { children } | Kind::Row { children } => children.iter().for_each(|c| c.chats(out)),
            Kind::Chat(chat) => out.push((&self.id, chat)),
            _ => {}
        }
    }

    fn tickets<'a>(&'a self, out: &mut Vec<(&'a str, &'a Ticket)>) {
        match &self.kind {
            Kind::Column { children } | Kind::Row { children } => children.iter().for_each(|c| c.tickets(out)),
            Kind::Ticket(ticket) => out.push((&self.id, ticket)),
            _ => {}
        }
    }

    fn actions(&self) -> Option<(&str, &[Action])> {
        match &self.kind {
            Kind::Column { children } | Kind::Row { children } => children.iter().find_map(Node::actions),
            Kind::Actions { actions } => Some((&self.id, actions)),
            Kind::Window { action: Some(action), .. } => Some((&self.id, std::slice::from_ref(action))),
            _ => None,
        }
    }

    fn find(&self, id: &str) -> Option<&Node> {
        if self.id == id {
            return Some(self);
        }
        match &self.kind {
            Kind::Column { children } | Kind::Row { children } => children.iter().find_map(|c| c.find(id)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{GlowLook, MAX_GLOW};

    fn node(id: &str, kind: Kind) -> Node {
        Node { id: id.into(), kind }
    }

    fn column(id: &str, children: Vec<Node>) -> Node {
        node(id, Kind::Column { children })
    }

    /// A talk with two, one question in it.
    fn talk() -> Tree {
        let option = |id: &str| RowButton { id: id.into(), label: id.into() };
        let row = |id: &str| ListRow { id: id.into(), icon: None, title: id.into(), subtitle: String::new(), right: String::new(), buttons: vec![] };
        let colours = ChatColours { ground: [255; 3], lights: [[255; 3]; 4], edge: [[0; 3]; 4] };
        let face = |id: &str| ChatFace { option: id.into(), picture: None, colours };
        let chat = Chat {
            who: "who".into(),
            faces: vec![face("a"), face("b")],
            model: "model".into(),
            groups: vec![ChatGroup { from: "1".into(), label: "今天".into() }, ChatGroup { from: "2".into(), label: "更早".into() }],
            open: "1".into(),
            waiting: vec!["2".into()],
            turns: vec![ChatTurn { question: "q".into(), answer: vec!["d".into()] }],
            ..Chat::default()
        };
        let main = column(
            "main",
            vec![
                node("who", Kind::Choice { label: String::new(), options: vec![option("a"), option("b")], chosen: "a".into(), enabled: true, arrows: true }),
                node("model", Kind::Select { label: String::new(), options: vec![option("m")], chosen: "m".into(), placeholder: String::new(), enabled: true }),
                node("q", Kind::Text { text: "?".into(), style: TextStyle::Body }),
                node("d", Kind::Document { text: "!".into() }),
                node("other", Kind::List { rows: vec![row("inside")] }),
                node("chat", Kind::Chat(Box::new(chat))),
            ],
        );
        Tree { root: node("root", Kind::Row { children: vec![node("talks", Kind::List { rows: vec![row("new"), row("1"), row("2")] }), main] }) }
    }

    fn chat_of(tree: &mut Tree) -> &mut Chat {
        let Kind::Row { children } = &mut tree.root.kind else { unreachable!() };
        let Kind::Column { children } = &mut children[1].kind else { unreachable!() };
        let Some(Kind::Chat(chat)) = children.last_mut().map(|n| &mut n.kind) else { unreachable!() };
        chat
    }

    #[test]
    fn a_talk_names_parts_that_are_there() {
        assert_eq!(talk().check(), Ok(()));
        assert_eq!(talk().chat().map(|c| c.who.as_str()), Some("who"));
        let bad: [fn(&mut Chat); 16] = [
            |c| c.who = "q".into(),
            |c| c.model = "who".into(),
            |c| c.model = "gone".into(),
            |c| c.faces.reverse(),
            |c| c.faces.truncate(1),
            |c| c.groups.reverse(),
            |c| c.groups[0].from = "3".into(),
            |c| c.open = "3".into(),
            |c| c.waiting = vec!["3".into()],
            |c| c.turns[0].question = "d".into(),
            |c| c.turns[0].answer = vec!["gone".into()],
            |c| c.turns[0].answer.push(String::new()),
            |c| c.turns[0].answer = vec!["talks".into()],
            |c| c.turns[0].answer = vec!["main".into()],
            |c| c.open = "inside".into(),
            |c| c.turns[0].answer = vec!["d".into(), "d".into()],
        ];
        for (i, change) in bad.iter().enumerate() {
            let mut tree = talk();
            change(chat_of(&mut tree));
            assert_eq!(tree.check(), Err(Fault::Chat("chat".into())), "{i}");
        }
        // Without a list at its side it names no rows, though a list in it has them.
        let alone = |change: fn(&mut Chat)| {
            let mut tree = talk();
            let chat = chat_of(&mut tree);
            (chat.groups, chat.open, chat.waiting) = (Vec::new(), String::new(), Vec::new());
            change(chat);
            let Kind::Row { children } = &mut tree.root.kind else { unreachable!() };
            tree.root = children.remove(1);
            tree.check()
        };
        assert_eq!(alone(|_| {}), Ok(()));
        let named: [fn(&mut Chat); 3] = [|c| c.open = "inside".into(), |c| c.waiting = vec!["inside".into()], |c| c.groups = vec![ChatGroup { from: "inside".into(), label: "x".into() }]];
        for (i, change) in named.into_iter().enumerate() {
            assert_eq!(alone(change), Err(Fault::Chat("chat".into())), "{i}");
        }
        let mut two = talk();
        let chat = chat_of(&mut two).clone();
        two.root = column("all", vec![two.root, node("second", Kind::Chat(Box::new(chat)))]);
        assert_eq!(two.check(), Err(Fault::Chat("chat".into())));
    }

    /// A ticket with one that waits, and two stubs of others.
    fn ticket() -> Tree {
        let row = |id: &str| ListRow { id: id.into(), icon: None, title: id.into(), subtitle: String::new(), right: String::new(), buttons: vec![] };
        let text = |id: &str| node(id, Kind::Text { text: id.into(), style: TextStyle::Body });
        let button = |id: &str| node(id, Kind::Button { label: id.into(), enabled: true, strong: false });
        let names = |ids: &[&str]| ids.iter().map(|id| id.to_string()).collect();
        let parts = Ticket { paper: names(&["title", "bars"]), stub: names(&["go"]), next: names(&["waits", "drop-it"]), kept: "made".into(), soon: names(&["1"]), over: names(&["2"]), ..Ticket::default() };
        let children = vec![
            text("title"),
            node("bars", Kind::Progress { value: Some(0.5) }),
            button("go"),
            text("waits"),
            button("drop-it"),
            text("between"),
            node("files", Kind::DropZone { label: String::new(), accept: vec![], multiple: true, slim: true }),
            node("made", Kind::List { rows: vec![row("1"), row("2")] }),
            node("inside", Kind::Row { children: vec![text("deep")] }),
            node("ticket", Kind::Ticket(Box::new(parts))),
        ];
        Tree { root: column("root", children) }
    }

    #[test]
    fn a_ticket_names_parts_that_are_there() {
        fn of(tree: &mut Tree) -> &mut Ticket {
            let Kind::Column { children } = &mut tree.root.kind else { unreachable!() };
            let Some(Kind::Ticket(ticket)) = children.last_mut().map(|n| &mut n.kind) else { unreachable!() };
            ticket
        }
        assert_eq!(ticket().check(), Ok(()));
        assert_eq!(ticket().ticket().map(|t| t.kept.as_str()), Some("made"));
        let good: [fn(&mut Ticket); 2] = [|t| *t = Ticket::default(), |t| *t = Ticket { kept: "made".into(), ..Ticket::default() }];
        for change in good {
            let mut tree = ticket();
            change(of(&mut tree));
            assert_eq!(tree.check(), Ok(()));
        }
        let bad: [fn(&mut Ticket); 11] = [
            |t| t.paper[0] = "gone".into(),
            |t| t.paper[0] = "deep".into(),
            |t| t.paper[0] = "files".into(),
            |t| t.paper[0] = String::new(),
            |t| t.stub[0] = "ticket".into(),
            |t| t.stub[0] = "title".into(),
            |t| t.next[0] = "inside".into(),
            |t| t.kept = "title".into(),
            |t| t.kept = "between".into(),
            |t| t.soon[0] = "3".into(),
            |t| t.kept.clear(),
        ];
        for (i, change) in bad.iter().enumerate() {
            let mut tree = ticket();
            change(of(&mut tree));
            assert_eq!(tree.check(), Err(Fault::Ticket("ticket".into())), "{i}");
        }
        let mut two = ticket();
        let Kind::Column { children } = &mut two.root.kind else { unreachable!() };
        children.push(node("second", Kind::Ticket(Box::default())));
        assert_eq!(two.check(), Err(Fault::Ticket("ticket".into())));
        // Nor is it one deeper in the tree, or beside a talk.
        let deep = Tree { root: column("all", vec![ticket().root]) };
        assert_eq!(deep.check(), Err(Fault::Ticket("ticket".into())));
        let mut beside = talk();
        let Kind::Row { children } = &mut beside.root.kind else { unreachable!() };
        let Kind::Column { children } = &mut children[1].kind else { unreachable!() };
        children.push(node("ticket", Kind::Ticket(Box::default())));
        assert_eq!(beside.check(), Err(Fault::Ticket("ticket".into())));
    }

    fn panel() -> Tree {
        Tree {
            root: column(
                "root",
                vec![
                    node("title", Kind::Text { text: "Echo".into(), style: TextStyle::Title }),
                    node("drop", Kind::DropZone { label: "拖图片到这里".into(), accept: vec!["png".into(), "jpg".into()], multiple: true, slim: false }),
                    node(
                        "files",
                        Kind::List {
                            rows: vec![ListRow {
                                id: "f1".into(),
                                icon: Some(Picture::File { file: FileId(1) }),
                                title: "a.png".into(),
                                subtitle: "1.2 MB".into(),
                                right: "done".into(),
                                buttons: vec![RowButton { id: "remove".into(), label: "移除".into() }],
                            }],
                        },
                    ),
                    node("progress", Kind::Progress { value: Some(0.5) }),
                    node("sep", Kind::Divider),
                    node("row", Kind::Row { children: vec![node("name", Kind::TextField { value: "x".into(), placeholder: "名称".into(), masked: false }), node("go", Kind::Button { label: "开始".into(), enabled: true, strong: false })] }),
                    node("preview", Kind::Picture { picture: Picture::Sent { picture: PictureId(7) }, caption: String::new(), large: false, spots: vec![] }),
                    node("logo", Kind::Icon { picture: Picture::Sent { picture: PictureId(8) } }),
                ],
            ),
        }
    }

    #[test]
    fn a_panel_passes_and_round_trips_through_json() {
        let t = panel();
        assert_eq!(t.check(), Ok(()));
        let text = serde_json::to_string(&t).unwrap();
        assert_eq!(serde_json::from_str::<Tree>(&text).unwrap(), t);
        assert!(t.find("go").is_some());
        assert!(t.find("f1").is_none(), "rows are not components");
    }

    #[test]
    fn the_json_names_kinds_and_defaults_the_optional_fields() {
        let text = r#"{"root":{"id":"r","kind":"column","children":[
            {"id":"t","kind":"text","text":"hi"},
            {"id":"b","kind":"button","label":"go"},
            {"id":"o","kind":"button","label":"on","enabled":false,"strong":true},
            {"id":"f","kind":"text_field"},
            {"id":"d","kind":"drop_zone","label":"drop"},
            {"id":"l","kind":"list","rows":[{"id":"x","title":"X"}]},
            {"id":"p","kind":"progress"},
            {"id":"n","kind":"slider","value":40},
            {"id":"i","kind":"picture","picture":{"source":"file","file":3}},
            {"id":"s","kind":"divider"}]}}"#;
        let t: Tree = serde_json::from_str(text).unwrap();
        assert_eq!(t.check(), Ok(()));
        assert_eq!(t.find("t").unwrap().kind, Kind::Text { text: "hi".into(), style: TextStyle::Body });
        assert_eq!(t.find("b").unwrap().kind, Kind::Button { label: "go".into(), enabled: true, strong: false });
        assert_eq!(t.find("o").unwrap().kind, Kind::Button { label: "on".into(), enabled: false, strong: true });
        assert_eq!(t.find("f").unwrap().kind, Kind::TextField { value: String::new(), placeholder: String::new(), masked: false });
        assert_eq!(t.find("d").unwrap().kind, Kind::DropZone { label: "drop".into(), accept: vec![], multiple: false, slim: false });
        assert_eq!(t.find("p").unwrap().kind, Kind::Progress { value: None });
        assert_eq!(t.find("n").unwrap().kind, Kind::Slider { value: 40, min: 0, max: 100, step: 1, shown: false, unit: String::new(), enabled: true, sounds: None, muted: false });
        assert_eq!(t.find("i").unwrap().kind, Kind::Picture { picture: Picture::File { file: FileId(3) }, caption: String::new(), large: false, spots: vec![] });
        assert!(serde_json::from_str::<Tree>(r#"{"root":{"id":"r"}}"#).is_err(), "a component of no kind");
    }

    #[test]
    fn switches_are_few_and_the_first_alone_has_choices() {
        let plain = |id: &str| Switch { id: id.into(), title: "x".into(), ..Switch::default() };
        let choice = |id: &str| SwitchChoice { id: id.into(), label: "x".into(), on: false };
        let large = Switch { value: "42".into(), unit: "分钟".into(), left: Some(100), choices: vec![choice("a"), choice("b")], ..plain("1") };
        let of = |switches: Vec<Switch>, at: &str| Tree { root: node("s", Kind::Switches { switches, at: at.into(), hint: String::new() }) };
        let good = of(vec![large.clone(), plain("2"), Switch { enabled: false, ..plain("3") }], "2");
        assert_eq!(good.check(), Ok(()));
        let many = |n: usize| of((0..n).map(|k| plain(&k.to_string())).collect(), "");
        assert_eq!((many(MAX_SWITCHES).check(), many(1).check()), (Ok(()), Ok(())));
        let bad = [
            many(0),
            many(MAX_SWITCHES + 1),
            of(vec![plain("2"), large.clone()], ""),
            of(vec![Switch { choices: vec![], ..large.clone() }], ""),
            of(vec![Switch { left: Some(101), ..large.clone() }], ""),
            of(vec![Switch { choices: ["a", "b", "c", "d", "e", "f"].map(choice).to_vec(), ..large.clone() }], ""),
            of(vec![plain("1")], "2"),
            of(vec![Switch { enabled: false, ..plain("1") }], "1"),
        ];
        for t in bad {
            assert_eq!(t.check(), Err(Fault::Switches("s".into())), "{t:?}");
        }
        assert_eq!(of(vec![plain("1"), plain("1")], "").check(), Err(Fault::Duplicate("1".into())));
        assert!(good.is_card("s", "1") && good.card_has("s", "1", "b") && good.offers("s", "2"));
        assert!(!good.is_card("s", "3") && !good.offers("s", "3") && !good.card_has("s", "1", "c") && !good.card_has("s", "2", "a") && !good.is_card("t", "1"));
        let json = r#"{"id":"s","kind":"switches","switches":[{"id":"a","title":"x"},{"id":"b","title":"y","look":"later"}]}"#;
        let Kind::Switches { switches, at, hint } = serde_json::from_str::<Node>(json).unwrap().kind else { panic!("switches") };
        assert_eq!((switches[0].clone(), switches[1].look, at.as_str()), (Switch { id: "a".into(), title: "x".into(), ..Switch::default() }, SwitchLook::Plain, ""));
        assert_eq!(hint, "");
    }

    #[test]
    fn dials_are_few_and_a_button_is_pressed_only_where_it_is() {
        let button = |id: &str, enabled, glow| DialButton { id: id.into(), label: "x".into(), enabled, strong: false, glow };
        let glow = |step| Some(Glow { step, left: 1, of: 72, look: GlowLook::Dust });
        let ring = Ring { value: 100, ..Ring::default() };
        let dial = |id: &str| Dial { id: id.into(), rings: vec![ring; MAX_RINGS], title: "x".into(), buttons: vec![button("a", true, glow(MAX_GLOW)), button("b", false, None)], ..Dial::default() };
        let tree = |dials: Vec<Dial>| Tree { root: node("d", Kind::Dials { dials, rest: vec![], stays: false }) };
        let ids = ["1", "2", "3", "4", "5", "6"];
        let all = |n: usize| tree(ids[..n].iter().map(|id| dial(id)).collect());
        assert_eq!((all(1).check(), all(MAX_DIALS).check()), (Ok(()), Ok(())));
        for bad in [0, MAX_DIALS + 1] {
            assert_eq!(all(bad).check(), Err(Fault::Dials("d".into())), "{bad}");
        }
        let line = DialLine { left: "x".into(), right: "y".into(), level: Level::Info };
        let bad = [
            Dial { rings: vec![ring; MAX_RINGS + 1], ..dial("1") },
            Dial { rings: vec![Ring { value: 101, ..ring }], ..dial("1") },
            Dial { rings: vec![Ring { mark: Some(101), ..ring }], ..dial("1") },
            Dial { lines: vec![line; MAX_DIAL_LINES + 1], ..dial("1") },
            Dial { buttons: vec![button("a", true, None), button("b", true, None), button("c", true, None)], ..dial("1") },
            Dial { buttons: vec![button("a", true, glow(MAX_GLOW + 1))], ..dial("1") },
        ];
        for d in bad {
            assert_eq!(tree(vec![d.clone()]).check(), Err(Fault::Dials("d".into())), "{d:?}");
        }
        assert_eq!(tree(vec![dial("1"), dial("1")]).check(), Err(Fault::Duplicate("1".into())));
        assert_eq!(tree(vec![Dial { note: "a\tb".into(), ..dial("1") }]).check(), Err(Fault::Text("d".into())));
        let t = all(2);
        assert!(t.dial_has("d", "2", "a"));
        let small = |id: &str| Dial { buttons: vec![], ..dial(id) };
        let with = |rest: Vec<Dial>| Tree { root: node("d", Kind::Dials { dials: vec![dial("1")], rest, stays: false }) };
        let many = |n: usize| with((0..n).map(|k| small(&format!("s{k}"))).collect());
        assert_eq!((many(MAX_SMALL_DIALS).check(), many(MAX_SMALL_DIALS + 1).check()), (Ok(()), Err(Fault::Dials("d".into()))));
        assert_eq!(with(vec![dial("2")]).check(), Err(Fault::Dials("d".into())), "a small one has no buttons");
        assert_eq!(with(vec![small("1")]).check(), Err(Fault::Duplicate("1".into())));
        assert!(many(1).small_dial("d", "s0") && !many(1).small_dial("d", "1") && !many(1).small_dial("e", "s0"));
        for (id, of, button) in [("d", "2", "b"), ("d", "2", "c"), ("d", "3", "a"), ("e", "2", "a")] {
            assert!(!t.dial_has(id, of, button), "{id} {of} {button}");
        }
    }

    /// A plug-in made for a later host has a line where its new component would be, and goes on.
    #[test]
    fn a_kind_of_a_later_host_is_unknown_and_no_fault() {
        let text = r#"{"root":{"id":"r","kind":"column","children":[{"id":"m","kind":"map","at":[1,2],"children":[{"id":"x"}]},{"id":"t","kind":"text","text":"hi","glow":true}]}}"#;
        let t: Tree = serde_json::from_str(text).unwrap();
        assert_eq!((t.check(), &t.find("m").unwrap().kind), (Ok(()), &Kind::Unknown));
        assert_eq!(t.find("t").unwrap().kind, Kind::Text { text: "hi".into(), style: TextStyle::Body }, "a field of a later one is passed over");
    }

    #[test]
    fn a_select_has_more_options_than_a_choice() {
        let select = |count: usize, chosen: &str| Tree { root: node("s", Kind::Select { label: String::new(), options: (0..count).map(|i| option(&i.to_string())).collect(), chosen: chosen.into(), placeholder: "选一个".into(), enabled: true }) };
        assert_eq!(select(MAX_SELECT, "7").check(), Ok(()));
        for (count, chosen) in [(0, ""), (MAX_SELECT + 1, ""), (3, "3")] {
            assert_eq!(select(count, chosen).check(), Err(Fault::Choice("s".into())));
        }
        assert!(select(3, "").offers("s", "2") && !select(3, "").offers("s", "3"));
    }

    #[test]
    fn a_text_area_keeps_its_line_breaks_and_its_lines_are_few() {
        let area = |value: &str, lines| Tree { root: node("a", Kind::TextArea { value: value.into(), placeholder: "一行\n两行".into(), lines }) };
        assert_eq!(area("一\n二\n", MAX_LINES).check(), Ok(()));
        assert_eq!(area("一\r\n二", 4).check(), Err(Fault::Text("a".into())));
        for lines in [0, MAX_LINES + 1] {
            assert_eq!(area("", lines).check(), Err(Fault::Lines("a".into())));
        }
        assert!(area("", 1).takes_text("a") && !area("", 1).takes_text("b"));
        let field = Tree { root: node("a", Kind::TextField { value: String::new(), placeholder: String::new(), masked: false }) };
        assert_eq!([area("", 1).takes_value("a", "一\n二"), field.takes_value("a", "一\n二"), field.takes_value("a", "一"), field.takes_value("b", "一")], [true, false, true, false]);
    }

    #[test]
    fn a_document_counts_its_blocks() {
        let document = |text: String| Tree { root: node("d", Kind::Document { text }) };
        assert_eq!(document("- a\n".repeat(MAX_NODES - 1)).check(), Ok(()));
        assert_eq!(document("- a\n".repeat(MAX_NODES)).check(), Err(Fault::Nodes));
        assert_eq!(document("a".repeat(MAX_DOCUMENT + 1)).check(), Err(Fault::Text("d".into())));
        let t = document("[a](https://a.b)".into());
        assert_eq!([t.links_to("d", "https://a.b"), t.links_to("d", "https://a.c"), t.links_to("e", "https://a.b")], [true, false, false]);
    }

    #[test]
    fn actions_are_one_bar_with_keys_of_their_own() {
        let action = |id: &str, shortcut: &str, enabled| Action { id: id.into(), label: id.into(), shortcut: shortcut.into(), enabled, danger: false };
        let bar = |id: &str, actions: Vec<Action>| node(id, Kind::Actions { actions });
        let alone = |actions| Tree { root: bar("do", actions) };
        let t = Tree { root: column("root", vec![column("in", vec![bar("do", vec![action("send", "", true), action("drop", "ctrl+shift+d", false)])])]) };
        assert_eq!(t.check(), Ok(()));
        assert_eq!(t.actions().map(|(id, actions)| (id, actions.len())), Some(("do", 2)));
        assert_eq!([t.acts("do", "send"), t.acts("do", "drop"), t.acts("do", "x"), t.acts("in", "send")], [true, false, false, false]);
        let two = Tree { root: column("root", vec![bar("one", vec![action("a", "", true)]), bar("two", vec![action("a", "", true)])]) };
        assert_eq!(two.check(), Err(Fault::Actions("two".into())));
        for actions in [vec![], (0..=MAX_ACTIONS).map(|i| action(&i.to_string(), "", true)).collect(), vec![action("a", "ctrl+d", true), action("b", "ctrl+d", true)], vec![action("a", "ctrl+c", true)]] {
            assert_eq!(alone(actions).check(), Err(Fault::Actions("do".into())));
        }
        assert_eq!(alone(vec![action("a", "", true), action("a", "", true)]).check(), Err(Fault::Duplicate("a".into())));
    }

    #[test]
    fn one_action_may_have_esc_and_is_apart_from_the_others() {
        let action = |id: &str, shortcut: &str, enabled| Action { id: id.into(), label: id.into(), shortcut: shortcut.into(), enabled, danger: false };
        let of = |actions| Tree { root: node("do", Kind::Actions { actions }) };
        let listed = |t: &Tree| t.listed_actions().map(|(id, all)| (id.to_string(), all.iter().map(|a| a.id.clone()).collect::<Vec<_>>()));
        let t = of(vec![action("out", ESC, true), action("send", "", true), action("drop", "ctrl+d", false)]);
        assert_eq!((t.check(), t.esc_action().map(|(id, a)| (id, a.id.as_str()))), (Ok(()), Some(("do", "out"))));
        assert_eq!(listed(&t), Some(("do".into(), vec!["send".into(), "drop".into()])));
        assert!(t.acts("do", "out"));
        let off = of(vec![action("out", ESC, false)]);
        assert_eq!((off.check(), off.esc_action(), off.listed_actions()), (Ok(()), None, None));
        assert_eq!(of(vec![action("a", ESC, true), action("b", ESC, false)]).check(), Err(Fault::Actions("do".into())), "one at most");
        assert_eq!((of(vec![action("a", "ctrl+esc", true)]).check(), shortcut(ESC)), (Err(Fault::Actions("do".into())), None));
    }

    #[test]
    fn a_shortcut_is_ctrl_and_a_key_that_is_free() {
        assert_eq!(["ctrl+d", "ctrl+shift+c", "ctrl+1"].map(shortcut), [Some((false, 'd')), Some((true, 'c')), Some((false, '1'))]);
        for none in ["", "d", "ctrl+", "ctrl+D", "ctrl+dd", "ctrl+enter", "alt+d", "shift+ctrl+d", "ctrl+é", "ctrl+k", "ctrl+v", "ctrl+shift+z"] {
            assert_eq!(shortcut(none), None, "{none}");
        }
    }

    fn option(id: &str) -> RowButton {
        RowButton { id: id.into(), label: id.to_uppercase() }
    }

    #[test]
    fn a_choice_has_options_and_what_it_says_is_chosen_is_one() {
        let choice = |ids: &[&str], chosen: &str, enabled| Tree { root: node("c", Kind::Choice { label: "形状".into(), options: ids.iter().map(|i| option(i)).collect(), chosen: chosen.into(), enabled, arrows: false }) };
        assert_eq!(choice(&["a", "b"], "b", true).check(), Ok(()));
        assert_eq!(choice(&["a"], "", true).check(), Ok(()), "none chosen yet");
        for (ids, chosen) in [(&[][..], ""), (&["a", "b"], "c"), (&["a"; MAX_OPTIONS + 1], "a")] {
            assert_eq!(choice(ids, chosen, true).check(), Err(Fault::Choice("c".into())));
        }
        assert_eq!(choice(&["a", "a"], "a", true).check(), Err(Fault::Duplicate("a".into())));
        assert_eq!(choice(&["a b"], "", true).check(), Err(Fault::Id("a b".into())));
        let t = choice(&["a", "b"], "b", true);
        assert_eq!([t.offers("c", "a"), t.offers("c", "x"), t.offers("d", "a"), choice(&["a"], "", false).offers("c", "a")], [true, false, false, false]);
        assert_eq!(serde_json::from_str::<Tree>(&serde_json::to_string(&t).unwrap()).unwrap(), t);
    }

    #[test]
    fn a_gallery_has_columns_and_what_it_says_is_chosen_is_a_tile() {
        let tile = |id: &str| Tile { id: id.into(), picture: Some(Picture::Sent { picture: PictureId(1) }), label: String::new(), state: TileState::Busy };
        let gallery = |tiles: Vec<Tile>, columns, chosen: &str| Tree { root: node("g", Kind::Gallery { tiles, columns, chosen: chosen.into() }) };
        assert_eq!(gallery(vec![], 4, "").check(), Ok(()));
        let t = gallery(vec![tile("a"), tile("b")], 4, "a");
        assert_eq!(t.check(), Ok(()));
        assert_eq!([t.has_tile("g", "b"), t.has_tile("g", "c"), t.has_tile("h", "a")], [true, false, false]);
        assert_eq!(serde_json::from_str::<Tree>(&serde_json::to_string(&t).unwrap()).unwrap(), t);
        for (tiles, columns, chosen) in [(vec![tile("a")], 0, ""), (vec![tile("a")], MAX_COLUMNS + 1, ""), (vec![tile("a")], 1, "b"), ((0..=MAX_TILES).map(|i| tile(&i.to_string())).collect(), 1, "")] {
            assert_eq!(gallery(tiles, columns, chosen).check(), Err(Fault::Gallery("g".into())));
        }
        assert_eq!(gallery(vec![tile("a"), tile("a")], 2, "").check(), Err(Fault::Duplicate("a".into())));
        let plain: Tree = serde_json::from_str(r#"{"root":{"id":"g","kind":"gallery","columns":2,"tiles":[{"id":"a"}]}}"#).unwrap();
        assert_eq!(plain.root.kind, Kind::Gallery { tiles: vec![Tile { id: "a".into(), picture: None, label: String::new(), state: TileState::Ready }], columns: 2, chosen: String::new() });
    }

    #[test]
    fn a_window_is_the_whole_panel() {
        let window = |window| node("w", Kind::Window { window, height: 300, back: false, keys: false, action: None });
        let alone = Tree { root: window(7) };
        assert_eq!(alone.check(), Ok(()));
        assert!(alone.is_window());
        assert_eq!(Tree { root: window(0) }.check(), Err(Fault::Window("w".into())));
        assert_eq!(Tree { root: column("c", vec![window(7)]) }.check(), Err(Fault::Window("w".into())));
        let short: Kind = serde_json::from_str(r#"{"kind":"window","window":7}"#).unwrap();
        assert_eq!(short, Kind::Window { window: 7, height: 0, back: false, keys: false, action: None });
        let key = Event::Key { key: "up".into(), ctrl: false, alt: false, shift: false, win: false, held: false };
        assert_eq!(serde_json::to_string(&key).unwrap(), r#"{"kind":"key","key":"up"}"#);
    }

    #[test]
    fn a_window_may_have_one_button_on_the_bar() {
        let action = |id: &str, shortcut: &str, enabled| Action { id: id.into(), label: "x".into(), shortcut: shortcut.into(), enabled, danger: false };
        let of = |action| Tree { root: node("w", Kind::Window { window: 7, height: 300, back: false, keys: false, action: Some(action) }) };
        let t = of(action("play", "", true));
        assert_eq!((t.check(), t.acts("w", "play"), t.acts("w", "x")), (Ok(()), true, false));
        assert_eq!(t.listed_actions().map(|(id, all)| (id, all.len())), Some(("w", 1)));
        assert_eq!((t.first_action(), t.esc_action()), (None, None), "the keys are the window's");
        assert!(!of(action("play", "", false)).acts("w", "play"));
        for keys in ["ctrl+d", ESC, "x"] {
            assert_eq!(of(action("play", keys, true)).check(), Err(Fault::Actions("w".into())), "{keys}");
        }
        assert_eq!(of(action("a b", "", true)).check(), Err(Fault::Id("a b".into())));
        assert!(of(Action { label: "x".repeat(MAX_TEXT + 1), ..action("play", "", true) }).check().is_err());
        assert_eq!(serde_json::from_str::<Tree>(&serde_json::to_string(&t).unwrap()).unwrap(), t);
    }

    #[test]
    fn a_picture_s_spots_are_on_it() {
        let spot = |id: &str, x, y, width, height| Spot { id: id.into(), x, y, width, height, round: true };
        let picture = |spots| Tree { root: node("p", Kind::Picture { picture: Picture::Sent { picture: PictureId(1) }, caption: String::new(), large: true, spots }) };
        let t = picture(vec![spot("go", 0.25, 0.0, 0.5, 1.0), spot("past", 0.9, 0.9, 0.1, 0.1)]);
        assert_eq!(t.check(), Ok(()));
        assert_eq!([t.has_spot("p", "past"), t.has_spot("p", "x"), t.has_spot("q", "go")], [true, false, false]);
        assert_eq!(serde_json::from_str::<Tree>(&serde_json::to_string(&t).unwrap()).unwrap(), t);
        for (x, y, width, height) in [(-0.1, 0.0, 0.5, 0.5), (0.0, 1.1, 0.5, 0.5), (0.6, 0.0, 0.5, 0.5), (0.0, 0.6, 0.5, 0.5), (0.0, 0.0, 0.0, 0.5), (0.0, 0.0, 0.5, -0.5), (f32::NAN, 0.0, 0.5, 0.5), (0.0, 0.0, 0.5, f32::NAN), (0.0, 0.0, f32::INFINITY, 0.5), (1.0, 0.0, 0.0005, 1.0), (1.0, 0.0, 1e-9, 1.0), (0.0, 1.0, 1.0, 1e-9), (0.0, 0.5, 1.0, 0.5005)] {
            assert_eq!(picture(vec![spot("a", x, y, width, height)]).check(), Err(Fault::Spots("p".into())), "{x} {y} {width} {height}");
        }
        // Two parts that make a whole do so as they are written, whatever is lost of each.
        for i in 1..1000 {
            let at = i as f32 / 1000.0;
            assert_eq!(picture(vec![spot("a", at, 0.0, (1000 - i) as f32 / 1000.0, 1.0)]).check(), Ok(()), "{at}");
        }
        assert_eq!(picture((0..=MAX_SPOTS).map(|i| spot(&i.to_string(), 0.0, 0.0, 1.0, 1.0)).collect()).check(), Err(Fault::Spots("p".into())));
        assert_eq!(picture(vec![spot("a", 0.0, 0.0, 1.0, 1.0), spot("a", 0.0, 0.0, 1.0, 1.0)]).check(), Err(Fault::Duplicate("a".into())));
        assert_eq!(picture(vec![spot("a/b", 0.0, 0.0, 1.0, 1.0)]).check(), Err(Fault::Id("a/b".into())));
        // One without spots is written as it was before there were any.
        assert_eq!(serde_json::to_string(&picture(vec![])).unwrap(), r#"{"root":{"id":"p","kind":"picture","picture":{"source":"sent","picture":1},"caption":"","large":true}}"#);
    }

    #[test]
    fn a_sliders_numbers_fit_each_other() {
        let slider = |value, min, max, step, unit: &str| Tree { root: node("n", Kind::Slider { value, min, max, step, shown: true, unit: unit.into(), enabled: true, sounds: None, muted: false }) }.check();
        for (value, min, max, step, unit) in [(0, 0, 100, 1, "%"), (100, 0, 100, 1, ""), (-5, i32::MIN, i32::MAX, i32::MAX, "毫秒"), (3, 0, 7, 50, "12345678")] {
            assert_eq!(slider(value, min, max, step, unit), Ok(()));
        }
        for (value, min, max, step, unit) in [(0, 0, 0, 1, ""), (1, 2, 1, 1, ""), (101, 0, 100, 1, ""), (-1, 0, 100, 1, ""), (0, 0, 100, 0, ""), (0, 0, 100, 1, "123456789"), (0, 0, 100, 1, "a\nb"), (0, 0, 100, 1, "a\u{2028}b"), (0, 0, 100, 1, "\u{2029}")] {
            assert_eq!(slider(value, min, max, step, unit), Err(Fault::Slider("n".into())), "{value} {min} {max} {step} {unit}");
        }
    }

    #[test]
    fn a_slider_that_is_there_and_enabled_goes_from_its_min_to_its_max() {
        let tree = |enabled| Tree { root: node("n", Kind::Slider { value: 0, min: -5, max: 5, step: 1, shown: false, unit: String::new(), enabled, sounds: None, muted: false }) };
        assert_eq!([-6, -5, 5, 6].map(|v| tree(true).slides_to("n", v)), [false, true, true, false]);
        assert!(!tree(false).slides_to("n", 0) && !tree(true).slides_to("m", 0));
        assert!(!Tree { root: node("n", Kind::Divider) }.slides_to("n", 0));
    }

    #[test]
    fn ids_are_short_ascii_and_unique_among_components() {
        for bad in ["", "回声", "a b", "a/b", &"a".repeat(MAX_ID + 1)] {
            let t = Tree { root: column("root", vec![node(bad, Kind::Divider)]) };
            assert_eq!(t.check(), Err(Fault::Id(bad.into())), "{bad:?}");
        }
        let t = Tree { root: column("root", vec![node("a", Kind::Divider), column("b", vec![node("a", Kind::Divider)])]) };
        assert_eq!(t.check(), Err(Fault::Duplicate("a".into())));
        let t = Tree { root: column("root", vec![node("root", Kind::Divider)]) };
        assert_eq!(t.check(), Err(Fault::Duplicate("root".into())));
    }

    #[test]
    fn row_ids_are_unique_in_their_list_and_button_ids_on_their_row() {
        let row = |id: &str, buttons: Vec<&str>| ListRow {
            id: id.into(),
            icon: None,
            title: id.into(),
            subtitle: String::new(),
            right: String::new(),
            buttons: buttons.into_iter().map(|b| RowButton { id: b.into(), label: b.into() }).collect(),
        };
        let list = |rows: Vec<ListRow>| Tree { root: node("l", Kind::List { rows }) };
        assert_eq!(list(vec![row("a", vec!["x"]), row("b", vec!["x"])]).check(), Ok(()), "the same button id on two rows");
        assert_eq!(list(vec![row("l", vec![])]).check(), Ok(()), "a row may share a component's id");
        assert_eq!(list(vec![row("a", vec![]), row("a", vec![])]).check(), Err(Fault::Duplicate("a".into())));
        assert_eq!(list(vec![row("a", vec!["x", "x"])]).check(), Err(Fault::Duplicate("x".into())));
        assert_eq!(list(vec![row("a b", vec![])]).check(), Err(Fault::Id("a b".into())));
        assert_eq!(list(vec![row("a", vec![""])]).check(), Err(Fault::Id("".into())));
        assert_eq!(list(vec![row("a", vec!["1", "2", "3", "4", "5"])]).check(), Err(Fault::Rows("l".into())));
        let rows: Vec<ListRow> = (0..=MAX_ROWS).map(|i| row(&format!("r{i}"), vec![])).collect();
        assert_eq!(list(rows).check(), Err(Fault::Rows("l".into())));
    }

    #[test]
    fn counts_and_depth_are_bounded() {
        let mut deep = node("leaf", Kind::Divider);
        for i in 1..MAX_DEPTH {
            deep = column(&format!("c{i}"), vec![deep]);
        }
        assert_eq!(Tree { root: deep.clone() }.check(), Ok(()));
        assert_eq!(Tree { root: column("top", vec![deep]) }.check(), Err(Fault::Depth));
        let wide: Vec<Node> = (0..MAX_NODES - 1).map(|i| node(&format!("n{i}"), Kind::Divider)).collect();
        assert_eq!(Tree { root: column("root", wide.clone()) }.check(), Ok(()));
        let mut more = wide;
        more.push(node("extra", Kind::Divider));
        assert_eq!(Tree { root: column("root", more) }.check(), Err(Fault::Nodes));
    }

    #[test]
    fn texts_keep_their_limits_and_only_line_breaks_among_control_characters() {
        let text = |s: &str| Tree { root: node("t", Kind::Text { text: s.into(), style: TextStyle::Body }) }.check();
        assert_eq!(text("line one\nline two"), Ok(()));
        assert_eq!(text(&"回".repeat(MAX_TEXT)), Ok(()));
        assert_eq!(text(&"回".repeat(MAX_TEXT + 1)), Err(Fault::Text("t".into())));
        assert_eq!(text("a\tb"), Err(Fault::Text("t".into())));
        assert_eq!(text("a\u{7f}"), Err(Fault::Text("t".into())));
        let field = |v: &str, p: &str| Tree { root: node("f", Kind::TextField { value: v.into(), placeholder: p.into(), masked: false }) }.check();
        assert_eq!(field(&"v".repeat(MAX_VALUE), ""), Ok(()));
        assert_eq!(field(&"v".repeat(MAX_VALUE + 1), ""), Err(Fault::Text("f".into())));
        assert_eq!(field("a\nb", ""), Err(Fault::Text("f".into())), "a text field is one line");
        assert_eq!(field("", "a\nb"), Err(Fault::Text("f".into())));
        let caption = Tree { root: node("i", Kind::Picture { picture: Picture::Sent { picture: PictureId(1) }, caption: "x\u{1}".into(), large: false, spots: vec![] }) };
        assert_eq!(caption.check(), Err(Fault::Text("i".into())));
    }

    #[test]
    fn a_masked_text_field_says_so_and_an_unmasked_one_says_nothing() {
        let field = |masked| Node { id: "key".into(), kind: Kind::TextField { value: "k".into(), placeholder: String::new(), masked } };
        let on = serde_json::to_string(&field(true)).unwrap();
        assert!(on.contains(r#""masked":true"#), "{on}");
        let off = serde_json::to_string(&field(false)).unwrap();
        assert!(!off.contains("masked"), "left out when off, as a host without it would write: {off}");
        assert_eq!(serde_json::from_str::<Node>(&on).unwrap(), field(true));
        assert_eq!(serde_json::from_str::<Node>(r#"{"id":"key","kind":"text_field","value":"k"}"#).unwrap(), field(false));
        assert_eq!(Tree { root: field(true) }.check(), Ok(()));
    }

    #[test]
    fn progress_is_a_fraction_or_nothing() {
        let p = |v: Option<f32>| Tree { root: node("p", Kind::Progress { value: v }) }.check();
        assert_eq!(p(None), Ok(()));
        assert_eq!(p(Some(0.0)), Ok(()));
        assert_eq!(p(Some(1.0)), Ok(()));
        assert_eq!(p(Some(1.01)), Err(Fault::Progress("p".into())));
        assert_eq!(p(Some(-0.1)), Err(Fault::Progress("p".into())));
        assert_eq!(p(Some(f32::NAN)), Err(Fault::Progress("p".into())));
    }

    #[test]
    fn accepted_extensions_are_lower_case_without_the_dot_and_distinct() {
        let zone = |accept: Vec<&str>| Tree { root: node("d", Kind::DropZone { label: "drop".into(), accept: accept.into_iter().map(String::from).collect(), multiple: false, slim: false }) }.check();
        assert_eq!(zone(vec![]), Ok(()));
        assert_eq!(zone(vec!["png", "jpg", "jpeg", "webp", "7z"]), Ok(()));
        for bad in [".png", "PNG", "", "tar.gz", "png ", "abcdefghijklmnopq"] {
            assert_eq!(zone(vec!["png", bad]), Err(Fault::Accept(bad.into())), "{bad:?}");
        }
        assert_eq!(zone(vec!["png", "png"]), Err(Fault::Accept("png".into())));
        let many: Vec<String> = (0..=MAX_ACCEPT).map(|i| format!("e{i}")).collect();
        assert_eq!(zone(many.iter().map(String::as_str).collect()), Err(Fault::Accept(format!("e{MAX_ACCEPT}"))));
    }

    #[test]
    fn events_name_components_rows_and_buttons() {
        let e = Event::RowButton { list: "files".into(), row: "f1".into(), button: "remove".into() };
        assert_eq!(serde_json::to_string(&e).unwrap(), r#"{"kind":"row_button","list":"files","row":"f1","button":"remove"}"#);
        let d: Event = serde_json::from_str(r#"{"kind":"dropped","id":"drop","files":[{"file":4,"name":"a.png","size":1200}]}"#).unwrap();
        assert_eq!(d, Event::Dropped { id: "drop".into(), files: vec![DroppedFile { file: FileId(4), name: "a.png".into(), size: 1200, path: None }] });
        assert_eq!(serde_json::to_string(&d).unwrap(), r#"{"kind":"dropped","id":"drop","files":[{"file":4,"name":"a.png","size":1200}]}"#);
    }

    #[test]
    fn rings_have_every_slice_after_the_one_it_is_in_and_no_more_in_one_than_there_is() {
        let slice = |id: &str, within: Option<u32>, share: u32| Slice { id: id.into(), within, share, label: "x".into(), ..Slice::default() };
        let of = |slices: Vec<Slice>| Tree { root: Node { id: "r".into(), kind: Kind::Rings(Box::new(Rings { slices, ..Rings::default() })) } };
        assert_eq!(of(Vec::new()).check(), Ok(()));
        assert_eq!(of(vec![slice("a", None, WHOLE), slice("b", Some(0), WHOLE)]).check(), Ok(()));
        let bad = Err(Fault::Rings("r".into()));
        assert_eq!(of(vec![slice("a", None, WHOLE), slice("b", None, 1)]).check(), bad);
        assert_eq!(of(vec![slice("a", None, 5), slice("b", Some(0), 6)]).check(), bad);
        assert_eq!(of(vec![slice("a", Some(0), 5)]).check(), bad);
        assert_eq!(of((0..=MAX_RINGS_DEEP as u32).map(|i| slice(&format!("s{i}"), i.checked_sub(1), 5)).collect()).check(), bad);
        assert_eq!(of(vec![Slice { hue: HUES, ..slice("a", None, 5) }]).check(), bad);
        assert_eq!(of((0..=MAX_SLICES).map(|i| slice(&format!("s{i}"), None, 1)).collect()).check(), bad);
        assert_eq!(of(vec![slice("a", None, 5), slice("a", None, 5)]).check(), Err(Fault::Duplicate("a".into())));
        let half = |id: &str, n: usize| node(id, Kind::Rings(Box::new(Rings { slices: (0..n).map(|i| slice(&format!("s{i}"), None, 1)).collect(), ..Rings::default() })));
        let two = |n: usize| Tree { root: column("c", vec![half("q", MAX_SLICES / 2), column("d", vec![half("r", n)])]) };
        assert_eq!((two(MAX_SLICES / 2).check(), two(MAX_SLICES / 2 + 1).check()), (Ok(()), bad.clone()), "all of a tree");
        let named = |chosen: &str, list: &str| Tree { root: Node { id: "r".into(), kind: Kind::Rings(Box::new(Rings { slices: vec![slice("a", None, 5)], chosen: chosen.into(), list: list.into(), ..Rings::default() })) } };
        assert_eq!(named("a", "").check(), Ok(()));
        assert_eq!(named("b", "").check(), bad);
        assert_eq!(named("a", "l").check(), bad);
    }

    #[test]
    fn a_slice_is_pressed_unless_it_is_many_together() {
        let rest = Slice { id: "b".into(), share: 1, rest: true, ..Slice::default() };
        let rings = Rings { slices: vec![Slice { id: "a".into(), share: 1, ..Slice::default() }, rest], back: true, ..Rings::default() };
        let tree = Tree { root: Node { id: "r".into(), kind: Kind::Rings(Box::new(rings)) } };
        assert!(tree.has_slice("r", "a") && !tree.has_slice("r", "b") && !tree.has_slice("x", "a"));
        assert!(tree.leads_back("r") && !tree.leads_back("x"));
    }
}
