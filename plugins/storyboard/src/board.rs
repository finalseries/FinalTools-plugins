//! What is drawn: shots, their pictures, and the marks in a picture. A picture is 1000 units wide, and its height is
//! counted from the middle, so what is drawn stays in the middle when the ratio changes.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, LazyLock};

use lang::tr;

use crate::sound::{Cue, Sound, Tag, Till};

pub const WIDE: f32 = 1000.;

/// How large a shot is seen, and how the camera moves, as the files have it. [`named`] is what people read.
// One language: this is what is kept in the files.
pub const SIZES: [&str; 7] = ["大远景", "远景", "全景", "中景", "近景", "特写", "大特写"];
pub const WAYS: [&str; 14] = [
    "固定", "推", "拉", "左摇", "右摇", "上摇", "下摇", "左移", "右移", "跟", "升", "降", "环绕",
    "手持",
];

/// What one of [`SIZES`] or [`WAYS`] is called.
// One language: those to the left are as the files have them.
pub fn named(what: &str) -> &'static str {
    match what {
        "大远景" => tr!("大远景", "Extreme Wide"),
        "远景" => tr!("远景", "Wide"),
        "全景" => tr!("全景", "Full"),
        "中景" => tr!("中景", "Medium"),
        "近景" => tr!("近景", "Medium Close-Up"),
        "特写" => tr!("特写", "Close-Up"),
        "大特写" => tr!("大特写", "Extreme Close-Up"),
        "固定" => tr!("固定", "Static"),
        "推" => tr!("推", "Dolly In"),
        "拉" => tr!("拉", "Dolly Out"),
        "左摇" => tr!("左摇", "Pan Left"),
        "右摇" => tr!("右摇", "Pan Right"),
        "上摇" => tr!("上摇", "Tilt Up"),
        "下摇" => tr!("下摇", "Tilt Down"),
        "左移" => tr!("左移", "Truck Left"),
        "右移" => tr!("右移", "Truck Right"),
        "跟" => tr!("跟", "Follow"),
        "升" => tr!("升", "Crane Up"),
        "降" => tr!("降", "Crane Down"),
        "环绕" => tr!("环绕", "Orbit"),
        "手持" => tr!("手持", "Handheld"),
        _ => "",
    }
}

pub const RATIOS: [(&str, f32); 5] = [
    ("16:9", 16. / 9.),
    ("9:16", 9. / 16.),
    ("2.39:1", 2.39),
    ("4:3", 4. / 3.),
    ("1:1", 1.),
];

/// The longest a shot is, in tenths of a second.
pub const LONGEST: u32 = 6000;

/// 「2.5」, from tenths of a second.
pub fn seconds(tenths: u32) -> String {
    match (tenths / 10, tenths % 10) {
        (whole, 0) => whole.to_string(),
        (whole, part) => format!("{whole}.{part}"),
    }
}

/// The reverse. Nothing at all is no time; what is no number is not understood.
// One language: what may be typed, in any.
pub fn tenths(text: &str) -> Option<u32> {
    let plain = |c| match c {
        '。' | '．' | '，' | ',' => '.',
        '０'..='９' => char::from(b'0' + (c as u32 - '０' as u32) as u8),
        c => c,
    };
    let text: String = text.trim().chars().map(plain).collect();
    if text.is_empty() {
        return Some(0);
    }
    let text = text.trim_end_matches('秒').trim_end();
    let small = text.to_ascii_lowercase();
    let unit = ["seconds", "second", "secs", "sec", "s"];
    let unit = unit.iter().find(|u| small.ends_with(**u));
    let text = text[..text.len() - unit.map_or(0, |u| u.len())].trim_end();
    // A unit alone is the rest of a number that is still written.
    if text.is_empty() || !text.chars().all(|c| c.is_ascii_digit() || c == '.') {
        return None;
    }
    let tenths = (text.parse::<f64>().ok()? * 10.).round();
    (tenths <= f64::from(LONGEST)).then_some(tenths as u32)
}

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
    /// What was taken from it before it was moved. It goes along with it.
    pub rubs: Vec<Rub>,
}

/// What is taken from a stroke.
#[derive(Clone, Debug, PartialEq)]
pub enum Rub {
    /// What an eraser of this width went over.
    Line(f32, Vec<Dot>),
    /// What is in an area, or all that is not. Many strokes may have the same one.
    Inside(Arc<[Dot]>),
    Outside(Arc<[Dot]>),
}

/// Whether a light is on the side of the camera, beside what is seen, or behind it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Depth {
    Front,
    #[default]
    Side,
    Back,
}

