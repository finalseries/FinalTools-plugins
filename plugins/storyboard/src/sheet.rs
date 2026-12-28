//! Where things stand on a page: the screen and the picture that is copied are both drawn from this.

use crate::board::{seconds, Board, Layout, Shot};

pub const INK: u32 = 0x1c1c1e;
pub const RED: u32 = 0xd9372c;
pub const BLUE: u32 = 0x1f6fd6;
const GRAY: u32 = 0x55555b;
const RULE: u32 = 0xb9b9bf;
const EDGE: u32 = 0x2c2c30;

const MARGIN: f32 = 30.;
/// How high the names of the columns are.
const HEAD: f32 = 34.;
/// The columns of 日式直式 beside the picture.
const NUMBER: f32 = 52.;
const COLUMNS: [(&str, f32); 3] = [("内容", 236.), ("台词 / 音效", 170.), ("秒", 62.)];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Area {
    pub fn has(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

/// A line that is level or upright.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rule {
    pub from: (f32, f32),
    pub to: (f32, f32),
    pub width: f32,
    pub color: u32,
}

impl Rule {
    /// It as an area that is filled.
    pub fn area(&self) -> Area {
        let half = self.width / 2.;
        Area {
            x: self.from.0 - half,
            y: self.from.1 - half,
            w: self.to.0 - self.from.0 + self.width,
            h: self.to.1 - self.from.1 + self.width,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Words {
    pub text: String,
    pub x: f32,
    /// Where the letters stand.
    pub base: f32,
    pub size: f32,
    pub bold: bool,
    pub color: u32,
    /// They come after the ones before them, this far away; `x` is where those begin.
    pub after: Option<f32>,
}

/// Text in lines of this width, as many as there is room for ([`Block::wrapped`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub text: String,
    pub x: f32,
    /// Where the letters of the first line stand, and how far below them the next ones.
    pub base: f32,
    pub step: f32,
    pub wide: f32,
    pub lines: usize,
    pub size: f32,
}

impl Block {
    /// The lines as they are written. `measure` says how wide a letter is that is 1 high.
    pub fn wrapped(&self, measure: impl Fn(char) -> f32) -> Vec<Words> {
        let lines = wrap(&self.text, self.wide / self.size, self.lines, measure);
        let line = |(n, text)| Words {
            text,
            x: self.x,
            base: self.base + self.step * n as f32,
            size: self.size,
            bold: false,
            color: INK,
            after: None,
        };
        lines.into_iter().enumerate().map(line).collect()
    }
}

/// What is written of a shot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Time,
    Act,
    Say,
}

/// One page.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sheet {
    pub w: f32,
    pub h: f32,
    /// The pictures.
    pub cells: Vec<Area>,
    pub rules: Vec<Rule>,
    pub words: Vec<Words>,
    pub blocks: Vec<Block>,
    /// Each shot with all that belongs to it, whether the next one is to its right, and where it is held to be carried.
    pub shots: Vec<Area>,
    pub level: bool,
    pub grips: Vec<Area>,
    /// Where a press is for something that is written, and of which shot on the page.
    pub fields: Vec<(Area, usize, What)>,
    /// How much of the page is copied, from the top.
    pub end: f32,
}

/// A text in lines that are so many times as wide as a letter is high. What finds no room ends with 「…」.
fn wrap(text: &str, wide: f32, most: usize, measure: impl Fn(char) -> f32) -> Vec<String> {
    let long = |text: &str| text.chars().map(&measure).sum::<f32>();
    let mut lines: Vec<String> = Vec::new();
    'all: for part in text.trim_end().lines() {
        let (mut line, mut has) = (String::new(), 0.);
        // Where in the line the next one may begin.
        let mut cut = None;
        for c in part.chars().map(|c| if c.is_control() { ' ' } else { c }) {
            let w = measure(c);
            // What ends a clause hangs over the edge, and does not begin a line.
            let hangs = c == ' ' || "，。！？、；：）」』”’》…,.!?;:)".contains(c);
            if has + w > wide && !line.is_empty() && !(hangs && has <= wide) {
                let rest = line.split_off(cut.unwrap_or(line.len()));
                lines.push(line.trim_end().into());
                if lines.len() > most {
                    break 'all;
                }
                (line, cut) = (rest, None);
                has = long(&line);
            }
            // The letters of a word stay together.
            let joins = c.is_ascii_graphic() || c.is_alphanumeric() && c < '\u{2e80}';
            if !joins && !hangs && !line.ends_with(['（', '「', '『', '“', '‘', '《']) {
                cut = Some(line.len()).filter(|at| *at > 0);
            }
            line.push(c);
            has += w;
            if !joins && !"（「『“‘《".contains(c) {
                cut = Some(line.len());
            }
        }
        lines.push(line.trim_end().into());
        if lines.len() > most {
            break;
        }
    }
    if lines.len() > most {
        lines.truncate(most);
        if let Some(last) = lines.last_mut() {
            while !last.is_empty() && long(last) + measure('…') > wide {
                last.pop();
            }
            last.push('…');
        }
    }
    lines
}

