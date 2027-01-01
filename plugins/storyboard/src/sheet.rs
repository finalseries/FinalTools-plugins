//! Where things stand on a page: the screen and the picture that is copied are both drawn from this.

use lang::{tr, trf};

use crate::board::{seconds, Board, Layout, Shot};

pub const INK: u32 = 0x1c1c1e;
pub const RED: u32 = 0xd9372c;
pub const BLUE: u32 = 0x1f6fd6;
const GRAY: u32 = 0x55555b;
const RULE: u32 = 0xb9b9bf;
const EDGE: u32 = 0x2c2c30;
/// What stands before a name, the frame of a cell that has no shot, and lines to write on.
const FAINT: u32 = 0x77777e;
const BLANK: u32 = 0x9a9aa0;
const HAND: u32 = 0xc9c9cf;

const MARGIN: f32 = 30.;
/// How high the line is that says of which work a page is.
const NAMES: f32 = 38.;
/// How high the names of the columns are.
const HEAD: f32 = 34.;
/// How wide the columns of a Japanese board are beside the picture: the number before it, and what is done, what is heard
/// and how long it is after it.
const NUMBER: f32 = 52.;
const COLUMNS: [f32; 3] = [236., 170., 62.];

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
    /// One below the other: a text, its colour, and how many lines it may have.
    pub parts: Vec<(String, u32, usize)>,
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
        let mut all: Vec<Words> = Vec::new();
        for (text, color, most) in &self.parts {
            let room = self.lines.saturating_sub(all.len()).min(*most);
            if text.trim().is_empty() || room == 0 {
                continue;
            }
            for line in wrap(text, self.wide / self.size, room, &measure) {
                all.push(Words {
                    text: line,
                    x: self.x,
                    base: self.base + self.step * all.len() as f32,
                    size: self.size,
                    bold: false,
                    color: *color,
                    after: None,
                });
            }
        }
        all
    }
}

/// What can be written on the paper itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    Film,
    Scene,
    /// The number of this shot.
    Number(usize),
}

/// Where it is written.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub what: Entry,
    pub at: Area,
    /// Nothing is there, and nothing is printed that would say so.
    pub empty: bool,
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
    pub spots: Vec<Spot>,
}

/// How wide a text is about, when a letter is 1 high.
pub fn about(text: &str) -> f32 {
    let wide = |c: char| if c.is_ascii() { 0.57 } else { 1. };
    text.chars().map(wide).sum()
}

