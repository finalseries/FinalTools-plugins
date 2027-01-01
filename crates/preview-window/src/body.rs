//! What a window shows of a file: the one thing the formats have in common. The window knows nothing of a format, and a
//! format nothing of windows.

use std::any::Any;
use std::cell::Cell;
use std::ffi::OsStr;
use std::ops::Range;
use std::sync::Arc;
use std::time::Instant;

use lang::{tr, trf};
use safe_read::{Content, Play, State, View};

use crate::canvas::{Painter, Style};
use crate::card::Info;
use crate::desk::{Likings, Subject};
use crate::look::Color;
use crate::outline::Outline;

/// In units: a dot at 100 %.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    Home,
    End,
}

/// What the mouse does on the content, or a finger. Places are in units, from its upper left corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hand {
    /// The left button went down there; whatever `Move`s until `Up` is with it held.
    Down(f32, f32),
    Move(f32, f32),
    Up,
    /// Down for the second time, soon after the first.
    Twice(f32, f32),
    /// The wheel was turned there: more than 0 away from the person. With `ctrl` that key was held, as Windows has it also
    /// when two fingers go apart on a touchpad.
    Wheel {
        at: (f32, f32),
        notches: f32,
        ctrl: bool,
    },
    /// A finger moved it by so much, or a wheel that goes to the sides.
    Pan(f32, f32),
    /// Two fingers are so many times as far from each other, with that in the middle.
    Pinch {
        at: (f32, f32),
        times: f32,
    },
}

/// A button of the content's own. It is below it, and as long as the content is there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Own {
    /// What it does, and its key.
    pub name: String,
    /// One of the signs Windows has, or a few letters.
    pub sign: &'static str,
    /// It is something that is switched on now.
    pub on: bool,
}

/// A few things to choose from, at one of the content's own buttons.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Menu {
    /// The number of the button.
    pub button: usize,
    pub choices: Vec<String>,
    /// The one that is so now.
    pub now: Option<usize>,
}

/// A line to write in, above the content for as long as the content has it. Esc closes it ([`Body::close_layer`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    /// What is to be written there, for who does not see it.
    pub name: &'static str,
    /// One of the signs Windows has, before it.
    pub sign: &'static str,
    /// What is written in it, as far as it is taken. When it comes that is there already.
    pub text: String,
    /// What came of it, in a few words beside it.
    pub says: String,
    /// Up to [`BESIDE`], beside it. The first one is pressed as number [`OWN`].
    pub buttons: Vec<Own>,
}

/// A list beside the content, at its left: the pages it has, its headings. The window does the rest. It has the button and
/// the key `T` that open and close it and keeps which of the two is liked, gives it the focus and has it gone through with
/// keys and with the mouse, and tells a screen reader of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Side {
    /// What is in it.
    pub name: &'static str,
    /// Under which name it is kept whether it is open ([`crate::desk::Likings`]). It is until somebody closes it.
    pub liking: &'static str,
    /// How wide it is, and how high each entry, in units.
    pub width: i32,
    pub entry: f32,
    pub count: usize,
    /// The one that is seen of the content now.
    pub now: Option<usize>,
    /// Another number whenever an entry looks different, or is called something else.
    pub news: u64,
    /// Why there is nothing to be seen in it, if so. Then it is not there, whatever is liked.
    pub not: Option<String>,
    /// Where there is no room for it beside the content, the button and the key have it come for a moment all the same: until an
    /// entry is picked, or Esc. The content is moved out of its way and stays as wide as it is. Nothing of that is kept.
    pub calls: bool,
}

/// A secret that has to be written before the content is seen. It has a field in the middle of the content for as long as
/// that is so, which nothing closes. The window writes over every copy of the secret it had, and nobody can copy it from there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lock {
    /// What is to be written there, for who does not see it.
    pub name: &'static str,
    /// What came of it, or what there is to say of what is written there now.
    pub says: String,
    /// It has no more characters than this. What is over that is not taken, and that is said.
    pub most: usize,
    /// What was written is tried just now. Nothing else is before it is known what came of that.
    pub is_busy: bool,
}

/// Where something in the content leads that is only opened once the person has seen all of it and says so. They are asked in
/// a part of the window that is no part of the content, which can neither cover nor change it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address {
    /// It is shown, copied and opened as this, letter by letter.
    pub to: String,
    /// What else there is to know of it, a line each: whose it is, and what may be mistaken about it.
    pub says: Vec<Remark>,
    /// It is a mail that is begun.
    pub is_mail: bool,
    /// Why it cannot be opened, if so. Then it can only be copied.
    pub not: Option<lang::Text>,
}

