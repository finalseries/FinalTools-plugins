//! What is drawn: shots, their pictures, and the marks in a picture. A picture is 1000 units wide, and its height is
//! counted from the middle, so what is drawn stays in the middle when the ratio changes.

use std::sync::{Arc, LazyLock};

pub const WIDE: f32 = 1000.;

/// How large a shot is seen, and how the camera moves.
pub const SIZES: [&str; 7] = ["大远景", "远景", "全景", "中景", "近景", "特写", "大特写"];
pub const WAYS: [&str; 14] = [
    "固定", "推", "拉", "左摇", "右摇", "上摇", "下摇", "左移", "右移", "跟", "升", "降", "环绕",
    "手持",
];

pub const RATIOS: [(&str, f32); 5] = [
    ("16:9", 16. / 9.),
    ("9:16", 9. / 16.),
    ("2.39:1", 2.39),
    ("4:3", 4. / 3.),
    ("1:1", 1.),
];

/// No board has more, so a damaged file cannot ask for all the memory.
pub const SHOTS: usize = 2000;

/// A place in a picture, and how hard the pen was pressed there, from 0 to 1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Dot {
    pub x: f32,
    pub y: f32,
    pub p: f32,
}

impl Dot {
    pub fn far(self, from: Dot) -> f32 {
        (self.x - from.x).hypot(self.y - from.y)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    Draft,
    Ink,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    pub layer: Layer,
    pub erase: bool,
    /// 0xrrggbb.
    pub color: u32,
    pub width: f32,
    pub dots: Vec<Dot>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    Stroke(Stroke),
    /// The way of the camera, a hollow arrow.
    Camera(Dot, Dot),
    /// The way of somebody in the picture.
    Subject(Vec<Dot>),
    /// What the camera sees at its end.
    Frame(Dot, Dot),
}

/// A picture under the drawing, as the file that it came from or a smaller one.
#[derive(Debug, PartialEq)]
pub struct Reference {
    pub bytes: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub marks: Vec<Arc<Mark>>,
    pub reference: Option<Arc<Reference>>,
    /// How much of the reference is seen, in percent.
    pub opacity: u8,
}

impl Default for Picture {
    fn default() -> Self {
        Picture {
            marks: Vec::new(),
            reference: None,
            opacity: 50,
        }
    }
}

impl Picture {
    pub fn blank(&self) -> bool {
        self.marks.is_empty() && self.reference.is_none()
    }
}

/// A shot: what is known of it, its picture, and for 首尾帧 the one at its end.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shot {
    /// One of [`SIZES`] and one of [`WAYS`], or nothing.
    pub size: &'static str,
    pub way: &'static str,
    pub first: Arc<Picture>,
    pub last: Arc<Picture>,
}

impl Shot {
    pub fn blank(&self) -> bool {
        self.size.is_empty() && self.way.is_empty() && self.first.blank() && self.last.blank()
    }

