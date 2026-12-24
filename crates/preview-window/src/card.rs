//! What a window shows in place of a content: what there is to know of a file, a folder, a drive. Everything is written, and
//! nothing on it can be pressed. What is not known yet has its place already, so that what is read does not move when the
//! rest comes.

use std::borrow::Cow;
use std::cell::RefCell;
use std::ffi::OsStr;

use safe_read::count::ITEMS;
use safe_read::facts::{
    About, Aim, Bin, Count, Counting, Drive, DriveKind, Fact, Halt, Picture, Tree,
};
use safe_read::location::Location;
use safe_read::{Card, State, View, Why};

use crate::body::{Area, Body, Did, Motion, Scroll};
use crate::canvas::{Painter, Style};
use crate::desk::{Subject, What};
use crate::kinds::{self, Kind};
use crate::region::Region;
use crate::{open, system};

const COMING: &str = "正在获取…";
const UNKNOWN: &str = "无法取得";
const COUNTING: &str = "正在计算…";

#[derive(Clone, Debug, PartialEq)]
enum Part {
    /// Why there is no content.
    Reason(String),
    /// What it is, and that.
    Row(Cow<'static, str>, String),
    /// How full a disk is, from 0 to 1, or the place where that will be.
    Bar(Option<f32>),
    Note(String),
}

impl Part {
    /// In words, for who does not see it.
    fn says(&self) -> Option<String> {
        match self {
            Part::Reason(text) | Part::Note(text) => Some(text.clone()),
            Part::Row(label, value) => Some(format!("{label}：{}", value.replace('\n', "，"))),
            // The row before it says so.
            Part::Bar(_) => None,
        }
    }
}

/// See the module.
pub struct Info {
    parts: Vec<Part>,
    icon: Option<Picture>,
    /// There is more to come.
    coming: bool,
    /// Its numbers change all the time.
    counts: bool,
    scroll: Scroll,
    /// How high each part is when they are so wide: to find out takes a while when there is much of it.
    heights: RefCell<(f32, Vec<f32>)>,
    /// Where each was drawn last.
    places: RefCell<Vec<Area>>,
}

const EDGE: f32 = 24.0;
const ICON: f32 = 64.0;
const LABEL: f32 = 76.0;
const BETWEEN: f32 = 8.0;
const BAR: f32 = 8.0;
/// Wider than that, lines are hard to follow.
const MOST: f32 = 720.0;
/// Narrower than that there is no room beside the icon.
const LEAST: f32 = 340.0;
/// Room for what may be said below when a folder is counted.
const LATER: f32 = 108.0;

impl Info {
    /// None if there is no card to be seen.
    pub fn of(view: &View, subject: &Subject) -> Option<Info> {
        let State::Card(card) = &view.state else {
            return None;
        };
        let parts = parts(view, card, subject, &system::region(None));
        let counts = matches!(card.about, About::Folder(Tree::Counted(_, Counting::Going)));
        Some(Info {
            coming: counts || is_coming(card),
            counts,
            parts,
            icon: card.icon.clone(),
            scroll: Scroll::default(),
            heights: RefCell::default(),
            places: RefCell::default(),
        })
    }

    fn measure(&self, to: &Painter, width: f32) -> f32 {
        let mut heights = self.heights.borrow_mut();
        if heights.0 != width || heights.1.len() != self.parts.len() {
            let value = (width - LABEL).max(1.0);
            let high = |part: &Part| match part {
                Part::Reason(text) => to.height(text, Style::Title, width) + BETWEEN,
                Part::Row(_, text) => to.height(text, Style::Plain, value),
                Part::Bar(_) => BAR,
                Part::Note(text) => to.height(text, Style::Quiet, width),
            };
            *heights = (width, self.parts.iter().map(high).collect());
        }
        heights.1.iter().sum::<f32>() + BETWEEN * heights.1.len().saturating_sub(1) as f32
    }
}

/// Where the text begins in a window so wide, and how wide it is.
fn beside(width: f32) -> (f32, f32) {
    let edge = EDGE.max((width - MOST) / 2.0);
    let icon = if width >= LEAST { ICON + 20.0 } else { 0.0 };
    (edge + icon, (width - 2.0 * edge - icon).max(1.0))
}

impl Body for Info {
    fn height(&self, to: &Painter, width: f32) -> Option<f32> {
        let whole = self.measure(to, beside(width).1).max(ICON);
        let later = if self.counts { LATER } else { 0.0 };
        Some(whole + later + 2.0 * EDGE)
    }