/// Whose an [`Address`] is, and what may have somebody take it for another's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Remark {
    Host(String),
    /// There is a name or a password before the host, which is this.
    Login(String),
    /// There are letters other than the English ones in the host.
    Foreign,
    /// It is written in the document as an address of somebody else.
    Another,
}

impl Remark {
    pub fn text(&self) -> String {
        match self {
            Remark::Host(host) => trf!("网域：{host}", "Domain: {host}"),
            Remark::Login(host) => trf!(
                "注意：网址里带有用户名或密码，真正的网域是 {host}。",
                "Careful: This link contains a user name or password. The real domain is {host}."
            ),
            Remark::Foreign => tr!("注意：网域含有英文以外的文字，可能和别的网域很像。", "Careful: The domain has characters that aren’t English and may look like another domain.").into(),
            Remark::Another => tr!("注意：链接的文字是另一个网址，和这里的网域不同。请以这里的网址为准。", "Careful: The text of this link shows an address on a different domain. The address here is the real one.").into(),
        }
    }
}

/// What in the content the keys are at, if that is not all of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Held {
    /// Of the text there is.
    pub at: Range<usize>,
    /// Where it leads, as [`Body::leads`] has it.
    pub to: String,
    /// Where it is seen, as it was drawn last.
    pub areas: Vec<Area>,
}

/// So many characters of an address are seen at once, and none that is longer is opened.
pub const LONGEST_ADDRESS: usize = 2_048;

/// The address as it is seen: the beginning of one that is longer, and how long it is.
pub fn brief_address(to: &str) -> String {
    match to.char_indices().nth(LONGEST_ADDRESS) {
        Some((end, _)) => {
            let count = to.chars().count();
            trf!(
                zh: ("{}…（共 {count} 个字符）", &to[..end]),
                en: ("{}… ({})", &to[..end], lang::count(count, "character", "characters")),
            )
        }
        None => to.into(),
    }
}

/// Something of the content's own that goes from 0 to `most`, by the mouse and by keys. The first one is above its buttons, as
/// wide as there is room and with the first of the buttons before it; the other one is beside them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slider {
    /// What it is for, and its keys.
    pub name: &'static str,
    pub at: u32,
    pub most: u32,
    /// How far a key moves it.
    pub step: u32,
    /// Where it is, in words.
    pub says: String,
    /// It can be moved now.
    pub can: bool,
}

/// What the person does with a [`Slider`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slide {
    /// It is there, and is held still.
    Hold(u32),
    /// It is not held any more.
    Let,
    To(u32),
    /// By a key: to the right and up is more.
    By(Motion),
}

/// No content has more buttons.
pub const OWN: usize = 9;
/// Nor more of these.
pub const SLIDERS: usize = 2;
/// And no more beside a [`Field`].
pub const BESIDE: usize = 4;

/// What a text can be gone through by. Each begins where the one before it ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Character,
    Word,
    /// With what ends it.
    Line,
}

/// A text for a screen reader to go through. Places are in bytes of it.
pub trait Letters: Send + Sync {
    fn end(&self) -> usize;

    /// What is seen of that part, up to about so many bytes of it.
    fn text(&self, part: Range<usize>, most: usize) -> String;

    /// The one with this byte in it, that there has to be.
    fn unit(&self, unit: Unit, at: usize) -> Range<usize>;

    /// The first place in that part where this is written, or the last one, though it may begin in another.
    fn find(&self, what: &str, part: Range<usize>, last: bool, exact: bool)
        -> Option<Range<usize>>;
}

/// The text a content is, as it is now.
#[derive(Clone)]
pub struct Script {
    pub letters: Arc<dyn Letters>,
    /// What it is made of, if that is more than lines.
    pub outline: Option<Arc<dyn Outline>>,
    /// What is selected. Nothing where it begins and ends at the same place.
    pub picked: Range<usize>,
    /// The link the keys are at.
    pub link: Option<Range<usize>>,
    /// From the first that is seen of it to the last.
    pub seen: Range<usize>,
}

/// What a screen reader wants with a part of a text, or with the link that is there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Go {
    Select,
    /// Its beginning at the upper edge.
    Top,
    /// Its end at the lower edge.
    Bottom,
    /// Has the keys be at it.
    Focus,
    /// As when it is clicked.
    Follow,
}

/// Of one notch of the wheel, in units.
pub const NOTCH: f32 = 72.0;