/// How many cells a page has.
pub fn per(layout: Layout) -> usize {
    match layout {
        Layout::Japanese => 5,
        Layout::Grid => 6,
        Layout::Thumbs => 15,
        Layout::Pairs => 4,
    }
}

impl Sheet {
    /// A page of the board, counted from 0. Without `words` there are only the pictures, for programs that would draw the
    /// words, too, and a frame only where something is drawn.
    pub fn new(board: &Board, page: usize, words: bool) -> Sheet {
        let foot = |high: f32| if words { high } else { 0. };
        let mut sheet = match board.layout {
            Layout::Japanese if words => rows(board, page),
            Layout::Japanese => grid(board, page, 1, 400., 0., 0.),
            Layout::Grid => grid(board, page, 3, 420., 26., foot(84.)),
            Layout::Thumbs => grid(board, page, 5, 250., 18., foot(24.)),
            Layout::Pairs => grid(board, page, 2, 560., 60., foot(66.)),
        };
        sheet.end = sheet.h;
        if !words {
            sheet.words.clear();
            sheet.rules.clear();
            let first = page * per(board.layout);
            let inked = |n: usize| board.picture(board.layout.slot(first + n)).inked();
            let inked: Vec<Area> = (0..sheet.cells.len())
                .filter(|n| inked(*n))
                .map(|n| sheet.cells[n])
                .collect();
            for cell in &inked {
                sheet.frame(*cell, 1.5, EDGE);
            }
            if let Some(last) = inked.last() {
                sheet.end = last.y + last.h + MARGIN;
            }
        }
        sheet
    }

    /// Between which shots a place is: before the n-th on the page, and the line that shows it.
    pub fn between(&self, x: f32, y: f32) -> (usize, Rule) {
        let off = |a: &Area| {
            let (dx, dy) = (x - a.x - a.w / 2., y - a.y - a.h / 2.);
            // The row counts before the place in it.
            (dy.abs() / a.h).max(0.5) * 100. + dx.abs() / a.w
        };
        let near = (0..self.shots.len()).min_by(|a, b| {
            let (a, b) = (off(&self.shots[*a]), off(&self.shots[*b]));
            a.total_cmp(&b)
        });
        let n = near.unwrap_or_default();
        let a = self.shots.get(n).copied().unwrap_or_default();
        let after = if self.level {
            x > a.x + a.w / 2.
        } else {
            y > a.y + a.h / 2.
        };
        let (right, down) = (a.x + a.w, a.y + a.h);
        let (from, to) = match (self.level, after) {
            (true, false) => ((a.x - 8., a.y), (a.x - 8., down)),
            (true, true) => ((right + 8., a.y), (right + 8., down)),
            (false, false) => ((a.x, a.y), (right, a.y)),
            (false, true) => ((a.x, down), (right, down)),
        };
        let line = Rule {
            from,
            to,
            width: 4.,
            color: RED,
        };
        (n + usize::from(after), line)
    }

    fn rule(&mut self, from: (f32, f32), to: (f32, f32), width: f32, color: u32) {
        self.rules.push(Rule {
            from,
            to,
            width,
            color,
        });
    }

    fn frame(&mut self, a: Area, width: f32, color: u32) {
        let (x, y, r, b) = (a.x, a.y, a.x + a.w, a.y + a.h);
        self.rule((x, y), (r, y), width, color);
        self.rule((x, b), (r, b), width, color);
        self.rule((x, y), (x, b), width, color);
        self.rule((r, y), (r, b), width, color);
    }

    fn say(&mut self, text: String, x: f32, base: f32, size: f32, bold: bool, color: u32) {
        self.words.push(Words {
            text,
            x,
            base,
            size,
            bold,
            color,
            after: None,
        });
    }

    /// What there is room for of a text.
    fn tell(&mut self, text: &str, x: f32, base: f32, wide: f32, lines: usize, size: f32) {
        if !text.is_empty() {
            self.blocks.push(Block {
                text: text.into(),
                x,
                base,
                step: (size * 1.5).round(),
                wide,
                lines,
                size,
            });
        }
    }