    /// What stands beside the picture in red.
    pub fn tag(&self) -> String {
        let all = [self.size, self.way];
        let all: Vec<_> = all.into_iter().filter(|w| !w.is_empty()).collect();
        all.join(" · ")
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Layout {
    #[default]
    Japanese,
    Grid,
    Thumbs,
    Pairs,
}

impl Layout {
    pub const ALL: [(Layout, &'static str, &'static str); 4] = [
        (Layout::Japanese, "japanese", "日式直式"),
        (Layout::Grid, "grid", "横式多格"),
        (Layout::Thumbs, "thumbs", "缩图"),
        (Layout::Pairs, "pairs", "首尾帧"),
    ];

    /// The picture in the n-th cell of the whole board.
    pub fn slot(self, n: usize) -> Slot {
        match self {
            Layout::Pairs => Slot {
                shot: n / 2,
                last: n % 2 == 1,
            },
            _ => Slot {
                shot: n,
                last: false,
            },
        }
    }

    /// The cell that shows a picture. Last pictures are seen only in [`Layout::Pairs`].
    pub fn cell(self, slot: Slot) -> usize {
        match self {
            Layout::Pairs => slot.shot * 2 + usize::from(slot.last),
            _ => slot.shot,
        }
    }
}

/// Which picture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Slot {
    pub shot: usize,
    pub last: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Board {
    pub shots: Vec<Arc<Shot>>,
    pub layout: Layout,
    /// One of [`RATIOS`].
    pub ratio: usize,
}

static BLANK: LazyLock<Shot> = LazyLock::new(Shot::default);

impl Board {
    pub fn ratio(&self) -> f32 {
        RATIOS[self.ratio].1
    }

    /// Those after the last one are blank.
    pub fn shot(&self, n: usize) -> &Shot {
        self.shots.get(n).map_or(&BLANK, |s| s)
    }

    pub fn picture(&self, slot: Slot) -> &Arc<Picture> {
        let shot = self.shot(slot.shot);
        if slot.last {
            &shot.last
        } else {
            &shot.first
        }
    }

    pub fn shot_mut(&mut self, n: usize) -> &mut Shot {
        if self.shots.len() <= n {
            self.shots.resize_with(n + 1, Arc::default);
        }
        Arc::make_mut(&mut self.shots[n])
    }

    pub fn picture_mut(&mut self, slot: Slot) -> &mut Picture {
        let shot = self.shot_mut(slot.shot);
        Arc::make_mut(if slot.last {
            &mut shot.last
        } else {
            &mut shot.first
        })
    }

    /// How many shots there are up to the last one with something in it.
    pub fn used(&self) -> usize {
        self.shots
            .iter()
            .rposition(|s| !s.blank())
            .map_or(0, |n| n + 1)
    }
}

/// How many steps back there are.
const STEPS: usize = 200;

type Shots = Vec<Arc<Shot>>;

/// The shots as they were. A step holds only what differs from the next, for the rest is shared.
#[derive(Default)]
pub struct History {
    past: Vec<Shots>,
    next: Vec<Shots>,
}

impl History {
    /// Before something is changed.
    pub fn keep(&mut self, board: &Board) {
        self.next.clear();
        self.past.push(board.shots.clone());
        if self.past.len() > STEPS {
            self.past.remove(0);
        }
    }

    pub fn can(&self) -> (bool, bool) {
        (!self.past.is_empty(), !self.next.is_empty())
    }

    /// Goes one step back, or forward again. Gives the picture or the shot that is another now.
    pub fn step(&mut self, board: &mut Board, back: bool) -> Option<Slot> {
        let (from, to) = if back {
            (&mut self.past, &mut self.next)
        } else {
            (&mut self.next, &mut self.past)
        };
        let shots = from.pop()?;
        let old = std::mem::replace(&mut board.shots, shots);
        let slot = changed(&old, &board.shots);
        to.push(old);
        Some(slot)
    }
}

fn changed(a: &Shots, b: &Shots) -> Slot {
    let get = |all: &Shots, n: usize| all.get(n).cloned().unwrap_or_default();
    let all = 0..a.len().max(b.len());
    let mut all = all.map(|n| (n, get(a, n), get(b, n)));
    let Some((shot, a, b)) = all.find(|(_, a, b)| !Arc::ptr_eq(a, b) && a != b) else {
        return Slot::default();
    };
    Slot {
        shot,
        last: a.first == b.first && a.last != b.last,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draw(board: &mut Board, history: &mut History, slot: Slot) {
        history.keep(board);
        let line = Mark::Camera(Dot::default(), Dot::default());
        board.picture_mut(slot).marks.push(Arc::new(line));
    }

    #[test]
    fn steps_go_back_and_forward_and_say_where() {
        let (mut board, mut history) = (Board::default(), History::default());
        let slots = [(0, false), (3, false), (3, true), (1, false)];
        let slots = slots.map(|(shot, last)| Slot { shot, last });
        let mut seen = vec![board.shots.clone()];
        for slot in slots {
            draw(&mut board, &mut history, slot);
            seen.push(board.shots.clone());
        }
        for (n, slot) in slots.iter().enumerate().rev() {
            assert_eq!(history.step(&mut board, true), Some(*slot));
            assert_eq!(board.shots, seen[n]);
        }
        assert_eq!(history.step(&mut board, true), None);
        for (n, slot) in slots.iter().enumerate() {
            assert_eq!(history.step(&mut board, false), Some(*slot));
            assert_eq!(board.shots, seen[n + 1]);
        }
        history.step(&mut board, true);
        draw(&mut board, &mut history, slots[0]);
        assert_eq!(history.can(), (true, false));
    }

    #[test]
    fn only_so_many_steps_are_kept() {
        let (mut board, mut history) = (Board::default(), History::default());
        for _ in 0..STEPS + 10 {
            draw(&mut board, &mut history, Slot::default());
        }
        while history.step(&mut board, true).is_some() {}
        assert_eq!(board.picture(Slot::default()).marks.len(), 10);
    }

    #[test]
    fn blank_shots_at_the_end_are_not_used() {
        let mut board = Board::default();
        board.shot_mut(8);
        assert_eq!(board.used(), 0);
        board.shot_mut(4).size = SIZES[0];
        assert_eq!(board.used(), 5);
        assert!(board.shot(100).blank());
    }

    #[test]
    fn a_cell_and_its_picture_find_each_other() {
        for (layout, ..) in Layout::ALL {
            for n in 0..40 {
                assert_eq!(layout.cell(layout.slot(n)), n);
            }
        }
    }
}