/// Where the light comes from: a sun, and what it shines at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    pub sun: Dot,
    pub to: Dot,
    pub depth: Depth,
    /// The shots after it have the same one.
    pub on: bool,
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
    /// A picture has one at most.
    Light(Light),
    Words(Note),
}

impl Mark {
    /// The layer it is on. Those that are said about a picture are on none.
    pub fn layer(&self) -> Option<Layer> {
        match self {
            Mark::Stroke(Stroke { layer, .. }) => Some(*layer),
            _ => None,
        }
    }

    /// Whether it only takes away.
    pub fn takes(&self) -> bool {
        matches!(self, Mark::Stroke(Stroke { erase: true, .. }))
    }
}

/// A line of text in a picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    /// Where it begins, half way up its letters.
    pub at: Dot,
    pub text: String,
    pub size: f32,
    /// 0xrrggbb.
    pub color: u32,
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

    /// Whether something is drawn in it that is no draft.
    pub fn inked(&self) -> bool {
        self.drawn(Layer::Ink)
    }

    pub fn drawn(&self, on: Layer) -> bool {
        let drawn = |m: &Mark| m.layer() == Some(on) && !m.takes();
        self.marks.iter().any(|m| drawn(m))
    }

    /// Takes away all strokes of a layer.
    pub fn clear(&mut self, layer: Layer) {
        self.marks.retain(|m| m.layer() != Some(layer));
    }

    /// Takes away erasers that have nothing before them any more.
    pub fn tidy(&mut self) {
        for layer in [Layer::Draft, Layer::Ink] {
            let mut drawn = false;
            self.marks.retain(|m| {
                let mine = m.layer() == Some(layer);
                drawn |= mine && !m.takes();
                !mine || drawn
            });
        }
    }

    /// The light, and which mark it is.
    pub fn light(&self) -> Option<(usize, &Light)> {
        let marks = self.marks.iter().enumerate().rev();
        marks.into_iter().find_map(|(n, m)| match &**m {
            Mark::Light(light) => Some((n, light)),
            _ => None,
        })
    }

    /// Only the last light stays.
    pub fn one_light(&mut self) {
        let last = self.light().map(|l| l.0);
        let mut n = 0;
        self.marks.retain(|m| {
            n += 1;
            !matches!(**m, Mark::Light(_)) || last == Some(n - 1)
        });
    }

    /// What is drawn in it and lies under it, without what is said about it: arrows, frames and words.
    pub fn bare(&self) -> Picture {
        let strokes = self.marks.iter();
        let strokes = strokes.filter(|m| m.layer().is_some());
        Picture {
            marks: strokes.cloned().collect(),
            ..self.clone()
        }
    }
}

/// A shot: what is known of it, its picture, and for 首尾帧 the one at its end.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shot {
    /// One of [`SIZES`] and one of [`WAYS`], or nothing.
    pub size: &'static str,
    pub way: &'static str,
    /// How long it is, in tenths of a second, or 0 when nobody has said.
    pub time: u32,
    /// What is done in it, and what is said and heard.
    pub act: String,
    pub say: String,
    /// The light of the shots before it ends here.
    pub plain: bool,
    /// What is said, and the noises that begin in it.
    pub line: Option<Cue>,
    pub noises: Vec<Cue>,
    /// What sounds that end with it know it by. It has one only when there are such.
    pub id: u32,
    pub first: Arc<Picture>,
    pub last: Arc<Picture>,
}

impl Shot {
    pub fn blank(&self) -> bool {
        let told = [self.size, self.way, &self.act, &self.say];
        self.time == 0
            && told.iter().all(|t| t.is_empty())
            && self.first.blank()
            && self.last.blank()
            && self.line.is_none()
            && self.noises.is_empty()
    }