    fn tag(&mut self, shot: &Shot, x: f32, base: f32, after: Option<f32>) {
        let tag = shot.tag();
        if !tag.is_empty() {
            self.say(tag, x, base, 13., false, RED);
            if let Some(words) = self.words.last_mut() {
                words.after = after;
            }
        }
    }
}

fn rows(board: &Board, page: usize) -> Sheet {
    let per = per(Layout::Japanese);
    let w = (260. * board.ratio()).min(400.);
    let h = w / board.ratio();
    let beside: f32 = COLUMNS.iter().map(|c| c.1).sum();
    let mut sheet = Sheet {
        w: MARGIN * 2. + NUMBER + w + beside,
        h: MARGIN * 2. + HEAD + h * per as f32,
        ..Default::default()
    };
    let (right, bottom) = (sheet.w - MARGIN, sheet.h - MARGIN);
    let mut x = MARGIN;
    for (name, wide) in [("镜号", NUMBER), ("画面", w)].into_iter().chain(COLUMNS) {
        sheet.say(name.into(), x + 8., MARGIN + 22., 13., true, GRAY);
        sheet.rule((x, MARGIN), (x, bottom), 1., RULE);
        x += wide;
    }
    sheet.rule((right, MARGIN), (right, bottom), 1., RULE);
    sheet.rule((MARGIN, MARGIN), (right, MARGIN), 1., RULE);
    for row in 0..=per {
        let y = MARGIN + HEAD + h * row as f32;
        sheet.rule((MARGIN, y), (right, y), 1., RULE);
    }
    for row in 0..per {
        let n = page * per + row;
        let y = MARGIN + HEAD + h * row as f32;
        let cell = Area {
            x: MARGIN + NUMBER,
            y,
            w,
            h,
        };
        sheet.cells.push(cell);
        sheet.frame(cell, 1.5, EDGE);
        let number = (n + 1).to_string();
        sheet.say(number, MARGIN + 10., y + 27., 19., true, INK);
        let shot = board.shot(n);
        let mut x = cell.x + w;
        sheet.tag(shot, x + 10., y + 23., None);
        let all = Area {
            x: MARGIN,
            y,
            w: right - MARGIN,
            h,
        };
        sheet.shots.push(all);
        sheet.grips.push(Area { w: NUMBER, ..all });
        let whats = [What::Act, What::Say, What::Time];
        for (what, (_, wide)) in whats.into_iter().zip(COLUMNS) {
            let column = Area { x, y, w: wide, h };
            sheet.fields.push((column, row, what));
            let (text, base) = match what {
                What::Time if shot.time == 0 => (String::new(), 0.),
                What::Time => {
                    let time = seconds(shot.time);
                    sheet.say(time, x + 10., y + 27., 17., true, INK);
                    (String::new(), 0.)
                }
                What::Act if shot.tag().is_empty() => (shot.act.clone(), y + 23.),
                What::Act => (shot.act.clone(), y + 45.),
                What::Say => (shot.say.clone(), y + 23.),
            };
            let lines = ((y + h - 8. - base) / 20.).max(0.) as usize + 1;
            sheet.tell(&text, x + 10., base, wide - 20., lines, 13.);
            x += wide;
        }
    }
    sheet
}