    fn draw(&self, to: &Painter, area: Area) {
        let (from, width) = beside(area.w);
        let whole = self.measure(to, width).max(ICON) + 2.0 * EDGE;
        let mut y = area.y + EDGE - self.scroll.room(whole, area.h);
        if let Some(icon) = self.icon.as_ref().filter(|_| area.w >= LEAST) {
            let (x, w, h) = (area.x + from - ICON - 20.0, ICON, ICON);
            to.picture(icon, Area { x, y, w, h });
        }
        let mut places = self.places.borrow_mut();
        places.clear();
        for (part, &h) in self.parts.iter().zip(&self.heights.borrow().1) {
            let x = area.x + from;
            let at = Area { x, y, w: width, h };
            places.push(at);
            y += h + BETWEEN;
            if at.y > area.y + area.h || at.y + at.h < area.y {
                continue;
            }
            match part {
                Part::Reason(text) => to.left(text, Style::Title, at),
                Part::Row(label, text) => {
                    to.left(label, Style::Quiet, Area { w: LABEL, ..at });
                    let (x, w) = (x + LABEL, (width - LABEL).max(1.0));
                    to.left(text, Style::Plain, Area { x, w, ..at });
                }
                Part::Bar(Some(full)) => {
                    let (x, w) = (x + LABEL, (width - LABEL).max(1.0));
                    to.bar(Area { x, w, ..at }, *full);
                }
                Part::Bar(None) => {}
                Part::Note(text) => to.left(text, Style::Quiet, at),
            }
        }
    }

    fn says(&self) -> String {
        // While it counts, not what changes with every word of it.
        let steady = |part: &&Part| {
            let numbers = matches!(part, Part::Row(label, _) if COUNTED.contains(&&**label));
            !(self.counts && numbers)
        };
        let all = self.parts.iter().filter(steady).filter_map(Part::says);
        let all: Vec<_> = all.map(brief).collect();
        all.join("。")
    }

    fn rows(&self) -> Vec<(String, Area)> {
        let places = self.places.borrow();
        let rows = self.parts.iter().zip(places.iter());
        rows.filter_map(|(part, at)| Some((part.says()?, *at)))
            .collect()
    }

    fn is_complete(&self) -> bool {
        !self.coming
    }

    fn renew(&mut self, view: &View, subject: &Subject) -> bool {
        let Some(new) = Info::of(view, subject) else {
            return false;
        };
        let scroll = std::mem::take(&mut self.scroll);
        *self = Info { scroll, ..new };
        true
    }

    fn moved(&mut self, motion: Motion) -> Did {
        self.scroll.moved(motion)
    }