/// What came of something the person did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Did {
    Nothing,
    /// It looks different now.
    Redraw,
    /// It does by itself, as a film does all the time: nothing else about it is news, and nothing is said of it.
    Frame,
    /// The same of what is around it: what is beside its buttons, what they are called, where its [`Slider`]s are.
    Around,
    /// It does, and the person likes it so: of what, and how.
    Like(String, i64),
    /// The same for all of these, and then this is to be said as with [`Did::Say`].
    Likes(Vec<(String, i64)>, String),
    /// It may look different, and this is to be said of it: seen on the last line for a while, and read aloud.
    Say(String),
    /// The same, but whoever sees it sees it already: it is only read aloud.
    Aloud(String),
    /// The person is to choose: [`Body::chose`] hears of it.
    Menu(Menu),
    /// This is to be on the clipboard, and then the other to be said.
    Copy(String, String),
    /// The person is to write in the [`Field`], in place of what is there.
    Field,
    /// The person is to see where that leads, and to say whether it is to be opened.
    Ask(Address),
    /// What was written in the [`Lock`] did not open it. This is read aloud, and what is written next takes its place.
    Wrong(String),
}

pub trait Body {
    /// How large it is by itself, in the dots of the screen. The window gets the shape of it. None for what fills any.
    fn natural(&self) -> Option<(u32, u32)> {
        None
    }

    /// Of what fills any window, how high it is when it is so wide, if it is little: the window gets only as high as that.
    fn height(&self, _to: &Painter, _width: f32) -> Option<f32> {
        None
    }

    fn draw(&self, to: &Painter, area: Area);

    /// In words, for who does not see it.
    fn says(&self) -> String;

    /// The same line by line, and where each is seen, for who goes through it one by one. None if there are no lines.
    fn rows(&self) -> Vec<(String, Area)> {
        Vec::new()
    }

    /// More of the file came, after what was there.
    fn more(&mut self, _content: &Content) {}

    /// Something else is known of what has no content. False if this is no body for that.
    fn renew(&mut self, _view: &View, _subject: &Subject) -> bool {
        false
    }

    /// The person reads another language from now on. For what keeps texts: all else is asked for again, and drawn.
    fn language(&mut self) {}

    /// Whether what it says is all there is to say.
    fn is_complete(&self) -> bool {
        true
    }

    fn moved(&mut self, _motion: Motion) -> Did {
        Did::Nothing
    }

    /// The same with Shift held, which selects where there is something to select.
    fn stretch(&mut self, motion: Motion) -> Did {
        self.moved(motion)
    }

    /// Called after whatever the person did came to something, before anything else happens: for what can only be told by
    /// measuring letters.
    fn measure(&mut self, _to: &Painter) {}

    /// What it does with the mouse. By itself it is moved up and down.
    fn hand(&mut self, hand: Hand) -> Did {
        match hand {
            Hand::Wheel { notches, .. } => self.scrolled(-notches * NOTCH),
            Hand::Pan(_, by) => self.scrolled(-by),
            _ => Did::Nothing,
        }
    }

    /// A key with a character on it: a digit, a capital letter, `+` or `-`, whatever the keyboard or the input method makes of
    /// it. With Ctrl wherever the focus is but in a field, and without if the content has it.
    fn typed(&mut self, _key: char, _ctrl: bool) -> Did {
        Did::Nothing
    }

    /// Up to [`OWN`], in the order they are seen.
    fn buttons(&self) -> Vec<Own> {
        Vec::new()
    }

    /// Whether there is nothing to be done with this button without writing something. It is not there where nobody can.
    fn writes_for(&self, _button: usize) -> bool {
        false
    }

    /// The button with this number was pressed: below it, or from [`OWN`] on beside its field.
    fn press(&mut self, _button: usize) -> Did {
        Did::Nothing
    }

    /// Up to [`SLIDERS`]. There are buttons as well then.
    fn sliders(&self) -> Vec<Slider> {
        Vec::new()
    }

    fn slid(&mut self, _slider: usize, _how: Slide) -> Did {
        Did::Nothing
    }

    /// What plays, if there is a picture of it. That is seen over whatever is drawn, as large as there is room for all of it.
    fn film(&self) -> Option<&Play> {
        None
    }

    /// Whether it plays by now, or is about to. Of all windows only one does.
    fn plays(&self) -> bool {
        false
    }

    /// Another one does now.
    fn hush(&mut self) -> Did {
        Did::Nothing
    }

    /// The one with this number was chosen of the last [`Menu`].
    fn chose(&mut self, _choice: usize) -> Did {
        Did::Nothing
    }