fn grid(board: &Board, page: usize, across: usize, wide: f32, gap: f32, foot: f32) -> Sheet {
    let (layout, per) = (board.layout, per(board.layout));
    let down = per / across;
    let w = (wide * 0.75 * board.ratio()).min(wide);
    let h = w / board.ratio();
    let (n_across, n_down) = (across as f32, down as f32);
    let mut sheet = Sheet {
        w: MARGIN * 2. + w * n_across + gap * (n_across - 1.),
        h: MARGIN * 2. + (h + foot) * n_down + 14. * (n_down - 1.),
        ..Default::default()
    };
    for i in 0..per {
        let slot = layout.slot(page * per + i);
        let cell = Area {
            x: MARGIN + (i % across) as f32 * (w + gap),
            y: MARGIN + (i / across) as f32 * (h + foot + 14.),
            w,
            h,
        };
        sheet.cells.push(cell);
        sheet.frame(cell, 1.5, EDGE);
        let shot = board.shot(slot.shot);
        let under = Area {
            y: cell.y + h,
            h: foot,
            ..cell
        };
        let all = Area {
            h: h + foot,
            ..cell
        };
        // The two frames of a shot are one, with one tag, and what is done and said stands under one each.
        if slot.last {
            for part in [&mut sheet.shots, &mut sheet.grips] {
                if let Some(first) = part.last_mut() {
                    first.w = cell.x + w - first.x;
                }
            }
        } else {
            sheet.shots.push(all);
            sheet.grips.push(Area { h: 26., ..under });
        }
        let mut name = (slot.shot + 1).to_string();
        if layout == Layout::Pairs {
            name += if slot.last { "  尾帧" } else { "  首帧" };
        }
        let base = under.y + 20.;
        sheet.say(name, cell.x, base, 14., true, INK);
        if !slot.last {
            // A thumbnail has room for its number and its time only.
            if layout != Layout::Thumbs {
                sheet.tag(shot, cell.x, base, Some(10.));
            }
            if shot.time > 0 {
                let time = format!("{} 秒", seconds(shot.time));
                sheet.say(time, cell.x, base, 13., false, GRAY);
                if let Some(words) = sheet.words.last_mut() {
                    words.after = Some(10.);
                }
            }
        }
        let (what, text, lines) = match layout {
            Layout::Pairs if slot.last => (What::Say, shot.say.clone(), 2),
            Layout::Pairs => (What::Act, shot.act.clone(), 2),
            Layout::Grid if shot.say.is_empty() => (What::Act, shot.act.clone(), 3),
            Layout::Grid => {
                let say = format!("台词：{}", shot.say);
                let both = [&shot.act, &say].map(|t| t.trim());
                (What::Act, both.join("\n").trim().into(), 3)
            }
            _ => continue,
        };
        sheet.tell(&text, cell.x, base + 20., w, lines, 12.);
        let below = Area {
            y: under.y + 26.,
            h: foot - 26.,
            ..under
        };
        let n = sheet.shots.len() - 1;
        sheet.fields.push((below, n, what));
        if layout == Layout::Pairs && !slot.last {
            let (x, y) = (cell.x + w + 18., cell.y + h / 2.);
            sheet.say("→".into(), x, y + 9., 26., false, 0x8a8a90);
        }
    }
    if foot == 0. {
        sheet.grips.clear();
        sheet.fields.clear();
        sheet.blocks.clear();
    }
    sheet.level = across > 1 && layout != Layout::Pairs;
    sheet
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::RATIOS;

    #[test]
    fn all_stands_on_the_page_and_no_two_pictures_touch() {
        for (layout, ..) in Layout::ALL {
            for ratio in 0..RATIOS.len() {
                let board = Board {
                    layout,
                    ratio,
                    ..Default::default()
                };
                let sheet = Sheet::new(&board, 3, true);
                assert_eq!(sheet.cells.len(), per(layout));
                for (n, a) in sheet.cells.iter().enumerate() {
                    assert!((a.w / a.h - board.ratio()).abs() < 0.001);
                    assert!(a.x >= 0. && a.y >= 0.);
                    assert!(a.x + a.w <= sheet.w && a.y + a.h <= sheet.h);
                    for b in &sheet.cells[n + 1..] {
                        let apart = a.x + a.w <= b.x + 0.01 || a.y + a.h <= b.y + 0.01;
                        assert!(apart, "{layout:?} {ratio}");
                    }
                }
                for words in &sheet.words {
                    assert!(words.base < sheet.h && words.x < sheet.w, "{words:?}");
                }
                let first = 3 * per(layout) / if layout == Layout::Pairs { 2 } else { 1 } + 1;
                let first = first.to_string();
                assert!(sheet.words.iter().any(|w| w.text.starts_with(&first)));
            }
        }
    }

    #[test]
    fn text_is_cut_where_it_may_be_and_says_when_there_is_more() {
        let measure = |c: char| if c.is_ascii() { 0.5 } else { 1. };
        let lines = |text: &str, wide, most| wrap(text, wide, most, measure).join("|");
        assert_eq!(lines("她推开门走进来", 4., 9), "她推开门|走进来");
        // A full stop hangs, a word stays whole, and a bracket goes with what is in it.
        assert_eq!(lines("她推开门。走", 4., 9), "她推开门。|走");
        assert_eq!(lines("走进 kitchen 里", 5., 9), "走进|kitchen 里");
        assert_eq!(lines("她说好「不」", 4., 9), "她说好|「不」");
        assert_eq!(lines("abcdefghijkl", 4., 9), "abcdefgh|ijkl");
        assert_eq!(lines("一\n\n二\n", 4., 9), "一||二");
        assert_eq!(lines("她推开门走进来", 4., 1), "她推开…");
        assert_eq!(lines("一\n二\n三", 4., 2), "一|二…");
        assert_eq!(lines("", 4., 2), "");
        // Nothing is lost on the way.
        let text = "镜头从 the window 慢慢推近，停在她（侧脸）上，「别走！」她说。";
        for wide in 1..20 {
            let all = wrap(text, wide as f32, 99, measure).concat();
            let plain = |t: &str| t.replace(' ', "");
            assert_eq!(plain(&all), plain(text), "{wide}");
        }
        assert_eq!(wrap(&"长".repeat(50_000), 9., 3, measure).len(), 3);
    }

    #[test]
    fn what_is_known_of_a_shot_stands_on_its_page() {
        let mut board = Board::default();
        let shot = board.shot_mut(1);
        (shot.time, shot.act, shot.say) = (25, "她推门".into(), "谁？".into());
        for (layout, ..) in Layout::ALL {
            board.layout = layout;
            let sheet = Sheet::new(&board, 0, true);
            let thumbs = layout == Layout::Thumbs;
            let told: String = sheet.blocks.iter().map(|b| b.text.as_str()).collect();
            assert_eq!(told.contains("她推门") && told.contains("谁？"), !thumbs);
            assert!(sheet.words.iter().any(|w| w.text.starts_with("2.5")));
            for block in &sheet.blocks {
                let last = block.base + block.step * (block.lines - 1) as f32;
                assert!(block.x + block.wide <= sheet.w && last + 4. < sheet.h);
            }
            // Where it is pressed to be written is where it stands.
            for (area, shot, what) in &sheet.fields {
                assert!(area.w > 0. && area.h > 0. && *shot < sheet.shots.len());
                let inside = |b: &&Block| area.has(b.x, b.base);
                let of = sheet.blocks.iter().filter(inside).count();
                let says = *what != What::Time && *shot == 1;
                assert_eq!(of, usize::from(says), "{layout:?} {what:?} {shot}");
            }
            assert_eq!(sheet.grips.len(), sheet.shots.len());
            for cell in &sheet.cells {
                let on = |a: &Area| a.has(cell.x + cell.w / 2., cell.y + cell.h / 2.);
                assert_eq!(sheet.shots.iter().filter(|s| on(s)).count(), 1);
                assert!(!sheet.grips.iter().any(on) && !sheet.fields.iter().any(|f| on(&f.0)));
            }
        }
    }

    #[test]
    fn a_shot_is_put_between_the_two_it_is_held_at() {
        for (layout, ..) in Layout::ALL {
            let board = Board {
                layout,
                ..Default::default()
            };
            let sheet = Sheet::new(&board, 0, true);
            for (n, a) in sheet.shots.iter().enumerate() {
                let (x, y) = (a.x + a.w / 2., a.y + a.h / 2.);
                let near = |by: f32| match sheet.level {
                    true => sheet.between(x + a.w * by, y).0,
                    false => sheet.between(x, y + a.h * by).0,
                };
                assert_eq!((near(-0.3), near(0.3)), (n, n + 1), "{layout:?}");
            }
            let last = sheet.shots.len();
            assert_eq!(sheet.between(1e5, 1e5).0, last);
            assert_eq!(sheet.between(-1e5, -1e5).0, 0);
        }
    }

    #[test]
    fn for_a_program_there_are_only_the_pictures() {
        let mut board = crate::export::tests::sample();
        board.shot_mut(0).act = "x".into();
        for (layout, ..) in Layout::ALL {
            board.layout = layout;
            let sheet = Sheet::new(&board, 0, false);
            assert_eq!(sheet.cells.len(), per(layout));
            assert!(sheet.words.is_empty() && sheet.blocks.is_empty());
            // Of the pictures that have a drawing: the first, and in one layout the last of its shot.
            let framed = if layout == Layout::Pairs { 2 } else { 1 };
            assert_eq!(sheet.rules.len(), framed * 4, "{layout:?}");
            let last = sheet.cells[framed - 1];
            assert_eq!(sheet.end, last.y + last.h + MARGIN);
            assert!(sheet.fields.is_empty() && sheet.grips.is_empty());
        }
        board.shots.clear();
        let sheet = Sheet::new(&board, 0, false);
        assert_eq!((sheet.rules.len(), sheet.end), (0, sheet.h));
    }

    #[test]
    fn the_tag_of_a_shot_is_on_the_page() {
        let mut board = Board::default();
        board.shot_mut(1).size = "近景";
        board.shot_mut(1).way = "推";
        for (layout, ..) in Layout::ALL {
            board.layout = layout;
            let tags = Sheet::new(&board, 0, true).words;
            let tags = tags.iter().filter(|w| w.text == "近景 · 推").count();
            assert_eq!(tags, usize::from(layout != Layout::Thumbs), "{layout:?}");
        }
    }
}