    /// What stands beside the picture in red.
    pub fn tag(&self) -> String {
        let all = [self.size, self.way].map(named);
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
    /// Each as the files have it.
    pub const ALL: [(Layout, &'static str); 4] = [
        (Layout::Japanese, "japanese"),
        (Layout::Grid, "grid"),
        (Layout::Thumbs, "thumbs"),
        (Layout::Pairs, "pairs"),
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
    /// The work, and which scene of it this is.
    pub film: String,
    pub scene: String,
    /// How many shots there are before the first one here, on other boards.
    pub before: usize,
    pub music: Option<Cue>,
}

/// Where a sound is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Place {
    /// What is said in this shot.
    Line(usize),
    /// One of the noises that begin in this shot.
    Noise(usize, usize),
    Music,
}

/// The highest number of a first shot.
pub const FIRST: usize = 999;

static BLANK: LazyLock<Shot> = LazyLock::new(Shot::default);

impl Board {
    pub fn ratio(&self) -> f32 {
        RATIOS[self.ratio].1
    }

    /// What the n-th shot is called.
    pub fn number(&self, n: usize) -> usize {
        self.before + n + 1
    }

    /// The n-th shot gets this number, and those before and after it theirs.
    pub fn renumber(&mut self, n: usize, number: usize) {
        self.before = number.clamp(n + 1, FIRST + n) - n - 1;
    }

    /// The light that a shot begins with, and in which picture it is drawn. One that is drawn for a shot only covers that
    /// shot, and those after it go on with what was before. Of two that go on the one at the end of the shot does.
    pub fn lit(&self, shot: usize) -> Option<(Slot, &Light)> {
        let at = |shot, last| {
            let slot = Slot { shot, last };
            Some((slot, self.picture(slot).light()?.1))
        };
        if let Some(own) = at(shot, false) {
            return Some(own);
        }
        for n in (0..shot).rev() {
            if self.shot(n + 1).plain {
                return None;
            }
            let (first, last) = (at(n, false), at(n, true));
            let on = |l: &(Slot, &Light)| l.1.on;
            if let Some(light) = last.filter(on).or(first.filter(on)) {
                return Some(light);
            }
        }
        None
    }

    /// The light that a picture has from another one.
    pub fn lent(&self, slot: Slot) -> Option<(Slot, &Light)> {
        if self.picture(slot).light().is_some() {
            return None;
        }
        self.lit(slot.shot)
    }

    pub fn cue(&self, place: Place) -> Option<&Cue> {
        match place {
            Place::Line(shot) => self.shot(shot).line.as_ref(),
            Place::Noise(shot, n) => self.shot(shot).noises.get(n),
            Place::Music => self.music.as_ref(),
        }
    }

    pub fn cue_mut(&mut self, place: Place) -> Option<&mut Cue> {
        self.cue(place)?;
        match place {
            Place::Line(shot) => self.shot_mut(shot).line.as_mut(),
            Place::Noise(shot, n) => self.shot_mut(shot).noises.get_mut(n),
            Place::Music => self.music.as_mut(),
        }
    }

    pub fn remove_cue(&mut self, place: Place) {
        match place {
            _ if self.cue(place).is_none() => {}
            Place::Line(shot) => self.shot_mut(shot).line = None,
            Place::Noise(shot, n) => drop(self.shot_mut(shot).noises.remove(n)),
            Place::Music => self.music = None,
        }
    }

    /// Where the sound is now. None when it is gone.
    pub fn place(&self, tag: Tag) -> Option<Place> {
        let is = |cue: &Cue| cue.tag.number() == tag.number();
        let mut shots = self.shots.iter().enumerate();
        let of = shots.find_map(|(shot, s)| match s.noises.iter().position(is) {
            Some(n) => Some(Place::Noise(shot, n)),
            None => s.line.as_ref().is_some_and(is).then_some(Place::Line(shot)),
        });
        of.or(self.music.as_ref().is_some_and(is).then_some(Place::Music))
    }

    /// All sounds, each once.
    pub fn sounds(&self) -> Vec<Arc<Sound>> {
        let cues = self
            .shots
            .iter()
            .flat_map(|s| s.line.iter().chain(&s.noises));
        let mut all: Vec<Arc<Sound>> = Vec::new();
        for cue in cues.chain(&self.music) {
            if !all.iter().any(|s| Arc::ptr_eq(s, &cue.sound)) {
                all.push(cue.sound.clone());
            }
        }
        all
    }

    /// What a sound that is to end with this shot knows it by, or one that is still read for it.
    pub fn id(&mut self, shot: usize) -> u32 {
        // Who asks may still know it when the shot is gone, so no other shot gets the same one later.
        static NEXT: AtomicU32 = AtomicU32::new(1);
        let has = self.shot(shot).id;
        if has != 0 {
            NEXT.fetch_max(has.saturating_add(1), Ordering::Relaxed);
            return has;
        }
        // One that is gone may still be known to a sound, and nobody else is called like it.
        let noises = self.shots.iter().flat_map(|s| &s.noises);
        let known = noises.chain(&self.music).filter_map(|c| match c.till {
            Till::Shot(id) => Some(id),
            _ => None,
        });
        let all: Vec<_> = self.shots.iter().map(|s| s.id).chain(known).collect();
        let new = loop {
            let new = NEXT.fetch_add(1, Ordering::Relaxed);
            // A shot without one has 0.
            if new != 0 && !all.contains(&new) {
                break new;
            }
        };
        self.shot_mut(shot).id = new;
        new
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

    /// Another shot comes before the n-th.
    pub fn insert(&mut self, n: usize, shot: Arc<Shot>) {
        if self.shots.len() < n {
            self.shots.resize_with(n, Arc::default);
        }
        self.shots.insert(n, shot);
    }

    /// The n-th shot once more, after itself. A noise that ends with the one does so in both, each with its own.
    pub fn double(&mut self, n: usize) {
        let mut copy = self.shot(n).clone();
        let old = std::mem::take(&mut copy.id);
        for cue in copy.line.iter_mut().chain(&mut copy.noises) {
            cue.tag = Tag::fresh();
        }
        self.insert(n + 1, Arc::new(copy));
        let own = |cue: &Cue| old != 0 && cue.till == Till::Shot(old);
        if self.shot(n + 1).noises.iter().any(own) {
            let new = Till::Shot(self.id(n + 1));
            let noises = &mut self.shot_mut(n + 1).noises;
            noises
                .iter_mut()
                .filter(|c| own(c))
                .for_each(|c| c.till = new);
        }
    }

    pub fn remove(&mut self, n: usize) {
        if n < self.shots.len() {
            self.shots.remove(n);
        }
    }

    /// The shot goes before the one that is the n-th now. Says which one it is then.
    pub fn carry(&mut self, shot: usize, before: usize) -> usize {
        let moved = self.shots.get(shot).cloned().unwrap_or_default();
        self.remove(shot);
        let to = before - usize::from(before > shot);
        self.insert(to, moved);
        to
    }

    /// How many shots there are up to the last one with something in it.
    pub fn used(&self) -> usize {
        self.shots
            .iter()
            .rposition(|s| !s.blank())
            .map_or(0, |n| n + 1)
    }

    /// Whether it is as a new one: nothing is drawn, written or chosen.
    pub fn untouched(&self) -> bool {
        let told = Board {
            shots: Vec::new(),
            ..self.clone()
        };
        self.used() == 0 && told == Board::default()
    }
}

/// How many steps back there are.
const STEPS: usize = 200;

type Shots = Vec<Arc<Shot>>;

/// The shots and the music as they were. A step holds only what differs from the next, for the rest is shared.
#[derive(Default)]
pub struct History {
    past: Vec<(Shots, Option<Cue>)>,
    next: Vec<(Shots, Option<Cue>)>,
}

impl History {
    /// Before something is changed.
    pub fn keep(&mut self, board: &Board) {
        self.next.clear();
        self.past.push((board.shots.clone(), board.music.clone()));
        if self.past.len() > STEPS {
            self.past.remove(0);
        }
    }

    /// Nothing came of the last step: it is not one.
    pub fn drop_empty(&mut self, board: &Board) {
        let same = self.past.last().is_some_and(|(shots, music)| {
            changed(shots, &board.shots).is_none() && *music == board.music
        });
        if same {
            self.past.pop();
        }
    }

    /// What was begun after the last [`History::keep`] is as if it had not been.
    pub fn drop_last(&mut self, board: &mut Board) {
        if let Some(was) = self.past.pop() {
            (board.shots, board.music) = was;
        }
    }

    pub fn can(&self) -> (bool, bool) {
        (!self.past.is_empty(), !self.next.is_empty())
    }

    /// Goes one step back, or forward again. Gives the picture or the shot that is another now, if one is.
    pub fn step(&mut self, board: &mut Board, back: bool) -> Option<Option<Slot>> {
        let (from, to) = if back {
            (&mut self.past, &mut self.next)
        } else {
            (&mut self.next, &mut self.past)
        };
        let (shots, music) = from.pop()?;
        let old = std::mem::replace(&mut board.shots, shots);
        let slot = changed(&old, &board.shots);
        to.push((old, std::mem::replace(&mut board.music, music)));
        Some(slot)
    }
}

/// The first picture or shot that is another one.
fn changed(a: &Shots, b: &Shots) -> Option<Slot> {
    let get = |all: &Shots, n: usize| all.get(n).cloned().unwrap_or_default();
    let all = 0..a.len().max(b.len());
    let mut all = all.map(|n| (n, get(a, n), get(b, n)));
    let (shot, a, b) = all.find(|(_, a, b)| !Arc::ptr_eq(a, b) && a != b)?;
    Some(Slot {
        shot,
        last: a.first == b.first && a.last != b.last,
    })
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
    fn a_number_of_a_later_shot_goes_as_far_as_the_first_can() {
        let mut board = Board::default();
        board.renumber(0, FIRST);
        assert_eq!((board.number(0), board.number(9)), (999, 1008));
        board.renumber(9, 1007);
        assert_eq!((board.number(0), board.number(9)), (998, 1007));
        board.renumber(9, 5000);
        assert_eq!(board.number(0), 999);
        board.renumber(9, 1);
        assert_eq!(board.number(9), 10);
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
            assert_eq!(history.step(&mut board, true), Some(Some(*slot)));
            assert_eq!(board.shots, seen[n]);
        }
        assert_eq!(history.step(&mut board, true), None);
        for (n, slot) in slots.iter().enumerate() {
            assert_eq!(history.step(&mut board, false), Some(Some(*slot)));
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
        assert!(!board.untouched());
        let mut board = Board::default();
        board.shot_mut(8);
        assert!(board.untouched());
        board.ratio = 1;
        assert!(!board.untouched());
    }

    #[test]
    fn seconds_are_read_as_they_are_written() {
        for (text, is) in [
            ("3", Some(30)),
            (" 2.5 秒", Some(25)),
            ("２。５", Some(25)),
            ("", Some(0)),
            ("  ", Some(0)),
            ("秒", None),
            (" s", None),
            ("sec", None),
            ("Second", None),
            ("seconds", None),
            ("600", Some(6000)),
            ("601", None),
            ("1e9", None),
            ("-1", None),
            ("三", None),
            ("1.2.3", None),
        ] {
            assert_eq!(tenths(text), is, "{text}");
        }
        for time in [0, 5, 10, 25, 6000] {
            assert_eq!(tenths(&seconds(time)), Some(time));
        }
    }

    #[test]
    fn a_shot_is_carried_and_the_others_keep_their_order() {
        let named = |board: &Board| -> String {
            let all = board.shots.iter().map(|s| s.act.as_str());
            all.map(|a| if a.is_empty() { "_" } else { a }).collect()
        };
        let start = || {
            let mut board = Board::default();
            for (n, name) in ["a", "b", "c", "d"].into_iter().enumerate() {
                board.shot_mut(n).act = name.into();
            }
            board
        };
        for (shot, before, to, all) in [
            (0, 2, 1, "bacd"),
            (3, 0, 0, "dabc"),
            (1, 1, 1, "abcd"),
            (1, 2, 1, "abcd"),
            (0, 4, 3, "bcda"),
            (0, 6, 5, "bcd__a"),
            (5, 1, 1, "a_bcd"),
        ] {
            let mut board = start();
            assert_eq!(board.carry(shot, before), to);
            assert_eq!(named(&board), all, "{shot} before {before}");
        }
        let mut board = start();
        board.remove(1);
        board.remove(9);
        board.insert(5, Arc::default());
        assert_eq!(named(&board), "acd___");
        assert_eq!(board.used(), 3);
    }

    #[test]
    fn a_step_that_changed_nothing_is_none() {
        let (mut board, mut history) = (Board::default(), History::default());
        draw(&mut board, &mut history, Slot::default());
        history.keep(&board);
        board.shot_mut(0).act = "x".into();
        history.drop_empty(&board);
        assert!(history.step(&mut board, true).is_some());
        history.keep(&board);
        board.shot_mut(0).act.clear();
        history.drop_empty(&board);
        assert_eq!(board.shot(0).first.marks.len(), 1);
        history.step(&mut board, true);
        assert!(board.shot(0).blank());
    }

    #[test]
    fn a_cell_and_its_picture_find_each_other() {
        for (layout, ..) in Layout::ALL {
            for n in 0..40 {
                assert_eq!(layout.cell(layout.slot(n)), n);
            }
        }
    }

    #[test]
    fn every_size_and_every_way_has_a_name_in_both_languages() {
        let mut shot = Shot::default();
        for what in SIZES.into_iter().chain(WAYS) {
            lang::with(lang::Lang::Zh, || assert_eq!(named(what), what));
            let name = lang::with(lang::Lang::En, || named(what));
            assert!(
                !name.is_empty() && !lang::has_chinese(name),
                "{what}: {name}"
            );
        }
        (shot.size, shot.way) = ("近景", "左摇");
        lang::with(lang::Lang::Zh, || assert_eq!(shot.tag(), "近景 · 左摇"));
        lang::with(lang::Lang::En, || {
            assert_eq!(shot.tag(), "Medium Close-Up · Pan Left");
            for (text, is) in [("2.5 sec", 25), ("2秒", 20), ("3s", 30), ("1 Second", 10)] {
                assert_eq!(tenths(text), Some(is), "{text}");
            }
        });
    }
}
