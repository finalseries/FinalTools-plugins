//! What a window shows of a file: the one thing the formats have in common. The window knows nothing of a format, and a
//! format nothing of windows.

use std::cell::Cell;
use std::time::Instant;

use safe_read::{Content, State, View};

use crate::canvas::{Painter, Style};
use crate::desk::{Likings, Subject};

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

/// What came of something the person did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Did {
    Nothing,
    /// It looks different now.
    Redraw,
    /// It does, and the person likes it so: of what, and how.
    Like(String, i64),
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

    /// More of the file came, after what was there.
    fn more(&mut self, _content: &Content) {}

    fn moved(&mut self, _motion: Motion) -> Did {
        Did::Nothing
    }

    /// The wheel, in units: more than 0 towards the end.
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
}

/// Makes the body for the content of a file, liked as it is there.
pub type Make = Box<dyn Fn(&Content, &Likings) -> Box<dyn Body>>;

/// For what is not content: a few lines in the middle.
pub fn of(view: &View, subject: &Subject, make: &Make, likings: &Likings) -> Box<dyn Body> {
    let mut lines = Vec::new();
    match &view.state {
        State::Content(content) => return make(content, likings),
        State::Loading => lines.push((Style::Plain, "正在读取…".into())),
        State::Fetching => lines.push((Style::Plain, "正在下载…".into())),
        State::Card(card) => {
            lines.push((Style::Plain, card.why.text()));
            if let Some(size) = card.size.or(subject.size) {
                let size = safe_read::reason::size(size);
                lines.push((Style::Quiet, format!("大小：{size}")));
            }
            let modified = card.modified.or(subject.modified);
            if let Some(time) = modified.and_then(crate::system::time) {
                lines.push((Style::Quiet, format!("修改时间：{time}")));
            }
        }
    }
    lines.insert(0, (Style::Title, view.name.clone()));
    Box::new(Words::new(lines))
}

/// Lines of text, in the middle as long as there is room.
#[derive(Debug, Default)]
pub struct Words {
    lines: Vec<(Style, String)>,
    /// How far it is moved up, how high it is and how much of that is seen, as it was drawn last.
    up: Cell<f32>,
    whole: Cell<f32>,
    seen: Cell<f32>,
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

    fn to(&mut self, up: f32) -> Did {
        let up = up.clamp(0.0, (self.whole.get() - self.seen.get()).max(0.0));
        if up == self.up.replace(up) {
            Did::Nothing
        } else {
            Did::Redraw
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
        self.whole.set(whole);
        self.seen.set(area.h);
        let room = area.h - whole;
        // A window that grew may have more room than there is left of it.
        self.up.set(self.up.get().clamp(0.0, (-room).max(0.0)));
        let mut y = area.y + EDGE + (room / 2.0).max(0.0) - self.up.get();
        let w = (area.w - 2.0 * EDGE).max(1.0);
        for (style, line) in &self.lines {
            let h = to.height(line, *style, w);
            let x = area.x + EDGE;
            to.text(line, *style, Area { x, y, w, h });
            y += h + BETWEEN;
        }
    }

    fn says(&self) -> String {
        let lines: Vec<_> = self.lines.iter().map(|(_, l)| l.as_str()).collect();
        lines.join("。")
    }

    fn moved(&mut self, motion: Motion) -> Did {
        let page = (self.seen.get() - LINE).max(LINE);
        let up = self.up.get();
        match motion {
            Motion::Up => self.to(up - LINE),
            Motion::Down => self.to(up + LINE),
            Motion::PageUp => self.to(up - page),
            Motion::PageDown => self.to(up + page),
            Motion::Home => self.to(0.0),
            Motion::End => self.to(f32::MAX),
            Motion::Left | Motion::Right => Did::Nothing,
        }
    }

    fn scrolled(&mut self, by: f32) -> Did {
        self.to(self.up.get() + by)
    }
}