    fn scrolled(&mut self, by: f32) -> Did {
        self.scroll.by(by)
    }
}

/// As much of a line as is read aloud without being asked for, and as Windows takes for a window's name. Who goes to the
/// line has all of it.
pub(crate) fn brief(line: String) -> String {
    const MUCH: usize = 1_000;
    match line.char_indices().nth(MUCH) {
        Some((end, _)) => format!("{}……后面还有", &line[..end]),
        None => line,
    }
}

/// The rows that change while a folder is counted.
const COUNTED: [&str; 3] = ["文件", "文件夹", "总大小"];

fn fact<T>(fact: &Fact<T>, text: impl FnOnce(&T) -> String) -> String {
    match fact {
        Fact::Coming => COMING.into(),
        Fact::Is(known) => text(known),
        Fact::Unknown => UNKNOWN.into(),
    }
}

fn row(label: impl Into<Cow<'static, str>>, value: impl Into<String>) -> Part {
    Part::Row(label.into(), value.into())
}

fn is_coming(card: &Card) -> bool {
    let rest = match &card.about {
        About::Drive(drive) => drive.space == Fact::Coming,
        About::Computer(all) => all.is_empty() || all.iter().any(|d| d.space == Fact::Coming),
        About::Bin(bin) => *bin == Fact::Coming,
        // The kind of the others is not said.
        About::Folder(_) => false,
        _ => card.kind == Fact::Coming,
    };
    rest || card.size == Fact::Coming || card.modified == Fact::Coming
}

fn parts(view: &View, card: &Card, subject: &Subject, region: &Region) -> Vec<Part> {
    let mut parts: Vec<Part> = Vec::new();
    parts.extend(reason(card, subject).map(Part::Reason));
    parts.push(row("名称", name(view, card)));

    let known = |fact: &Fact<u64>, listed: Option<u64>| match (fact, listed) {
        // What File Explorer has in its list, if nothing else is known.
        (Fact::Unknown, Some(listed)) => Fact::Is(listed),
        (fact, _) => fact.clone(),
    };
    let size = known(&card.size, subject.size);
    let modified = known(&card.modified, subject.modified);
    let time = |t: &u64| system::time(*t, region).unwrap_or_else(|| UNKNOWN.into());
    let kind = || row("类型", word_for(card, subject));
    let size_row = || row("大小", fact(&size, |bytes| region.size(*bytes)));
    let modified_row = || row("修改时间", fact(&modified, time));
    match &card.about {
        About::File => {
            parts.push(kind());
            if let Some(Why::Elsewhere(target)) = &card.why {
                parts.push(row("目标", target.clone()));
            }
            parts.extend([size_row(), modified_row()]);
        }
        About::Shortcut(aim) => {
            parts.push(kind());
            let notes = shortcut(aim, &mut parts);
            parts.extend([size_row(), modified_row()]);
            parts.extend(notes.into_iter().map(Part::Note));
        }
        About::Folder(tree) => {
            parts.push(modified_row());
            folder(tree, region, &mut parts);
        }
        About::Drive(of) => drive(of, region, &mut parts),
        About::Computer(drives) => {
            if drives.is_empty() {
                parts.push(Part::Note(COMING.into()));
            }
            for drive in drives {
                one_of_all(drive, region, &mut parts);
            }
        }
        About::Bin(bin) => match bin {
            Fact::Is(Bin { items: 0, .. }) => parts.push(Part::Note("回收站是空的".into())),
            bin => {
                let items = fact(bin, |b| region.number(b.items));
                let bytes = fact(bin, |b| region.size(b.bytes));
                parts.extend([row("项目数", items), row("总大小", bytes)]);
            }
        },
        About::Item => {
            if let Fact::Is(_) = card.kind {
                parts.push(kind());
            }
            if let Fact::Is(_) = size {
                parts.push(size_row());
            }
            if let Fact::Is(_) = modified {
                parts.push(modified_row());
            }
        }
    }
    parts
}

fn name(view: &View, card: &Card) -> String {
    if let About::Drive(Drive {
        space: Fact::Is(space),
        ..
    }) = &card.about
    {
        if !space.label.is_empty() {
            return space.label.clone();
        }
    }
    view.name.clone()
}

fn reason(card: &Card, subject: &Subject) -> Option<String> {
    let why = card.why.as_ref()?;
    Some(match why {
        Why::Failed(reason) if subject.what == What::Folder => {
            let at = subject.path.as_ref().and_then(|p| Location::parse(p));
            let is_drive = at.is_some_and(|at| at.names().is_empty() && !at.is_share());
            let text = if is_drive {
                reason.of_drive()
            } else {
                reason.of_folder()
            };
            text.into()
        }
        why => why.text(),
    })
}

/// What Windows calls it, and that it is a program if that does not say so.
fn word_for(card: &Card, subject: &Subject) -> String {
    let is_link = matches!(card.about, About::Shortcut(_));
    let is_program = !is_link && open::may(subject) == Kind::Program;
    match &card.kind {
        Fact::Is(kind) if is_program && !kind.contains("程序") => format!("{kind}（程序）"),
        Fact::Unknown if is_program => "程序".into(),
        kind => fact(kind, String::clone),
    }
}

/// What is written in it goes to the `parts`, and what there is to say of that comes back.
fn shortcut(aim: &Aim, parts: &mut Vec<Part>) -> Vec<String> {
    let mut notes: Vec<String> = Vec::new();
    let none = match aim {
        Aim::At { targets, arguments } => {
            let labels: &[&str] = if targets.len() > 1 {
                notes.push("这个快捷方式记录了不止一个目标，彼此不同".into());
                &["目标 1", "目标 2", "目标 3"]
            } else {
                &["目标"]
            };
            for (n, target) in targets.iter().enumerate() {
                let label = labels.get(n).copied().unwrap_or("目标");
                parts.push(row(label, target));
            }
            if targets.is_empty() {
                parts.push(row("目标", "没有可以显示的路径"));
            }
            if targets.iter().any(|t| is_far(t)) {
                notes.push("目标在其他电脑上".into());
            }
            if targets.iter().any(|t| is_program(t)) {
                notes.push("目标是程序".into());
            }
            if let Some(arguments) = arguments {
                parts.push(row("参数", arguments));
            }
            let all = targets.iter().chain(arguments);
            if all
                .into_iter()
                .any(|text| text.trim_end().contains(&" ".repeat(8)))
            {
                notes.push("里面有一长串空格，空格后面还有内容".into());
            }
            return notes;
        }
        Aim::Nameless => "没有可以显示的路径",
        Aim::Damaged => "快捷方式已损坏，读不出目标",
        Aim::TooLarge => "快捷方式太大，没有读取它的目标",
    };
    parts.push(row("目标", none));
    notes
}

/// Without `file:` before it, and as Windows writes it.
fn path(target: &str) -> String {
    let scheme = target
        .get(..5)
        .is_some_and(|s| s.eq_ignore_ascii_case("file:"));
    let path = if scheme { &target[5..] } else { target };
    let path = path.replace('/', r"\");
    // `file:///C:/a` is this computer's, and so is `file://localhost/C:/a`.
    let own = [r"\\\", r"\\localhost\"].into_iter().find_map(|own| {
        let is_own = path.get(..own.len())?.eq_ignore_ascii_case(own);
        let here = &path[own.len()..];
        (is_own && (own.len() == 3 || here.get(1..2) == Some(":"))).then_some(here)
    });
    match own {
        Some(here) if scheme => here.into(),
        _ => path,
    }
}

fn is_web(target: &str) -> bool {
    let scheme = target.split_once(':').map(|(scheme, _)| scheme);
    scheme.is_some_and(|s| s.len() > 1 && !s.eq_ignore_ascii_case("file") && !s.contains('\\'))
}

fn is_far(target: &str) -> bool {
    let path = path(target).to_lowercase();
    let own = [r"\\?\", r"\\.\"].iter().any(|own| path.starts_with(own));
    !is_web(target) && (path.starts_with(r"\\?\unc\") || path.starts_with(r"\\") && !own)
}

fn is_program(target: &str) -> bool {
    let path = path(target);
    let name = path.rsplit('\\').next().unwrap_or(&path);
    !is_web(target) && kinds::of(OsStr::new(name), system::is_risky) == Kind::Program
}

fn folder(tree: &Tree, region: &Region, parts: &mut Vec<Part>) {
    let [files, folders, bytes] = COUNTED;
    let unknown = |parts: &mut Vec<Part>| {
        parts.extend(COUNTED.map(|label| row(label, UNKNOWN)));
    };
    let (count, counting) = match tree {
        Tree::Far => {
            return parts.push(Part::Note("网络文件夹不统计大小".into()));
        }
        Tree::Online => {
            unknown(parts);
            return parts.push(Part::Note("这个文件夹的清单只在线上，没有展开".into()));
        }
        Tree::Closed(reason) => {
            unknown(parts);
            return parts.push(Part::Note(reason.of_folder().into()));
        }
        Tree::Counted(count, counting) => (count, *counting),
    };
    let least = match counting {
        Counting::Going => false,
        Counting::Whole => count.misses(),
        Counting::Stopped(_) => true,
    };
    let least = if least { "至少 " } else { "" };
    parts.extend([
        row(files, format!("{least}{}", region.number(count.files))),
        row(folders, format!("{least}{}", region.number(count.folders))),
        row(bytes, format!("{least}{}", region.size(count.bytes))),
        Part::Note("总大小是文件大小的总和，不是实际占用的磁盘空间".into()),
    ]);
    if counting == Counting::Going {
        // The rest is said when it is done.
        return parts.push(Part::Note(COUNTING.into()));
    }
    let notes = notes(count, counting, region);
    parts.extend(notes.into_iter().map(Part::Note));
}

fn notes(count: &Count, counting: Counting, region: &Region) -> Vec<String> {
    let mut notes: Vec<String> = Vec::new();
    if let Counting::Stopped(halt) = counting {
        notes.push(match halt {
            Halt::Items => format!("已达到 {} 项，没有继续计算", region.number(ITEMS)),
            Halt::Time => "已计算 60 秒，没有继续".into(),
            Halt::Silence => "磁盘一直没有回应，没有继续计算".into(),
            Halt::Broken => "计算中断，没有完成".into(),
        });
    }
    let some = [
        (count.closed, "个文件夹无法读取"),
        (count.links, "个链接已略过，没有进入"),
        (count.unlisted, "个文件夹的清单只在线上，没有展开"),
        (count.online, "个文件的内容只在线上，按完整大小计入"),
    ];
    let some = some.into_iter().filter(|(n, _)| *n > 0);
    notes.extend(some.map(|(n, what)| format!("有 {} {what}", region.number(n))));
    notes
}

fn word(kind: DriveKind) -> &'static str {
    match kind {
        DriveKind::Fixed => "本地磁盘",
        DriveKind::Removable => "可移动磁盘",
        DriveKind::Network => "网络磁盘",
        DriveKind::Disc => "光盘驱动器",
        DriveKind::Memory => "内存磁盘",
    }
}

/// How full it is, as a word and for the bar.
fn full(total: u64, free: u64) -> (String, f32) {
    let used = total.saturating_sub(free);
    if total == 0 {
        return ("0%".into(), 0.0);
    }
    let percent = (u128::from(used) * 200 + u128::from(total)) / (u128::from(total) * 2);
    // Full and empty only if it is.
    let word = match (used, free) {
        (0, _) => "0%".into(),
        (_, 0) => "100%".into(),
        _ if percent == 0 => "不到 1%".into(),
        _ => format!("{}%", percent.min(99)),
    };
    (word, (used as f64 / total as f64) as f32)
}

fn drive(drive: &Drive, region: &Region, parts: &mut Vec<Part>) {
    let mut row = |label, value: String| parts.push(row(label, value));
    // A volume without a letter has a long name of Windows' own.
    row("代号", drive.name.trim_end_matches('\\').into());
    row("类型", word(drive.kind).into());
    let space = &drive.space;
    row("文件系统", fact(space, |s| s.system.clone()));
    row("总容量", fact(space, |s| region.size(s.total)));
    let free = |s: &safe_read::facts::Space| {
        let available = region.size(s.available);
        if s.limited {
            let free = region.about(s.free);
            format!("{available}，受配额限制；磁盘实际剩余 {free}")
        } else {
            available
        }
    };
    row("可用空间", fact(space, free));
    let of = |s: &safe_read::facts::Space| full(s.total, s.free);
    let used = |s: &safe_read::facts::Space| {
        let used = region.about(s.total - s.free);
        let whose = if s.limited { "整个磁盘" } else { "" };
        format!("{whose}已使用 {}（{used}）", of(s).0)
    };
    row("使用比例", fact(space, used));
    parts.push(Part::Bar(match space {
        Fact::Is(s) => Some(of(s).1),
        _ => None,
    }));
}

/// One of the drives of this computer.
fn one_of_all(drive: &Drive, region: &Region, parts: &mut Vec<Part>) {
    let what = word(drive.kind);
    let far = drive.kind == DriveKind::Network;
    let (text, bar) = match &drive.space {
        Fact::Is(s) => {
            let (used, bar) = full(s.total, s.free);
            let name = if s.label.is_empty() { what } else { &s.label };
            let limited = if s.limited { "，受配额限制" } else { "" };
            let (available, total) = (region.about(s.available), region.about(s.total));
            // The second line has room for the longest, so that what is below stays where it is.
            let text = format!("{name}，已使用 {used}{limited}\n可用 {available}，共 {total}");
            (text, Some(bar))
        }
        Fact::Coming => (format!("{what}\n{COMING}"), None),
        Fact::Unknown if far => (format!("{what}\n未查询容量"), None),
        Fact::Unknown => (format!("{what}\n目前无法读取"), None),
    };
    parts.push(row(drive.name.clone(), text));
    parts.push(Part::Bar(bar));
}

#[cfg(test)]
mod tests {
    use super::*;
    use safe_read::facts::Space;
    use safe_read::kind::Format;

    fn here() -> Region {
        Region::new(None, ".".into(), ",".into(), "3;0")
    }

    fn subject(name: &str, what: What) -> Subject {
        Subject {
            what,
            path: Some(format!(r"C:\a\{name}").into()),
            name: name.into(),
            title: name.into(),
            size: None,
            modified: None,
            id: Vec::new(),
        }
    }

    fn view(name: &str, card: Card) -> View {
        View {
            choice: 1,
            name: name.into(),
            state: State::Card(card),
            actual: None,
            changed: false,
            gone: false,
        }
    }

    fn lines(name: &str, what: What, card: &Card) -> Vec<String> {
        let parts = parts(
            &view(name, card.clone()),
            card,
            &subject(name, what),
            &here(),
        );
        parts.iter().filter_map(Part::says).collect()
    }

    fn file(why: Why) -> Card {
        Card {
            kind: Fact::Is("图片".into()),
            size: Fact::Is(1_536),
            ..Card::of(Some(why), About::File)
        }
    }

    #[test]
    fn a_file_has_its_reason_first_and_then_four_lines() {
        let card = file(Why::Unsupported(Some(Format::Png)));
        assert_eq!(
            lines("a.png", What::File, &card),
            [
                "暂不支持预览 PNG 文件",
                "名称：a.png",
                "类型：图片",
                "大小：1.5 KB（1,536 字节）",
                "修改时间：无法取得",
            ]
        );
        // What comes has its place, and what does not come has it too.
        let coming = Card {
            kind: Fact::Coming,
            ..card.clone()
        };
        assert_eq!(lines("a.png", What::File, &coming)[2], "类型：正在获取…");
        assert!(Info::of(&view("a", coming), &subject("a", What::File)).is_some_and(|i| i.coming));
        // Something of a time that was never set.
        let zero = Card {
            modified: Fact::Is(0),
            size: Fact::Is(0),
            ..card
        };
        let zero = lines("a.png", What::File, &zero);
        assert_eq!(zero[3..], ["大小：0 字节", "修改时间：无法取得"]);
    }

    #[test]
    fn a_program_says_that_it_is_one() {
        let kind = |name: &str, known: Fact<String>, about: About| {
            let card = Card {
                kind: known,
                ..Card::of(Some(Why::Unsupported(None)), about)
            };
            lines(name, What::File, &card)[2].clone()
        };
        let is = |kind: &str| Fact::Is(kind.to_string());
        assert_eq!(kind("a.exe", is("应用程序"), About::File), "类型：应用程序");
        assert_eq!(
            kind("a.pdf.exe", is("Application"), About::File),
            "类型：Application（程序）"
        );
        assert_eq!(
            kind("a.js", is("JS 文件"), About::File),
            "类型：JS 文件（程序）"
        );
        assert_eq!(kind("a.bat", Fact::Unknown, About::File), "类型：程序");
        assert_eq!(kind("a.txt", is("文本文档"), About::File), "类型：文本文档");
        let link = About::Shortcut(Aim::Damaged);
        assert_eq!(kind("a.lnk", is("快捷方式"), link), "类型：快捷方式");
    }

    #[test]
    fn a_shortcut_has_all_that_is_written_in_it() {
        let say = |targets: &[&str], arguments: Option<&str>| {
            let aim = Aim::At {
                targets: targets.iter().map(ToString::to_string).collect(),
                arguments: arguments.map(String::from),
            };
            let card = Card {
                why: Some(Why::Shortcut),
                about: About::Shortcut(aim),
                ..file(Why::Shortcut)
            };
            let lines = lines("a.lnk", What::File, &card);
            assert!(lines[0].contains("没有检查目标是否存在"));
            lines[3..].to_vec()
        };
        let hidden = format!("/a{}/evil", " ".repeat(300));
        let all = say(&[r"C:\no\a.exe"], Some(&hidden));
        assert_eq!(all[0], r"目标：C:\no\a.exe");
        assert_eq!(all[1], format!("参数：{hidden}"));
        assert_eq!(
            all[4..],
            ["目标是程序", "里面有一长串空格，空格后面还有内容"]
        );
        assert_eq!(say(&[r"C:\a.txt"], Some("/b c    ")).len(), 4);
        let two = say(&[r"C:\a.txt", r"\\server\share\b.txt"], None);
        assert_eq!(
            two[..2],
            [r"目标 1：C:\a.txt", r"目标 2：\\server\share\b.txt"]
        );
        assert!(two.contains(&"目标在其他电脑上".into()));
        let none = say(&[], Some("/x"));
        assert_eq!(none[..2], ["目标：没有可以显示的路径", "参数：/x"]);
    }

    #[test]
    fn targets_on_other_computers_and_programs_are_told_apart() {
        for (target, far, program) in [
            (r"\\server\share\a.exe", true, true),
            (r"\\?\UNC\server\share\a.txt", true, false),
            (r"\\?\C:\a.txt", false, false),
            ("file://server/share/a.exe", true, true),
            ("file://localhost/C:/a.txt", false, false),
            ("FILE://LocalHost/c:/a.txt", false, false),
            ("file://localhost.example/C:/a.txt", true, false),
            ("FILE:///C:/a.bat", false, true),
            (r"file:\\server\a.txt", true, false),
            (r"file:C:\a.txt", false, false),
            ("https://example.com/a.exe", false, false),
            ("steam://run/1", false, false),
            (r"C:\a.exe", false, true),
            ("文件", false, false),
        ] {
            assert_eq!(
                (is_far(target), is_program(target)),
                (far, program),
                "{target}"
            );
        }
    }

    fn folder_of(count: Count, counting: Counting) -> Vec<String> {
        let about = About::Folder(Tree::Counted(count, counting));
        let card = Card {
            modified: Fact::Unknown,
            ..Card::of(None, about)
        };
        lines("a", What::Folder, &card)
    }

    #[test]
    fn a_folder_that_was_not_counted_whole_says_no_less_than() {
        let count = Count {
            files: 1_234,
            folders: 5,
            bytes: 2_048,
            ..Count::default()
        };
        let before = [
            "名称：a",
            "修改时间：无法取得",
            "文件：1,234",
            "文件夹：5",
            "总大小：2 KB（2,048 字节）",
            "总大小是文件大小的总和，不是实际占用的磁盘空间",
        ];
        assert_eq!(folder_of(count, Counting::Whole), before);
        let going = folder_of(count, Counting::Going);
        assert_eq!(going[..6], before, "nothing moves when it is done");
        assert_eq!(going[6..], ["正在计算…"]);
        // Online is counted in full, so there is no less than that and no more.
        let online = Count { online: 2, ..count };
        let online = folder_of(online, Counting::Whole);
        assert_eq!(online[2], "文件：1,234");
        assert_eq!(online[6..], ["有 2 个文件的内容只在线上，按完整大小计入"]);
        for (count, note) in [
            (Count { closed: 3, ..count }, "有 3 个文件夹无法读取"),
            (
                Count {
                    links: 1_000,
                    ..count
                },
                "有 1,000 个链接已略过，没有进入",
            ),
            (
                Count {
                    unlisted: 1,
                    ..count
                },
                "有 1 个文件夹的清单只在线上，没有展开",
            ),
        ] {
            let lines = folder_of(count, Counting::Whole);
            assert_eq!(
                lines[2..5],
                [
                    "文件：至少 1,234",
                    "文件夹：至少 5",
                    "总大小：至少 2 KB（2,048 字节）"
                ]
            );
            assert_eq!(lines[6..], [note]);
            assert_eq!(folder_of(count, Counting::Going)[2], "文件：1,234");
        }
        for (halt, note) in [
            (Halt::Items, "已达到 500,000 项，没有继续计算"),
            (Halt::Time, "已计算 60 秒，没有继续"),
            (Halt::Silence, "磁盘一直没有回应，没有继续计算"),
            (Halt::Broken, "计算中断，没有完成"),
        ] {
            let lines = folder_of(count, Counting::Stopped(halt));
            assert_eq!((&*lines[2], &*lines[6]), ("文件：至少 1,234", note));
        }
    }

    #[test]
    fn a_folder_nobody_looked_into_has_no_numbers() {
        let of = |tree| lines("a", What::Folder, &Card::of(None, About::Folder(tree)));
        assert_eq!(of(Tree::Far)[2..], ["网络文件夹不统计大小"]);
        for tree in [Tree::Online, Tree::Closed(safe_read::Reason::NoPermission)] {
            let lines = of(tree);
            assert_eq!(
                lines[2..5],
                ["文件：无法取得", "文件夹：无法取得", "总大小：无法取得"]
            );
            assert!(!lines.concat().contains("至少"));
        }
        let why = Some(Why::Failed(safe_read::Reason::NotFound));
        let gone = lines("a", What::Folder, &Card::of(why, About::Item));
        assert_eq!(gone, ["找不到这个文件夹", "名称：a"]);
    }

    fn space(total: u64, free: u64, available: u64) -> Fact<Space> {
        Fact::Is(Space {
            label: "数据".into(),
            system: "NTFS".into(),
            total,
            free,
            available,
            limited: available < free,
        })
    }

    #[test]
    fn a_drives_numbers_go_with_each_other() {
        const GB: u64 = 1 << 30;
        let of = |space| {
            let (name, kind) = ("D:".into(), DriveKind::Fixed);
            let about = About::Drive(Drive { name, kind, space });
            lines("数据 (D:)", What::Folder, &Card::of(None, about))
        };
        let plain = of(space(100 * GB, 25 * GB, 25 * GB));
        assert_eq!(
            plain[..4],
            ["名称：数据", "代号：D:", "类型：本地磁盘", "文件系统：NTFS"]
        );
        assert!(plain[4].starts_with("总容量：100 GB（"));
        assert!(plain[5].starts_with("可用空间：25 GB（"));
        assert_eq!(plain[6], "使用比例：已使用 75%（75 GB）");
        // With a quota: how full the disk is goes by what is left of it, and not by what this person may use.
        let limited = of(space(100 * GB, 25 * GB, 10 * GB));
        assert!(limited[4].starts_with("总容量：100 GB（"));
        assert!(limited[5].starts_with("可用空间：10 GB（"));
        assert!(limited[5].ends_with("，受配额限制；磁盘实际剩余 25 GB"));
        assert_eq!(limited[6], "使用比例：整个磁盘已使用 75%（75 GB）");
        let unknown = of(Fact::Unknown);
        assert_eq!(unknown[0], "名称：数据 (D:)");
        assert_eq!(
            unknown[4..],
            [
                "总容量：无法取得",
                "可用空间：无法取得",
                "使用比例：无法取得"
            ]
        );
        for (total, free, word) in [
            (1_000, 1_000, "0%"),
            (1_000, 999, "不到 1%"),
            (1_000, 1, "99%"),
            (1_000, 0, "100%"),
            (1_000, 500, "50%"),
            (0, 0, "0%"),
            (u64::MAX, u64::MAX / 2, "50%"),
        ] {
            assert_eq!(full(total, free).0, word);
        }
    }

    #[test]
    fn this_computer_has_all_its_drives_and_their_places_do_not_change() {
        const GB: u64 = 1 << 30;
        let drive = |name: &str, kind, space| Drive {
            name: name.into(),
            kind,
            space,
        };
        let of = |c, d| {
            let far = drive("Z:", DriveKind::Network, Fact::Unknown);
            let all = vec![
                drive("C:", DriveKind::Fixed, c),
                drive("D:", DriveKind::Disc, d),
                far,
            ];
            let card = Card::of(None, About::Computer(all));
            parts(
                &view("此电脑", card.clone()),
                &card,
                &subject("", What::Other),
                &here(),
            )
        };
        let coming = of(Fact::Coming, Fact::Coming);
        let known = of(space(100 * GB, 25 * GB, 25 * GB), Fact::Unknown);
        assert_eq!(coming.len(), known.len());
        let lines = |parts: &[Part]| -> Vec<_> {
            let rows = parts.iter().filter_map(|part| match part {
                Part::Row(_, text) => Some(text.lines().count()),
                _ => None,
            });
            rows.collect()
        };
        assert_eq!(lines(&coming), lines(&known));
        let says: Vec<_> = known.iter().filter_map(Part::says).collect();
        assert_eq!(
            says,
            [
                "名称：此电脑",
                "C:：数据，已使用 75%，可用 25 GB，共 100 GB",
                "D:：光盘驱动器，目前无法读取",
                "Z:：网络磁盘，未查询容量",
            ]
        );
    }

    #[test]
    fn the_recycle_bin_is_empty_or_has_so_many() {
        let of = |bin| lines("回收站", What::Other, &Card::of(None, About::Bin(bin)));
        let (items, bytes) = (7, 1 << 20);
        assert_eq!(
            of(Fact::Is(Bin { items, bytes })),
            [
                "名称：回收站",
                "项目数：7",
                "总大小：1 MB（1,048,576 字节）"
            ]
        );
        let (items, bytes) = (0, 0);
        assert_eq!(of(Fact::Is(Bin { items, bytes }))[1..], ["回收站是空的"]);
        assert_eq!(of(Fact::Unknown)[1], "项目数：无法取得");
    }

    #[test]
    fn of_what_is_elsewhere_only_what_is_known_is_said() {
        let why = Some(Why::NoFile);
        assert_eq!(
            lines("DCIM", What::Other, &Card::of(why, About::Item)).len(),
            2
        );
        let far = Why::Elsewhere(r"\\server\share\a.txt".into());
        let mut listed = subject("a", What::File);
        listed.size = Some(3);
        let card = Card::of(Some(far), About::File);
        let parts = parts(&view("a", card.clone()), &card, &listed, &here());
        let all: Vec<_> = parts.iter().filter_map(Part::says).collect();
        assert!(all[0].contains("没有检查目标是否存在") && !all[0].contains("server"));
        assert_eq!(all[3], r"目标：\\server\share\a.txt");
        assert_eq!(all[4], "大小：3 字节", "as File Explorer has it");
    }

    #[test]
    fn a_long_line_is_all_there_and_read_aloud_in_part() {
        let targets = vec!["长".repeat(50_000)];
        let arguments = Some("/end".into());
        let about = About::Shortcut(Aim::At { targets, arguments });
        let card = Card::of(Some(Why::Shortcut), about);
        let info = Info::of(&view("a", card), &subject("a.lnk", What::File)).unwrap();
        let says = info.says();
        assert!(says.chars().count() < 1_500);
        assert!(says.contains("后面还有") && says.contains("参数：/end"));
        assert_eq!(brief("a".repeat(1_000)).len(), 1_000);
        let whole = info
            .parts
            .iter()
            .filter_map(Part::says)
            .map(|s| s.chars().count());
        assert_eq!(whole.max(), Some(50_003));
    }

    #[test]
    fn a_count_that_goes_on_is_not_read_aloud_number_by_number() {
        let of = |files, counting| {
            let count = Count {
                files,
                ..Count::default()
            };
            let card = Card::of(None, About::Folder(Tree::Counted(count, counting)));
            Info::of(&view("a", card), &subject("a", What::Folder)).unwrap()
        };
        let (one, two) = (of(1, Counting::Going), of(2, Counting::Going));
        assert_eq!(one.says(), two.says());
        assert!(one.says().contains("正在计算") && !one.is_complete());
        let done = of(2, Counting::Whole);
        assert!(done.says().contains("文件：2") && done.is_complete());
    }
}