    /// There only as long as the person writes in it.
    fn field(&self) -> Option<Field> {
        None
    }

    /// That is written in the field now.
    fn written(&mut self, _text: &str) -> Did {
        Did::Nothing
    }

    /// The list beside it, as long as there is something like that, whether it can be seen or not.
    fn side(&self) -> Option<Side> {
        None
    }

    /// The entry with this number, in words.
    fn entry(&self, _n: usize) -> String {
        String::new()
    }

    /// All of what is written there, if there was no room for that when it was drawn last.
    fn hint(&self, _n: usize) -> Option<String> {
        None
    }

    /// How deep it is in the others, from 1 on, if they are in each other.
    fn level(&self, _n: usize) -> Option<u32> {
        None
    }

    /// Draws it there. What is written is to have that colour.
    fn draw_entry(&self, _to: &Painter, _n: usize, _area: Area, _with: Color) {}

    /// Those entries are seen from now on, with so many dots for a unit. None of them once the list is closed.
    fn aside(&self, _seen: Range<usize>, _scale: f32) {}

    /// The person wants to go to this one.
    fn pick(&mut self, _n: usize) -> Did {
        Did::Nothing
    }

    /// As long as it is not open.
    fn lock(&self) -> Option<Lock> {
        None
    }

    /// That is written there now. Nothing of it is to be kept.
    fn writes(&mut self, _secret: &str) -> Did {
        Did::Nothing
    }

    /// This is to open it: whatever has a copy of it writes over that as soon as it can.
    fn unlock(&mut self, _secret: &str) -> Did {
        Did::Nothing
    }

    /// To the next one of what is looked for, or the one before: F3 anywhere, and Enter in the field.
    fn find(&mut self, _back: bool) -> Did {
        Did::Nothing
    }

    /// The text it is, if it is one.
    fn script(&self) -> Option<Script> {
        None
    }

    /// A screen reader wants that of a part of the text.
    fn go(&mut self, _part: Range<usize>, _how: Go) -> Did {
        Did::Nothing
    }

    /// The place in the text that is nearest to that point, as it was drawn last.
    fn at(&self, _to: &Painter, _point: (f32, f32)) -> Option<usize> {
        None
    }

    /// Where what is there leads when it is clicked, as [`brief_address`] has it. That is seen outside of the content.
    fn leads(&self, _point: (f32, f32)) -> Option<String> {
        None
    }

    /// Has the keys go on to the next link in it, or to the one before. Nothing if there is none any more: they leave it then.
    /// They come into it if it `enters`, and are at all of it first, or at its last link if they come from behind.
    fn tab(&mut self, _back: bool, _enters: bool) -> Did {
        Did::Nothing
    }

    /// The link the keys are at.
    fn held(&self) -> Option<Held> {
        None
    }

    /// Enter on that. Nothing if there is none.
    fn enter(&mut self) -> Did {
        Did::Nothing
    }

    /// Where that part of the text was seen then: of each row what is in it.
    fn places(&self, _to: &Painter, _part: Range<usize>) -> Vec<Area> {
        Vec::new()
    }

    /// What is seen beside the buttons: how large it is, where one is in it.
    fn line(&self) -> String {
        String::new()
    }

    /// What there is to say of it above it, as long as it is there: a line each.
    fn notes(&self) -> Vec<String> {
        Vec::new()
    }

    /// In units: more than 0 towards the end.
    fn scrolled(&mut self, _by: f32) -> Did {
        Did::Nothing
    }

    /// Whether something is open on it that Esc closes by itself: a field to search in, a menu.
    fn layer(&self) -> bool {
        false
    }

    fn close_layer(&mut self) {}

    /// When it looks different without anybody doing anything.
    fn due(&self) -> Option<Instant> {
        None
    }

    fn tick(&mut self, _now: Instant) -> Did {
        Did::Nothing
    }

    /// Its window went to the taskbar, where nobody sees it, or came back.
    fn least(&mut self, _is: bool) {}

    /// What the next content in this window is told of this one ([`New::kept`]), when it takes its place. Nothing of it is
    /// kept longer than the window.
    fn keep(&self) -> Option<Box<dyn Any>> {
        None
    }
}

/// What a body is made of.
pub struct New<'a> {
    pub content: &'a Content,
    /// The name of the file, with its extension.
    pub name: &'a OsStr,
    /// How the person likes it in this window.
    pub likings: &'a Likings,
    /// What [`Body::keep`] gave last in this window.
    pub kept: Option<&'a dyn Any>,
    /// That was of the same file, which was only read again since.
    pub again: bool,
    /// It is seen beside the results of FinalTools: nothing plays there before the person says so, and nothing can be written.
    pub beside: bool,
}