/// What there is room for of a text that is written so large.
fn short(text: &str, size: f32, room: f32) -> String {
    let text = text.trim();
    // Where it ends when 「…」 has to stand after it.
    let (mut wide, mut end) = (0., 0);
    for (n, c) in text.char_indices() {
        wide += about(c.encode_utf8(&mut [0; 4]));
        if wide * size > room {
            return format!("{}…", &text[..end]);
        }
        if (wide + 1.) * size <= room {
            end = n + c.len_utf8();
        }
    }
    text.into()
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
            // One language: marks of both, whatever the interface is in.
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
    /// A page of the board, counted from 0. With `lines` there is something to write on by hand, also where no shot is yet.
    pub fn new(board: &Board, page: usize, lines: bool) -> Sheet {
        // Thumbnails have no room for them.
        let lines = lines && board.layout != Layout::Thumbs;
        let mut sheet = match board.layout {
            Layout::Japanese => rows(board, page, lines),
            Layout::Grid => grid(board, page, lines, (3, 420., 26., 86.)),
            Layout::Thumbs => grid(board, page, lines, (5, 250., 18., 24.)),
            Layout::Pairs => grid(board, page, lines, (2, 560., 60., 66.)),
        };
        sheet.head(board, page, lines);
        sheet
    }

    /// Of which work and scene it is, and which page.
    fn head(&mut self, board: &Board, page: usize, lines: bool) {
        const SIZE: f32 = 14.;
        const GAP: f32 = 28.;
        let base = MARGIN + 15.;
        let right = trf!(
            "第 {} 页，共 {} 页",
            "Page {} of {}",
            page + 1,
            pages(board)
        );
        let wide = about(&right) * SIZE;
        let room = self.w - MARGIN * 2. - wide - 24.;
        self.say(right, self.w - MARGIN - wide, base, SIZE, false, GRAY);
        // A name, and a gap after it.
        let named = |name| about(name) * SIZE + 8.;
        let (film, scene) = (tr!("作品", "Film"), tr!("场次", "Scene"));
        // The name of the film has what the scene leaves of the line.
        let (least, most) = (90., 120.);
        let beside = about(&short(&board.scene, SIZE, most)) * SIZE;
        let beside = named(scene) + beside.max(if lines { least } else { 0. });
        let long = (room - 200.).min(room - named(film) - GAP - beside);
        let mut x = MARGIN;
        for (what, name, text, least, most) in [
            (Entry::Film, film, &board.film, 190., long),
            (Entry::Scene, scene, &board.scene, least, most),
        ] {
            let named = named(name);
            let text = short(text, SIZE, most.max(60.));
            let seen = lines || !text.is_empty();
            let least = match (lines, text.is_empty()) {
                (true, _) => least,
                (_, true) => 60.,
                _ => 0.,
            };
            let long = (about(&text) * SIZE).max(least);
            if seen {
                self.say(name.into(), x, base, SIZE, false, FAINT);
                self.say(text, x + named, base, SIZE, false, INK);
            }
            if lines {
                let y = MARGIN + 21.;
                self.rule((x + named - 2., y), (x + named + long, y), 1., HAND);
            }
            let at = Area {
                x: x - 4.,
                y: MARGIN - 5.,
                w: if seen { named + long + 10. } else { 64. },
                h: 28.,
            };
            self.spots.push(Spot {
                what,
                at,
                empty: !seen,
            });
            x += named + long + GAP;
        }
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

/// How many cells of the board have something in them, or could: there is always one.
fn filled(board: &Board) -> usize {
    let shots = board.used().max(1);
    match board.layout {
        Layout::Pairs => shots * 2,
        _ => shots,
    }
}

pub fn pages(board: &Board) -> usize {
    filled(board).div_ceil(per(board.layout))
}

fn rows(board: &Board, page: usize, lines: bool) -> Sheet {
    let per = per(Layout::Japanese);
    let w = (260. * board.ratio()).min(400.);
    let h = w / board.ratio();
    let beside: f32 = COLUMNS.iter().sum();
    let mut sheet = Sheet {
        w: MARGIN * 2. + NUMBER + w + beside,
        h: MARGIN * 2. + NAMES + HEAD + h * per as f32,
        ..Default::default()
    };
    let top = MARGIN + NAMES;
    let (right, bottom) = (sheet.w - MARGIN, sheet.h - MARGIN);
    let mut x = MARGIN;
    let [act, say, time] = COLUMNS;
    for (name, wide) in [
        (tr!("镜号", "Shot"), NUMBER),
        (tr!("画面", "Picture"), w),
        (tr!("内容", "Action"), act),
        (tr!("台词 / 音效", "Dialogue / Sound"), say),
        (tr!("秒", "Sec"), time),
    ] {
        sheet.say(name.into(), x + 8., top + 22., 13., true, GRAY);
        sheet.rule((x, top), (x, bottom), 1., RULE);
        x += wide;
    }
    sheet.rule((right, top), (right, bottom), 1., RULE);
    sheet.rule((MARGIN, top), (right, top), 1., RULE);
    for row in 0..=per {
        let y = top + HEAD + h * row as f32;
        sheet.rule((MARGIN, y), (right, y), 1., RULE);
    }
    for row in 0..per {
        let n = page * per + row;
        let there = n < filled(board);
        let y = top + HEAD + h * row as f32;
        let cell = Area {
            x: MARGIN + NUMBER,
            y,
            w,
            h,
        };
        sheet.cells.push(cell);
        if !there && !lines {
            continue;
        }
        sheet.frame(cell, 1.5, if there { EDGE } else { BLANK });
        let x = cell.x + w + 10.;
        let columns = [
            (&board.shot(n).act, 48., x, COLUMNS[0] - 24.),
            (&board.shot(n).say, 28., x + COLUMNS[0], COLUMNS[1] - 24.),
        ];
        for (text, down, x, wide) in columns {
            let room = ((h - 14. - down + 20.) / 20.).max(0.) as usize;
            if lines {
                for line in 0..room {
                    let y = y + down + 5. + 20. * line as f32;
                    sheet.rule((x, y), (x + wide + 2., y), 1., HAND);
                }
            }
            if !text.is_empty() {
                sheet.blocks.push(Block {
                    parts: vec![(text.clone(), INK, usize::MAX)],
                    x,
                    base: y + down,
                    step: 20.,
                    wide,
                    lines: room,
                    size: 13.,
                });
            }
        }
        if !there {
            continue;
        }
        let number = board.number(n).to_string();
        sheet.say(number, MARGIN + 10., y + 27., 19., true, INK);
        sheet.spots.push(Spot {
            what: Entry::Number(n),
            at: Area {
                x: MARGIN + 4.,
                y: y + 4.,
                w: 44.,
                h: 30.,
            },
            empty: false,
        });
        let shot = board.shot(n);
        sheet.tag(shot, x, y + 23., None);
        if shot.time > 0 {
            let x = right - COLUMNS[2] + 10.;
            sheet.say(seconds(shot.time), x, y + 27., 17., true, INK);
        }
    }
    sheet
}

/// Cells next to each other: how many, how wide, how far apart, and how much is below them.
fn grid(
    board: &Board,
    page: usize,
    lines: bool,
    (across, wide, gap, foot): (usize, f32, f32, f32),
) -> Sheet {
    let (layout, per) = (board.layout, per(board.layout));
    let down = per / across;
    let w = (wide * 0.75 * board.ratio()).min(wide);
    let h = w / board.ratio();
    let (n_across, n_down) = (across as f32, down as f32);
    let page_wide = MARGIN * 2. + w * n_across + gap * (n_across - 1.);
    let between = 14. * (n_down - 1.);
    // To write on by hand there is as much room as a sheet of A4 on its side has.
    let foot = if lines {
        let high = page_wide / 1.414 - MARGIN * 2. - NAMES - between;
        // And for two lines at least.
        (high / n_down - h).floor().max(foot).max(76.)
    } else {
        foot
    };
    let mut sheet = Sheet {
        w: page_wide,
        h: MARGIN * 2. + NAMES + (h + foot) * n_down + between,
        ..Default::default()
    };
    for i in 0..per {
        let n = page * per + i;
        let (slot, there) = (layout.slot(n), n < filled(board));
        let cell = Area {
            x: MARGIN + (i % across) as f32 * (w + gap),
            y: MARGIN + NAMES + (i / across) as f32 * (h + foot + 14.),
            w,
            h,
        };
        sheet.cells.push(cell);
        if !there && !lines {
            continue;
        }
        sheet.frame(cell, 1.5, if there { EDGE } else { BLANK });
        let (x, below) = (cell.x, cell.y + h);
        let step = if lines { 23. } else { 18. };
        let from = below + if lines { 32. } else { 28. };
        let most = ((foot - if lines { 30. } else { 28. }) / step).max(0.) as usize;
        if lines {
            for line in 0..most {
                let y = from + 18. + step * line as f32;
                sheet.rule((x, y), (x + w, y), 1., HAND);
            }
        }
        if !there {
            let unit = tr!("秒", "sec");
            let x = x + w - about(unit) * 13.;
            sheet.say(unit.into(), x, below + 19., 13., false, GRAY);
            continue;
        }
        let shot = board.shot(slot.shot);
        let mut name = board.number(slot.shot).to_string();
        if layout == Layout::Pairs {
            name += match slot.last {
                true => tr!(" 尾帧", " Last Frame"),
                false => tr!(" 首帧", " First Frame"),
            };
        }
        sheet.spots.push(Spot {
            what: Entry::Number(slot.shot),
            at: Area {
                x: x - 4.,
                y: below + 2.,
                w: (about(&name) * 14. + 8.).max(30.),
                h: 22.,
            },
            empty: false,
        });
        let base = below + 19.;
        sheet.say(name, x, base, 14., true, INK);
        // The two frames of a shot have one tag and one time, and what is done and said stands under one each.
        let thumbs = layout == Layout::Thumbs;
        if !slot.last {
            if !thumbs {
                sheet.tag(shot, x, base, Some(10.));
            }
            if shot.time > 0 {
                let time = trf!("{} 秒", "{} sec", seconds(shot.time));
                let x = x + w - about(&time) * 13.;
                sheet.say(time, x, base, 13., false, GRAY);
            }
        }
        if thumbs {
            continue;
        }
        // It leaves room for what is said, if there is something.
        let alone = lines || layout == Layout::Pairs || shot.say.trim().is_empty();
        let act = (shot.act.clone(), INK, if alone { most } else { 2 });
        let say = |color| (shot.say.clone(), color, most);
        let parts = match layout {
            Layout::Pairs if slot.last => vec![say(INK)],
            Layout::Pairs => vec![act],
            _ => vec![act, say(GRAY)],
        };
        if parts.iter().any(|p| !p.0.is_empty()) {
            sheet.blocks.push(Block {
                parts,
                x,
                base: from + 12.,
                step,
                wide: w,
                lines: most,
                size: 13.,
            });
        }
    }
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
                    before: 7,
                    ..Default::default()
                };
                let sheet = Sheet::new(&board, 0, ratio % 2 == 0);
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
                assert!(sheet.words.iter().any(|w| w.text.starts_with('8')));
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
            let sheet = Sheet::new(&board, 0, false);
            let thumbs = layout == Layout::Thumbs;
            let told: String = sheet
                .blocks
                .iter()
                .flat_map(|b| &b.parts)
                .map(|p| p.0.as_str())
                .collect();
            assert_eq!(told.contains("她推门") && told.contains("谁？"), !thumbs);
            assert!(sheet.words.iter().any(|w| w.text.starts_with("2.5")));
            for block in &sheet.blocks {
                let last = block.base + block.step * (block.lines - 1) as f32;
                assert!(block.x + block.wide <= sheet.w && last + 4. < sheet.h);
            }
        }
    }

    #[test]
    fn what_is_done_has_all_the_room_when_nothing_is_said() {
        let mut board = Board {
            layout: Layout::Grid,
            ..Default::default()
        };
        board.shot_mut(0).act = "她推门".into();
        let most = |board: &Board| {
            let block = &Sheet::new(board, 0, false).blocks[0];
            (block.parts[0].2, block.lines)
        };
        let (act, lines) = most(&board);
        assert!(act == lines && lines > 2);
        board.shot_mut(0).say = "谁？".into();
        assert_eq!(most(&board).0, 2);
    }

    #[test]
    fn a_long_name_is_cut_where_there_is_no_room() {
        assert_eq!(short(" 雨夜 ", 10., 20.), "雨夜");
        assert_eq!(short("雨夜里", 10., 30.), "雨夜里");
        assert_eq!(short("雨夜里", 10., 29.), "雨…");
        assert_eq!(short("雨夜", 10., 5.), "…");
    }

    #[test]
    fn the_tag_of_a_shot_is_on_the_page() {
        let mut board = Board::default();
        board.shot_mut(1).size = "近景";
        board.shot_mut(1).way = "推";
        for (layout, ..) in Layout::ALL {
            board.layout = layout;
            let tags = Sheet::new(&board, 0, false).words;
            let tags = tags.iter().filter(|w| w.text == "近景 · 推").count();
            assert_eq!(tags, usize::from(layout != Layout::Thumbs), "{layout:?}");
        }
    }

    #[test]
    fn a_page_says_of_what_it_is_and_can_be_written_on() {
        let mut board = Board {
            film: "很长的名字".repeat(40),
            scene: "3".into(),
            ..Default::default()
        };
        board.shot_mut(6).act = "她推门".into();
        for (layout, ..) in Layout::ALL {
            board.layout = layout;
            let last = pages(&board) - 1;
            let [plain, lines] = [false, true].map(|lines| Sheet::new(&board, last, lines));
            let says = |sheet: &Sheet, what: &str| sheet.words.iter().any(|w| w.text == what);
            assert!(says(&plain, "场次") && says(&plain, "3"));
            let page = format!("第 {0} 页，共 {0} 页", last + 1);
            assert!(says(&plain, &page), "{layout:?}");
            // The name is as long as there is room for it.
            let film = plain.words.iter().find(|w| w.text.ends_with('…')).unwrap();
            assert!(film.x + about(&film.text) * film.size < plain.w - 200.);
            if layout == Layout::Thumbs {
                assert_eq!(plain, lines);
                continue;
            }
            assert!(lines.rules.len() > plain.rules.len());
            assert!(lines.blocks.iter().all(|b| b.lines >= 2), "{layout:?}");
            // The places without a shot have a frame only when there are lines, and no number.
            let numbers = |s: &Sheet| {
                let all = s
                    .spots
                    .iter()
                    .filter(|s| matches!(s.what, Entry::Number(_)));
                all.count()
            };
            assert_eq!(numbers(&plain), numbers(&lines));
            assert!(numbers(&plain) < per(layout));
            for sheet in [&plain, &lines] {
                for spot in &sheet.spots {
                    assert!(spot.at.x >= 0. && spot.at.x + spot.at.w <= sheet.w);
                }
                assert!(sheet
                    .rules
                    .iter()
                    .all(|r| r.to.0 <= sheet.w && r.to.1 <= sheet.h));
            }
            if layout != Layout::Japanese {
                assert!((lines.w / lines.h - 1.414).abs() < 0.05, "{layout:?}");
            }
        }
        // Without a name there is nothing to read, but a place to write it.
        let sheet = Sheet::new(&Board::default(), 0, false);
        assert!(!sheet.words.iter().any(|w| w.text == "作品"));
        let empty = |what| sheet.spots.iter().any(|s| s.what == what && s.empty);
        assert!(empty(Entry::Film) && empty(Entry::Scene));
    }

    #[test]
    fn two_texts_below_each_other_share_the_lines() {
        let block = Block {
            parts: vec![
                ("一二三四五六".into(), INK, 2),
                ("七八九十".into(), GRAY, 9),
            ],
            x: 0.,
            base: 10.,
            step: 20.,
            wide: 40.,
            lines: 3,
            size: 13.,
        };
        let all = block.wrapped(|_| 1.);
        let all: Vec<_> = all
            .iter()
            .map(|w| (w.text.as_str(), w.base, w.color))
            .collect();
        assert_eq!(
            all,
            [
                ("一二三", 10., INK),
                ("四五六", 30., INK),
                ("七八…", 50., GRAY)
            ]
        );
    }

    #[test]
    fn a_page_in_english_has_no_chinese_and_no_names_that_lie_over_each_other() {
        let mut board = crate::export::tests::sample();
        let light = crate::board::Light {
            sun: Default::default(),
            to: crate::board::Dot {
                x: 300.,
                y: 9.,
                p: 0.,
            },
            depth: crate::board::Depth::Back,
            on: false,
        };
        let shot = board.shot_mut(0);
        (shot.time, shot.act, shot.say) = (25, "She waits.".into(), "“Hello?”".into());
        (board.film, board.scene) = ("The Late Letter".into(), "3A".into());
        lang::with(lang::Lang::En, || {
            for (layout, ..) in Layout::ALL {
                board.layout = layout;
                for lines in [false, true] {
                    let sheet = Sheet::new(&board, 0, lines);
                    for words in &sheet.words {
                        assert!(!lang::has_chinese(&words.text), "{}", words.text);
                        let end = words.x + about(&words.text) * words.size;
                        assert!(end < sheet.w - MARGIN + 1., "{} in {layout:?}", words.text);
                    }
                    let head = &sheet.words[sheet.words.len() - 5..];
                    let texts: Vec<_> = head.iter().map(|w| &*w.text).collect();
                    let want = ["Page 1 of 1", "Film", "The Late Letter", "Scene", "3A"];
                    assert_eq!(texts, want);
                    for two in head[1..].windows(2) {
                        let end = two[0].x + about(&two[0].text) * two[0].size;
                        assert!(two[1].x > end + 4., "{} {}", two[0].text, two[1].text);
                    }
                }
            }
            let words = crate::marks::label(&light, 1., 562.).unwrap();
            assert_eq!(words.text, "Backlight");
            assert_eq!(crate::marks::read(&light), "Backlight from the left");
        });
    }

    #[test]
    fn a_long_film_and_a_long_scene_leave_the_page_number_alone() {
        let mut board = crate::export::tests::sample();
        let page = |board: &Board, lines, film: &str, scene: &str| {
            let board = Board {
                film: film.into(),
                scene: scene.into(),
                ..board.clone()
            };
            let sheet = Sheet::new(&board, 0, lines);
            let head = &sheet.words[sheet.words.len() - 5..];
            let ends = head.iter().map(|w| (w.x, w.x + about(&w.text) * w.size));
            ends.collect::<Vec<_>>()
        };
        for lang in [lang::Lang::Zh, lang::Lang::En] {
            lang::with(lang, || {
                for (layout, ..) in Layout::ALL {
                    board.layout = layout;
                    for (lines, (film, scene)) in [false, true].into_iter().flat_map(|lines| {
                        let all = [
                            ("a".repeat(76), "b".repeat(15)),
                            ("a".repeat(300), "b".repeat(60)),
                            ("很".repeat(90), "长".repeat(30)),
                            ("a".repeat(300), "3".into()),
                        ];
                        all.map(|a| (lines, a))
                    }) {
                        let ends = page(&board, lines, &film, &scene);
                        let says = format!("{layout:?} {lines} {film} {scene}");
                        assert!(ends[4].1 < ends[0].0 - 8., "{says}");
                        assert!(ends[3].0 > ends[2].1 + 8., "{says}");
                    }
                }
            });
        }
        // With a short scene beside it a name in Chinese has all that it had.
        board.layout = Layout::Japanese;
        let ends = page(&board, false, &"很".repeat(90), "3");
        let room = ends[0].0 - 24. - MARGIN;
        assert!(ends[2].1 - ends[2].0 > room - 200. - 14., "{ends:?}");
    }
}