/// Makes the body for the content of a file.
pub type Make = Box<dyn Fn(&New) -> Box<dyn Body>>;

/// For what is not content: a card, or a few lines in the middle.
pub(crate) fn of(
    view: &View,
    subject: &Subject,
    make: &Make,
    likings: &Likings,
    kept: Option<(&dyn Any, bool)>,
    beside: bool,
) -> Box<dyn Body> {
    let message = match &view.state {
        State::Content(content) => {
            return make(&New {
                content,
                name: &subject.name,
                likings,
                kept: kept.map(|(kept, _)| kept),
                again: kept.is_some_and(|(_, again)| again),
                beside,
            })
        }
        State::Card(card) => return Box::new(Info::of(&view.name, card, subject)),
        State::Loading => tr!("正在读取…", "Loading…"),
        State::Fetching => tr!("正在下载…", "Downloading…"),
    };
    Box::new(Words::new(vec![
        (Style::Title, view.name.clone()),
        (Style::Plain, message.into()),
    ]))
}

/// How far something is moved up, how high it is and how much of that is seen, as it was drawn last.
#[derive(Debug, Default)]
pub struct Scroll {
    up: Cell<f32>,
    whole: Cell<f32>,
    seen: Cell<f32>,
}

impl Scroll {
    /// It is drawn `whole` so high where `seen` is seen of it: how far it is moved up. A window that grew may have more room
    /// than there is left of it.
    pub fn room(&self, whole: f32, seen: f32) -> f32 {
        self.whole.set(whole);
        self.seen.set(seen);
        self.up
            .set(self.up.get().clamp(0.0, (whole - seen).max(0.0)));
        self.up.get()
    }

    fn to(&mut self, up: f32) -> Did {
        let up = up.clamp(0.0, (self.whole.get() - self.seen.get()).max(0.0));
        if up == self.up.replace(up) {
            Did::Nothing
        } else {
            Did::Redraw
        }
    }

    pub fn by(&mut self, by: f32) -> Did {
        self.to(self.up.get() + by)
    }

    pub fn moved(&mut self, motion: Motion) -> Did {
        let page = (self.seen.get() - LINE).max(LINE);
        match motion {
            Motion::Up => self.by(-LINE),
            Motion::Down => self.by(LINE),
            Motion::PageUp => self.by(-page),
            Motion::PageDown => self.by(page),
            Motion::Home => self.to(0.0),
            Motion::End => self.to(f32::MAX),
            Motion::Left | Motion::Right => Did::Nothing,
        }
    }
}

/// Lines of text, in the middle as long as there is room.
#[derive(Debug, Default)]
pub struct Words {
    lines: Vec<(Style, String)>,
    scroll: Scroll,
}

const EDGE: f32 = 24.0;
const BETWEEN: f32 = 8.0;
const LINE: f32 = 24.0;

impl Words {
    pub fn new(lines: Vec<(Style, String)>) -> Words {
        Words {
            lines,
            ..Words::default()
        }
    }
}

impl Body for Words {
    fn height(&self, to: &Painter, width: f32) -> Option<f32> {
        let width = (width - 2.0 * EDGE).max(1.0);
        let lines = self.lines.iter().map(|(s, l)| to.height(l, *s, width));
        let between = BETWEEN * self.lines.len().saturating_sub(1) as f32;
        Some(lines.sum::<f32>() + between + 2.0 * EDGE)
    }

    fn draw(&self, to: &Painter, area: Area) {
        let whole = self.height(to, area.w).unwrap_or(0.0);
        let room = area.h - whole;
        let mut y = area.y + EDGE + (room / 2.0).max(0.0) - self.scroll.room(whole, area.h);
        let w = (area.w - 2.0 * EDGE).max(1.0);
        for (style, line) in &self.lines {
            let h = to.height(line, *style, w);
            let x = area.x + EDGE;
            to.text(line, *style, Area { x, y, w, h });
            y += h + BETWEEN;
        }
    }

    fn says(&self) -> String {
        crate::sentences(self.lines.iter().map(|(_, line)| line.clone()))
    }

    fn moved(&mut self, motion: Motion) -> Did {
        self.scroll.moved(motion)
    }

    fn scrolled(&mut self, by: f32) -> Did {
        self.scroll.by(by)
    }
}
