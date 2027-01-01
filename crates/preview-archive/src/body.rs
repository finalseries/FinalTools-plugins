//! An archive in a window: what is in it, folder by folder, and what is known of the one that is selected. Nothing in it can
//! be opened.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::ffi::OsStr;
use std::time::Instant;

use lang::{tr, trf, Text};
use preview_text::encoding::Encoding;
use preview_window::body::{self, Area, Did, Hand, Menu, Motion, New, Own, NOTCH};
use preview_window::look::Color;
use preview_window::name::shorten;
use preview_window::{clock, region, time, Painter, Region, Style};
use safe_read::location::{extension, visible};
use safe_read::Content;

use crate::list::{Format, Head, Item, Kind, Mark, Packed, Record};
use crate::names::{Code, Reading};
use crate::time::Time;
use crate::tree::{self, Items, Node, Place, Sum, Tree, What, LETTERS};

const EDGE: f32 = 12.0;
const ROW: f32 = 28.0;
/// Further in for each folder it is in.
const DEEPER: f32 = 16.0;
const SIGN: f32 = 20.0;
/// Between those and the name, of which there is always room for so much.
const GAP: f32 = 6.0;
const LEAST_NAME: f32 = 100.0;
const SIZE: f32 = 92.0;
const TIME: f32 = 180.0;
/// So much there has to be of the names before there is room for anything beside them.
const NAME: f32 = 220.0;
/// The bar at the right that shows where one is.
const BAR: f32 = 12.0;
const LEAST_BAR: f32 = 28.0;
/// What is said of the one that is selected is as high as this, or as it has to be up to this part of the window.
/// A longer path is below all else there.
const LONG_PATH: usize = 400;
const LEAST_CARD: f32 = 74.0;
const MOST_CARD: f32 = 0.4;

/// One that is no smaller is odd when it is more than so many times as large as what it is packed in.
const LARGE: u64 = 10 << 20;
const TIMES: u128 = 1_000;

/// While more comes the list is made anew only after so many times as long as that took: there may be a lot in it.
const REST: u32 = 8;

/// More of a name is not drawn in one row, whatever room there is: so much of its beginning and of its end.
const BEGIN: usize = 400;
const END: usize = 40;

const READING: Text = Text::new("正在读取…", "Loading…");
const EMPTY: Text = Text::new("这个压缩文件是空的", "This archive is empty");
/// There may be something in it for all anybody knows.
const NONE: Text = Text::new(
    "没能列出里面的项目",
    "The items in this archive couldn’t be listed",
);
const UNKNOWN: Text = Text::new("未知", "Unknown");
const ONLY: Text = Text::new(
    "这里只列出清单，不会打开或解压里面的文件",
    "This is only a list. The files in it aren’t opened or extracted",
);

/// What an entry of the list is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sort {
    /// What holds those with names that lead elsewhere.
    Group,
    Folder,
    Link,
    Special,
    File,
}

impl Sort {
    fn text(self) -> &'static str {
        match self {
            Sort::Group => tr!("分组", "Group"),
            Sort::Folder => tr!("文件夹", "Folder"),
            Sort::Link => tr!("链接", "Link"),
            Sort::Special => tr!("特殊项目", "Special item"),
            Sort::File => tr!("文件", "File"),
        }
    }
}

pub struct Body {
    head: Option<Head>,
    items: Items,
    reading: Reading,
    marks: Vec<Mark>,
    tree: Tree,
    /// When it may be made anew, if there is more by now than is in it.
    due: Option<Instant>,
    /// Not before that.
    rests: Option<Instant>,
    /// Once all is read that is going to be.
    sum: Option<Sum>,
    coming: bool,
    partly: bool,
    /// The row that is selected.
    now: usize,
    /// The person went somewhere in it. Until then it is at its beginning, whatever comes there.
    touched: bool,
    /// How far the rows are moved up.
    up: Cell<f64>,
    /// The selected one is to be seen.
    follows: Cell<bool>,
    /// How far what is said of the selected one is moved up, and how far it can be.
    card_up: Cell<(f32, f32)>,
    /// Where the rows and that were drawn last.
    list: Cell<Area>,
    card: Cell<Area>,
    /// What was drawn, for who does not see it.
    drawn: RefCell<Vec<(String, Area)>>,
    /// How far below its upper end the bar is held.
    held: Option<f32>,
}

/// What the next body is told.
struct Kept(Option<Code>);

/// What a window makes of an archive.
pub fn make(new: &New) -> Box<dyn body::Body> {
    Box::new(Body::new(new, Encoding::of_system()))
}

/// Whether it is one, by what the process that read it says.
pub fn is_archive(content: &Content) -> bool {
    use safe_read::kind::Format as Is;
    matches!(
        content.format,
        Some(Is::Zip | Is::SevenZ | Is::Tar | Is::Gzip)
    )
}

impl Body {
    fn new(new: &New, system: Encoding) -> Body {
        let kept = new.kept.filter(|_| new.again);
        let kept = kept.and_then(|kept| kept.downcast_ref::<Kept>());
        let mut body = Body {
            head: None,
            items: Items::default(),
            reading: Reading::new(system, kept.and_then(|kept| kept.0)),
            marks: Vec::new(),
            tree: Tree::default(),
            due: None,
            rests: None,
            sum: None,
            coming: true,
            partly: false,
            now: 0,
            touched: false,
            up: Cell::new(0.0),
            follows: Cell::new(false),
            card_up: Cell::default(),
            list: Cell::default(),
            card: Cell::default(),
            drawn: RefCell::default(),
            held: None,
        };
        body.take(new.content);
        body
    }

    fn take(&mut self, content: &Content) {
        let new = content.parts.get(self.items.parts()..).unwrap_or_default();
        for part in new {
            let (head, marks, reading) = (&mut self.head, &mut self.marks, &mut self.reading);
            let other = |record: Record| match record {
                Record::Head(new) => *head = Some(new),
                Record::Mark(mark) if !marks.contains(&mark) => marks.push(mark),
                _ => {}
            };
            self.items.add(part, other, |item| {
                reading.hear(&item.name);
                item.target.iter().for_each(|target| reading.hear(target));
            });
        }
        self.partly = content.partial.is_some();
        self.coming = content.coming;
        let is_done = !self.coming && self.sum.is_none();
        if !new.is_empty() || is_done {
            let rests = self.rests.filter(|at| Instant::now() < *at);
            self.due = rests.filter(|_| self.coming);
            if self.due.is_none() {
                self.build();
            }
        }
    }

    /// Anew from all that is known by now. What is open stays so, and what one looks at where it is.
    fn build(&mut self) {
        let since = Instant::now();
        // All this by how the names were read until now.
        let place = |tree: &Tree, row: usize| {
            let n = tree.rows.get(row)?;
            Some(tree.place(&self.items, &self.reading, *n))
        };
        let top = (self.up.get() / f64::from(ROW)) as usize;
        // The selected one as long as it is seen, or else the first that is.
        let seen = (self.list.get().h / ROW) as usize;
        let is_seen = (top..=top + seen).contains(&self.now);
        let still = if is_seen { self.now } else { top };
        let (now, held) = (place(&self.tree, self.now), place(&self.tree, still));
        let opened = self.tree.opened(&self.items, &self.reading);
        self.reading.guess();
        let coming = self.coming;
        let (items, reading) = (&self.items, &self.reading);
        let shown = now.filter(|_| self.touched);
        // The two know nothing of each other, and the person waits for both.
        (self.tree, self.sum) = std::thread::scope(|scope| {
            let sum = (!coming).then(|| scope.spawn(|| tree::sum(items, reading)));
            let mut tree = Tree::new(items, reading);
            tree.open_all(items, reading, &opened);
            if let Some(place) = shown {
                tree.reveal(items, reading, place);
            }
            (tree, sum.and_then(|sum| sum.join().ok()))
        });
        if self.touched {
            let row = |place: Option<Place>| self.tree.row(items, reading, place?);
            let (now, held) = (row(now), row(held));
            if let Some(row) = held {
                let by = row as f64 - still as f64;
                self.up.set((self.up.get() + by * f64::from(ROW)).max(0.0));
            }
            self.now = now.unwrap_or(0);
        }
        self.due = None;
        self.rests = Some(Instant::now() + since.elapsed() * REST);
    }

    fn selected(&self) -> Option<u32> {
        self.tree.rows.get(self.now).copied()
    }

    fn select(&mut self, row: usize) -> Did {
        let row = row.min(self.tree.rows.len().saturating_sub(1));
        self.follows.set(true);
        let Some(n) = self.tree.rows.get(row).copied() else {
            return Did::Nothing;
        };
        if row == self.now && self.touched {
            // It may have been moved out of sight.
            return Did::Redraw;
        }
        self.now = row;
        self.touched = true;
        self.card_up.set((0.0, 0.0));
        Did::Aloud(self.said(n))
    }

    fn turn(&mut self) -> Did {
        let Some(n) = self.selected() else {
            return Did::Nothing;
        };
        if self.tree.node(n).what == What::One {
            return Did::Nothing;
        }
        self.touched = true;
        self.follows.set(true);
        self.tree.turn(&self.items, &self.reading, n);
        Did::Aloud(self.said(n))
    }

    /// The row at that height.
    fn row_at(&self, y: f32) -> Option<usize> {
        let list = self.list.get();
        let is_in = (list.y..list.y + list.h).contains(&y);
        let row = ((f64::from(y - list.y) + self.up.get()) / f64::from(ROW)) as usize;
        (is_in && row < self.tree.rows.len()).then_some(row)
    }

    /// Where the sign is that opens it.
    fn is_on_sign(&self, row: usize, x: f32) -> bool {
        let node = self.tree.node(self.tree.rows[row]);
        let from = inset(node.deep, self.list.get().w);
        node.what != What::One && x < from + SIGN
    }

    fn go(&mut self, up: f64) -> Did {
        let most = self.most();
        let up = up.clamp(0.0, most);
        self.follows.set(false);
        if up == self.up.replace(up) {
            return Did::Nothing;
        }
        self.touched = true;
        Did::Redraw
    }

    /// The rows can be moved up so far.
    fn most(&self) -> f64 {
        let whole = self.tree.rows.len() as f64 * f64::from(ROW);
        (whole - f64::from(self.list.get().h)).max(0.0)
    }

    /// The part of the bar that stands for what is seen: from where in the list, and how high.
    fn thumb(&self) -> Option<(f32, f32)> {
        let (list, most) = (self.list.get(), self.most());
        if most <= 0.0 {
            return None;
        }
        let part = f64::from(list.h) / (most + f64::from(list.h));
        let high = (list.h * part as f32).max(LEAST_BAR).min(list.h);
        let from = (self.up.get() / most) as f32 * (list.h - high);
        Some((from, high))
    }

    fn drag(&mut self, y: f32) -> Did {
        let (Some(held), Some((_, high))) = (self.held, self.thumb()) else {
            return Did::Nothing;
        };
        let list = self.list.get();
        let part = (y - list.y - held) / (list.h - high).max(1.0);
        self.go(self.most() * f64::from(part))
    }

    fn scroll_card(&mut self, by: f32) -> Did {
        let (up, most) = self.card_up.get();
        let to = (up + by).clamp(0.0, most);
        if to == up {
            return Did::Nothing;
        }
        self.card_up.set((to, most));
        Did::Redraw
    }

    fn encoding(&self) -> String {
        let guessed = if self.reading.chosen.is_none() {
            tr!("（推测）", " (guessed)")
        } else {
            ""
        };
        format!("{}{guessed}", self.reading.code().name())
    }
}

/// How far to the right a row begins in a window so wide. However deep it is, there is room for some of its name.
fn inset(deep: u8, width: f32) -> f32 {
    let room = Columns::of(width).name - 2.0 * SIGN - GAP - LEAST_NAME;
    EDGE + (f32::from(deep) * DEEPER).min((width * 0.35).min(room).max(0.0))
}

/// What is said of the items.
impl Body {
    fn is_large(&self, item: &Item) -> bool {
        let packed = match item.packed {
            Packed::Is(packed) => packed,
            Packed::Never | Packed::Unknown => self.head.map_or(u64::MAX, |head| head.size),
        };
        item.size.is_some_and(|size| is_large(size, packed))
    }

    fn is_odd(&self, node: &Node) -> bool {
        node.parent
            .is_some_and(|parent| self.tree.node(parent).what == What::Odd)
    }

    fn kind(&self, node: &Node) -> Sort {
        if node.what == What::Odd {
            return Sort::Group;
        }
        if node.what == What::Folder || self.items.is_folder(&self.reading, node.item) {
            return Sort::Folder;
        }
        match self.items.get(node.item).kind {
            Kind::Link => Sort::Link,
            Kind::Special => Sort::Special,
            _ => Sort::File,
        }
    }

    /// The words beside its name: whatever is out of the ordinary.
    fn words(&self, node: &Node) -> Vec<&'static str> {
        if node.what == What::Odd {
            return Vec::new();
        }
        let item = self.items.get(node.item);
        let kind = self.kind(node);
        let name = &item.name;
        let is_long = node.is_own
            && (name.end.is_some()
                || name.bytes.len() > LETTERS
                    && self.reading.text(name.bytes, name.sure).chars().count() > LETTERS);
        let own = node.is_own;
        [
            (matches!(kind, Sort::Link | Sort::Special), kind.text()),
            (own && item.locked, tr!("已加密", "Encrypted")),
            (node.again, tr!("重复", "Duplicate")),
            (self.is_odd(node), tr!("名称异常", "Unusual name")),
            (is_long, tr!("名称不完整", "Name cut off")),
            (
                kind != Sort::Folder && self.is_large(&item),
                tr!("大小异常", "Unusual size"),
            ),
            (
                own && item.rough,
                tr!("大小可能不准确", "Size may be wrong"),
            ),
        ]
        .into_iter()
        .filter_map(|(is, word)| is.then_some(word))
        .collect()
    }

    fn time(&self, node: &Node, region: &Region) -> String {
        let of = self.items.get(node.item).time.filter(|_| node.is_own);
        let text = of.and_then(|of| match of {
            Time::World(units) => time(units, region),
            Time::Local(c) => {
                let rest = [c.month, c.day, c.hour, c.minute, c.second].map(u16::from);
                clock(
                    [c.year, rest[0], rest[1], rest[2], rest[3], rest[4]],
                    region,
                )
            }
        });
        text.unwrap_or_else(|| UNKNOWN.into())
    }

    /// How large it says it is, and what it is packed in. Nothing for a folder. `size` is how a number is written.
    fn sizes(&self, node: &Node, size: impl Fn(u64) -> String) -> Option<[String; 2]> {
        if matches!(self.kind(node), Sort::Group | Sort::Folder) {
            return None;
        }
        let item = self.items.get(node.item);
        let packed = match item.packed {
            Packed::Is(packed) => size(packed),
            Packed::Never => tr!("不适用", "N/A").into(),
            Packed::Unknown => UNKNOWN.into(),
        };
        Some([item.size.map_or_else(|| UNKNOWN.into(), size), packed])
    }

    /// Where a link leads.
    fn target(&self, node: &Node) -> Option<String> {
        let item = self.items.get(node.item);
        if self.kind(node) != Sort::Link {
            return None;
        }
        let Some(target) = item.target else {
            return Some(
                tr!(
                    "目标：压缩文件的清单没有记录",
                    "Target: Not recorded in the archive"
                )
                .into(),
            );
        };
        let text = self.reading.text(target.bytes, target.sure);
        let (text, end) = tree::shorten(&self.reading, &target, text, true);
        Some(trf!("目标：{}", "Target: {}", whole(&text, end)))
    }

    fn level(&self, node: &Node) -> String {
        trf!("第 {} 层", "Level {}", node.deep + 1)
    }

    /// The whole of a row, for who does not see it.
    fn said(&self, n: u32) -> String {
        let (node, region) = (self.tree.node(n), region(None));
        let label = self.tree.label(&self.items, &self.reading, n);
        let mut says = vec![visible(&clip(&label)), self.kind(node).text().into()];
        says.push(self.level(node));
        if node.what != What::One {
            says.push(if node.open {
                {
                    let inside = self.tree.inside(n);
                    trf!(
                        zh: ("已展开，{inside} 项"),
                        en: ("Expanded, {}", lang::count(inside, "item", "items")),
                    )
                }
            } else {
                tr!("已收合", "Collapsed").into()
            });
        }
        if let Some([size, packed]) = self.sizes(node, |size| region.about(size)) {
            says.push(trf!(
                "大小 {size}，压缩后 {packed}",
                "Size: {size}, Compressed: {packed}"
            ));
        }
        // What kind it is was said.
        let words = self.words(node).into_iter();
        says.extend(
            words
                .filter(|w| *w != self.kind(node).text())
                .map(String::from),
        );
        if node.what != What::Odd {
            says.push(trf!(
                "修改时间 {}",
                "Modified: {}",
                self.time(node, &region)
            ));
        }
        says.extend(self.target(node));
        says.join(tr!("，", ", "))
    }

    /// The same for the lower part of the window, with all of its name.
    fn described(&self, n: u32) -> Vec<(Style, String)> {
        let (node, region) = (self.tree.node(n), region(None));
        if node.what == What::Odd {
            let says = tr!("这些项目的名称会指到解压位置以外，或带有磁盘代号、冒号。它们只以文字列出。", "The names of these items point outside the folder they’re extracted to, or contain a drive letter or colon. They’re listed as text only.");
            let name = self.tree.label(&self.items, &self.reading, n);
            return vec![(Style::Plain, name), (Style::Quiet, says.into())];
        }
        let (path, end) = self.tree.path(&self.items, &self.reading, n);
        let mut facts = vec![self.kind(node).text().to_string()];
        if let Some([size, packed]) = self.sizes(node, |size| region.size(size)) {
            facts.push(trf!("大小 {size}", "Size: {size}"));
            facts.push(trf!("压缩后 {packed}", "Compressed: {packed}"));
        }
        facts.push(trf!(
            "修改时间 {}",
            "Modified: {}",
            self.time(node, &region)
        ));
        // The number of it does not stand in a row of its own.
        facts.push(self.level(node).replace(' ', "\u{A0}"));
        let is_long = path.chars().count() > LONG_PATH;
        let path = (Style::Plain, whole(&path, end));
        let mut all = vec![(Style::Quiet, facts.join(" · "))];
        if !is_long {
            all.insert(0, path.clone());
        }
        let words = self.words(node).join(" · ");
        all.extend(self.target(node).map(|target| (Style::Plain, target)));
        if !words.is_empty() {
            all.push((Style::Plain, words));
        }
        if is_long {
            all.push(path);
        }
        all
    }

    /// What is there instead of a list without anything in it.
    fn nothing(&self) -> &'static str {
        if self.coming {
            READING.s()
        } else if self.partly || !self.marks.is_empty() {
            NONE.s()
        } else {
            EMPTY.s()
        }
    }

    /// What there is to know of the archive as such.
    fn summary(&self) -> Vec<String> {
        let region = region(None);
        let Some(head) = self.head else {
            return vec![READING.into()];
        };
        let format = match head.format {
            Format::Zip => "ZIP",
            Format::Tar => "TAR",
            Format::TarGz => tr!("TAR（GZIP 压缩）", "TAR (GZIP)"),
            Format::Gz => "GZIP",
            Format::SevenZ => "7z",
        };
        let mut first = vec![format.to_string(), region.about(head.size)];
        let Some(sum) = self.sum else {
            first.push(READING.into());
            return vec![first.join(" · ")];
        };
        let least = if self.partly {
            tr!("至少 ", "At least ")
        } else {
            ""
        };
        for (count, what, one, many, always) in [
            (sum.files, Sort::File, "file", "files", true),
            (sum.folders, Sort::Folder, "folder", "folders", true),
            (sum.links, Sort::Link, "link", "links", false),
            (
                sum.others,
                Sort::Special,
                "special item",
                "special items",
                false,
            ),
        ] {
            if always || count > 0 {
                let number = region.number(count);
                first.push(trf!(
                    zh: ("{least}{number} 个{}", what.text()),
                    en: ("{least}{number} {}", if count == 1 { one } else { many }),
                ));
            }
        }
        if sum.locked {
            first.push(tr!("有加密的项目", "Has encrypted items").into());
        }
        let size = match sum.size {
            None => tr!(
                "解压后的总大小超出可计算的范围",
                "The extracted size is too large to calculate"
            )
            .into(),
            Some(size) if sum.unknown > 0 => {
                let (size, unknown) = (region.about(size), region.number(sum.unknown));
                let items = if sum.unknown == 1 { "item" } else { "items" };
                trf!(
                    zh: ("解压后共至少 {size}，另有 {unknown} 个大小未知"),
                    en: ("At least {size} extracted, plus {unknown} {items} of unknown size"),
                )
            }
            Some(size) if self.partly => trf!(
                "解压后共至少 {}",
                "At least {} extracted",
                region.about(size)
            ),
            Some(size) => trf!("解压后共 {}", "{} extracted", region.about(size)),
        };
        let mut second = trf!(
            "{size}（压缩文件里写的，没有实际验证）",
            "{size} (as stated in the archive, not verified)"
        );
        if sum.size.is_none_or(|size| is_large(size, head.size)) {
            second.push_str(tr!(" · 总大小异常", " · Unusual total size"));
        }
        vec![first.join(" · "), second]
    }
}

fn is_large(size: u64, packed: u64) -> bool {
    size >= LARGE && u128::from(size) > TIMES * u128::from(packed)
}

/// A name as it is seen, with what nobody would see of it. How one ends that is not seen whole is said first.
fn whole(text: &str, end: Option<String>) -> String {
    match end {
        Some(end) => trf!(
            "名称太长，只显示前 4,096 个字符。最后 32 个字符：{}\n{}", "This name is too long. Only the first 4,096 characters are shown. The last 32 are: {}\n{}",
            visible(&end),
            visible(text)
        ),
        None => visible(text),
    }
}

/// Of a very long name what there may be room for.
fn clip(name: &str) -> String {
    let count = name.chars().count();
    if count <= BEGIN + END {
        return name.into();
    }
    let begin = name.chars().take(BEGIN);
    begin
        .chain(['…'])
        .chain(name.chars().skip(count - END))
        .collect()
}

/// By the last extension of its name.
fn sign_of(name: &str) -> &'static str {
    let extension = extension(OsStr::new(name)).unwrap_or_default();
    match extension.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "avif" | "heic" | "ico" | "svg"
        | "tif" | "tiff" | "psd" => "\u{E8B9}",
        "mp4" | "mkv" | "mov" | "avi" | "wmv" | "webm" | "m4v" => "\u{E8B2}",
        "mp3" | "flac" | "wav" | "m4a" | "aac" | "ogg" | "opus" | "wma" => "\u{E8D6}",
        "zip" | "7z" | "rar" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "zst" | "cab" | "iso" => {
            "\u{F012}"
        }
        "exe" | "msi" | "bat" | "cmd" | "ps1" | "com" | "scr" | "dll" | "msix" | "vbs" | "lnk" => {
            "\u{E756}"
        }
        "rs" | "c" | "h" | "cpp" | "hpp" | "cs" | "java" | "js" | "ts" | "tsx" | "jsx" | "py"
        | "go" | "rb" | "php" | "html" | "css" | "json" | "xml" | "yaml" | "yml" | "toml"
        | "sh" | "sql" | "kt" | "swift" | "lua" => "\u{E943}",
        "ttf" | "otf" | "ttc" | "woff" | "woff2" => "\u{E8D2}",
        "txt" | "md" | "log" | "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "csv"
        | "rtf" | "epub" => "\u{E8A5}",
        _ => "\u{E7C3}",
    }
}

/// Which columns there is room for, from the right edge on.
struct Columns {
    name: f32,
    size: bool,
    packed: bool,
    time: bool,
}

impl Columns {
    fn of(width: f32) -> Columns {
        let mut name = width - 2.0 * EDGE - BAR;
        let mut has = |wide: f32| {
            let is = name - wide >= NAME;
            name -= if is { wide } else { 0.0 };
            is
        };
        let (size, time, packed) = (has(SIZE), has(TIME), has(SIZE));
        Columns {
            name,
            size,
            packed,
            time,
        }
    }

    /// What is written in each, and where it is in a row.
    fn cells<'a>(&self, row: Area, [size, packed, time]: [&'a str; 3]) -> Vec<(&'a str, Area)> {
        let mut x = row.x + EDGE + self.name;
        let all = [
            (self.size, SIZE, size),
            (self.packed, SIZE, packed),
            (self.time, TIME, time),
        ];
        let mut cells = Vec::new();
        for (_, wide, text) in all.into_iter().filter(|(has, ..)| *has) {
            let w = wide - EDGE;
            cells.push((
                text,
                Area {
                    x: x + EDGE,
                    w,
                    ..row
                },
            ));
            x += wide;
        }
        cells
    }
}

/// How it is drawn.
impl Body {
    fn draw_row(&self, to: &Painter, columns: &Columns, n: u32, row: Area, is_now: bool) {
        let look = to.look;
        let node = self.tree.node(n);
        let (text, quiet): (Color, Color) = if is_now {
            to.fill(row, look.on);
            (look.on_on, look.on_on)
        } else {
            (look.text, look.quiet)
        };
        let mut x = row.x + inset(node.deep, row.w);
        let end = row.x + EDGE + columns.name;
        let mut sign = |sign: &str| {
            to.sign(sign, quiet, Area { x, w: SIGN, ..row });
            x += SIGN;
        };
        match (node.what, node.open) {
            (What::One, _) => sign(""),
            (_, true) => sign("\u{E70D}"),
            (_, false) => sign("\u{E76C}"),
        }
        let label = clip(&self.tree.label(&self.items, &self.reading, n));
        sign(match self.kind(node) {
            Sort::Group => "\u{E7BA}",
            Sort::Folder if node.open => "\u{E838}",
            Sort::Folder => "\u{E8B7}",
            Sort::Link => "\u{E71B}",
            Sort::Special => "\u{E9CE}",
            Sort::File => sign_of(&label),
        });
        x += GAP;
        let words = self.words(node).join(" · ");
        // The name has at least half of the room, and whatever the words leave.
        let room = (end - x).max(0.0);
        let beside = if words.is_empty() {
            0.0
        } else {
            (to.width(&words) + EDGE).min(room / 2.0)
        };
        let name = visible(&label);
        let short = shorten(&name, (room - beside) as i32, |name| to.width(name) as i32);
        let w = room - beside;
        to.row(&short, text, Area { x, w, ..row }, false);
        if beside > 0.0 {
            let words = shorten(&words, (beside - EDGE) as i32, |w| to.width(w) as i32);
            let x = x + to.width(&short).min(w) + EDGE;
            to.row(
                &words,
                quiet,
                Area {
                    x,
                    w: end - x,
                    ..row
                },
                false,
            );
        }
        let region = region(None);
        let sizes = self.sizes(node, |size| region.about(size));
        let [size, packed] = sizes.unwrap_or_else(|| ["–", "–"].map(String::from));
        let time = if node.what == What::Odd {
            "–".into()
        } else {
            self.time(node, &region)
        };
        for (cell, at) in columns.cells(row, [&size, &packed, &time]) {
            to.row(cell, quiet, at, true);
        }
    }

    /// What is known of the selected one, at the lower edge. Gives how high it is.
    fn draw_card(&self, to: &Painter, area: Area) -> f32 {
        let Some(n) = self.selected() else {
            self.card.set(Area::default());
            return 0.0;
        };
        let lines = self.described(n);
        let w = (area.w - 2.0 * EDGE - BAR).max(1.0);
        let heights: Vec<f32> = lines
            .iter()
            .map(|(style, text)| to.height(text, *style, w))
            .collect();
        let whole = heights.iter().sum::<f32>() + 4.0 * lines.len() as f32 + EDGE;
        let h = whole.min(area.h * MOST_CARD).max(LEAST_CARD).min(area.h);
        let at = Area {
            y: area.y + area.h - h,
            h,
            ..area
        };
        self.card.set(at);
        to.fill(Area { h: 1.0, ..at }, to.look.line);
        let most = (whole - h).max(0.0);
        let up = self.card_up.get().0.min(most);
        self.card_up.set((up, most));
        let inside = Area {
            y: at.y + 1.0,
            h: at.h - 1.0,
            ..at
        };
        to.within(inside, || {
            let mut y = at.y + EDGE / 2.0 + 2.0 - up;
            for ((style, text), h) in lines.iter().zip(heights) {
                let x = at.x + EDGE;
                to.left(text, *style, Area { x, y, w, h });
                y += h + 4.0;
            }
        });
        if most > 0.0 {
            let high = (h * h / whole).max(LEAST_BAR);
            let y = at.y + up / most * (h - high);
            bar(to, at, y, high);
        }
        h
    }
}

/// At the right edge of that.
fn bar(to: &Painter, of: Area, y: f32, h: f32) {
    let (x, w) = (of.x + of.w - BAR + 3.0, BAR - 6.0);
    to.fill(Area { x, y, w, h }, to.look.quiet);
}

impl body::Body for Body {
    fn draw(&self, to: &Painter, area: Area) {
        let look = to.look;
        let mut drawn = Vec::new();
        let w = (area.w - 2.0 * EDGE).max(1.0);
        let mut y = area.y + EDGE / 2.0;
        for line in self.summary() {
            let h = to.height(&line, Style::Plain, w);
            let at = Area {
                x: area.x + EDGE,
                y,
                w,
                h,
            };
            to.left(&line, Style::Plain, at);
            drawn.push((line, at));
            y += h + 2.0;
        }
        y += 4.0;
        let below = Area {
            y,
            h: (area.y + area.h - y).max(0.0),
            ..area
        };
        if self.tree.rows.is_empty() {
            self.list.set(Area::default());
            self.card.set(Area::default());
            let text = self.nothing();
            let h = to.height(text, Style::Title, w);
            let y = y + ((below.h - h) / 2.0).max(0.0);
            let at = Area { y, h, ..below };
            to.text(text, Style::Title, at);
            drawn.push((text.into(), at));
            self.drawn.replace(drawn);
            return;
        }
        let columns = Columns::of(area.w);
        let head = Area { h: ROW, ..below };
        to.fill(Area { h: 1.0, ..head }, look.line);
        let name = Area {
            x: head.x + EDGE,
            w: columns.name,
            ..head
        };
        to.row(tr!("名称", "Name"), look.quiet, name, false);
        for (cell, at) in columns.cells(
            head,
            [
                tr!("大小", "Size"),
                tr!("压缩后", "Compressed"),
                tr!("修改时间", "Modified"),
            ],
        ) {
            to.row(cell, look.quiet, at, true);
        }
        let card = self.draw_card(to, below);
        let list = Area {
            y: y + ROW,
            h: (below.h - ROW - card).max(0.0),
            ..area
        };
        self.list.set(list);
        let (row, high) = (f64::from(ROW), f64::from(list.h));
        let mut up = self.up.get();
        if self.follows.replace(false) {
            let at = self.now as f64 * row;
            up = up.min(at).max(at + row - high);
        }
        self.up.set(up.clamp(0.0, self.most()));
        let up = self.up.get();
        let first = (up / row) as usize;
        to.within(list, || {
            let rows = self.tree.rows.iter().enumerate().skip(first);
            for (number, n) in rows {
                let y = (number as f64 * row - up) as f32;
                if y >= list.h {
                    break;
                }
                let at = Area {
                    y: list.y + y,
                    h: ROW,
                    ..list
                };
                let is_now = number == self.now;
                self.draw_row(to, &columns, *n, at, is_now);
                let mut says = self.said(*n);
                if is_now {
                    says.push_str(tr!("，已选取", ", Selected"));
                }
                drawn.push((says, at));
            }
        });
        if let Some((from, high)) = self.thumb() {
            bar(to, list, list.y + from, high);
        }
        self.drawn.replace(drawn);
    }

    fn says(&self) -> String {
        // While it is read, nothing that changes with every one of them.
        let mut says = self.summary();
        if self.tree.rows.is_empty() && !self.coming {
            says.push(self.nothing().into());
        }
        if self.reading.is_unsure() {
            says.push(trf!("名称编码 {}", "Name encoding {}", self.encoding()));
        }
        if let Some(n) = self.selected().filter(|_| self.touched) {
            says.push(trf!("已选取：{}", "Selected: {}", self.said(n)));
        }
        preview_window::sentences(says)
    }

    fn rows(&self) -> Vec<(String, Area)> {
        self.drawn.borrow().clone()
    }

    fn more(&mut self, content: &Content) {
        self.take(content);
    }

    fn is_complete(&self) -> bool {
        !self.coming
    }

    fn moved(&mut self, motion: Motion) -> Did {
        let page = ((self.list.get().h / ROW) as usize).max(2) - 1;
        let Some(n) = self.selected() else {
            return Did::Nothing;
        };
        let node = self.tree.node(n);
        match motion {
            // The first key is for the one it begins with.
            Motion::Up | Motion::Down if !self.touched => self.select(self.now),
            Motion::Up => self.select(self.now.saturating_sub(1)),
            Motion::Down => self.select(self.now + 1),
            Motion::PageUp => self.select(self.now.saturating_sub(page)),
            Motion::PageDown => self.select(self.now + page),
            Motion::Home => self.select(0),
            Motion::End => self.select(usize::MAX),
            Motion::Right if node.what != What::One && !node.open => self.turn(),
            Motion::Right if self.tree.inside(n) > 0 => self.select(self.now + 1),
            Motion::Left if node.open => self.turn(),
            Motion::Left => match node.parent {
                Some(parent) => {
                    let row = self.tree.rows.iter().position(|n| *n == parent);
                    self.select(row.unwrap_or(0))
                }
                None => Did::Nothing,
            },
            Motion::Right => Did::Nothing,
        }
    }

    /// With Shift what is said of the selected one is moved.
    fn stretch(&mut self, motion: Motion) -> Did {
        let page = self.card.get().h - ROW;
        match motion {
            Motion::Up => self.scroll_card(-ROW),
            Motion::Down => self.scroll_card(ROW),
            Motion::PageUp => self.scroll_card(-page),
            Motion::PageDown => self.scroll_card(page),
            _ => Did::Nothing,
        }
    }

    fn hand(&mut self, hand: Hand) -> Did {
        match hand {
            Hand::Down(x, y) => {
                let list = self.list.get();
                let is_in = (list.y..list.y + list.h).contains(&y);
                if let Some((from, high)) = self.thumb().filter(|_| is_in && x >= list.w - BAR) {
                    let at = y - list.y - from;
                    // Beside it, its middle goes there.
                    let is_on = (0.0..high).contains(&at);
                    self.held = Some(if is_on { at } else { high / 2.0 });
                    return self.drag(y);
                }
                let Some(row) = self.row_at(y) else {
                    return Did::Nothing;
                };
                let did = self.select(row);
                if self.is_on_sign(row, x) {
                    return self.turn();
                }
                did
            }
            Hand::Twice(x, y) => {
                let is_beside = x < self.list.get().w - BAR || self.thumb().is_none();
                let Some(row) = self.row_at(y).filter(|_| is_beside) else {
                    return Did::Nothing;
                };
                self.select(row);
                if self.tree.node(self.tree.rows[row]).what == What::One {
                    let kind = self.kind(self.tree.node(self.tree.rows[row]));
                    return if kind == Sort::Folder {
                        Did::Nothing
                    } else {
                        Did::Say(ONLY.into())
                    };
                }
                self.turn()
            }
            Hand::Move(_, y) => self.drag(y),
            Hand::Up => {
                self.held = None;
                Did::Nothing
            }
            Hand::Wheel { at, notches, .. } => {
                let card = self.card.get();
                if at.1 >= card.y && card.h > 0.0 && self.card_up.get().1 > 0.0 {
                    return self.scroll_card(-notches * NOTCH);
                }
                body::Body::scrolled(self, -notches * NOTCH)
            }
            Hand::Pan(_, by) => body::Body::scrolled(self, -by),
            Hand::Pinch { .. } => Did::Nothing,
        }
    }

    fn scrolled(&mut self, by: f32) -> Did {
        self.go(self.up.get() + f64::from(by))
    }

    fn due(&self) -> Option<Instant> {
        self.due
    }

    fn tick(&mut self, now: Instant) -> Did {
        if self.due.is_none_or(|due| now < due) {
            return Did::Nothing;
        }
        self.build();
        Did::Redraw
    }

    fn buttons(&self) -> Vec<Own> {
        // Where every name says what it is in, there is nothing to choose.
        let own = self.reading.is_unsure().then(|| Own {
            name: tr!("编码", "Encoding").into(),
            sign: "\u{E8C1}",
            on: false,
        });
        own.into_iter().collect()
    }

    fn press(&mut self, button: usize) -> Did {
        if button != 0 || !self.reading.is_unsure() {
            return Did::Nothing;
        }
        let all = self.reading.choices();
        Did::Menu(Menu {
            button,
            now: all.iter().position(|code| *code == self.reading.code()),
            choices: all.iter().map(|code| code.name().into()).collect(),
        })
    }

    fn chose(&mut self, choice: usize) -> Did {
        let Some(code) = self.reading.choices().get(choice).copied() else {
            return Did::Nothing;
        };
        self.reading.choose(code);
        self.build();
        Did::Aloud(trf!("编码 {}", "Encoding {}", self.encoding()))
    }

    fn line(&self) -> String {
        let region = region(None);
        let place = if self.coming {
            let count = region.number(self.items.len() as u64);
            if self.items.len() == 1 {
                trf!(
                    "{READING} 已列出 {count} 个项目",
                    "{READING} {count} item listed"
                )
            } else {
                trf!(
                    "{READING} 已列出 {count} 个项目",
                    "{READING} {count} items listed"
                )
            }
        } else if self.tree.rows.is_empty() {
            return String::new();
        } else {
            let all = region.number(self.tree.rows.len() as u64);
            trf!(
                "第 {} / {all} 行",
                "Row {} of {all}",
                region.number(self.now as u64 + 1)
            )
        };
        if self.reading.is_unsure() {
            trf!(
                "{place} · 名称编码 {}",
                "{place} · Name encoding {}",
                self.encoding()
            )
        } else {
            place
        }
    }

    fn notes(&self) -> Vec<String> {
        let text = |mark: &Mark| {
            match mark {
            Mark::Doubtful => {
                tr!("清单前后不一致（例如没有正常结束，或项目数和记录的不同），可能不完整", "The archive’s list is inconsistent and may be incomplete. It may end early or give a different number of items.")
            }
            Mark::Scattered => tr!("这是分卷压缩文件，内容分散在其他分卷里", "This is a split archive. Its contents are spread across other parts."),
            Mark::Items => tr!("项目超过 100,000 个，只列出前 100,000 个", "There are more than 100,000 items. Only the first 100,000 are listed."),
            Mark::Index => tr!("清单超过 64 MB，只列出已经读到的部分", "The list is larger than 64 MB. Only the part that was read is shown."),
            Mark::Unpacked => tr!("解开的数据超过 4 GB，已停止，只列出已经读到的部分", "Reading stopped because the unpacked data is larger than 4 GB. Only the part that was read is shown."),
            Mark::Late => tr!("读取超过 60 秒，已停止，只列出已经读到的部分", "Reading stopped after 60 seconds. Only the part that was read is shown."),
        }
        };
        let mut notes: Vec<String> = self.marks.iter().map(|mark| text(mark).into()).collect();
        if self.sum.is_some_and(|sum| sum.broken) {
            notes.push(
                tr!(
                    "有些名称无法用这种编码解读，显示为 \u{FFFD}",
                    "Some names can’t be read in this encoding and are shown with \u{FFFD}."
                )
                .into(),
            );
        }
        notes
    }

    fn keep(&self) -> Option<Box<dyn Any>> {
        Some(Box::new(Kept(self.reading.chosen)))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use preview_window::body::Body as _;
    use preview_window::desk::Likings;

    use super::*;
    use crate::list::{write, Name};
    use crate::tree::tests::item;

    fn part(records: &[Record]) -> Arc<[u8]> {
        let mut part = Vec::new();
        records.iter().for_each(|record| write(record, &mut part));
        part.into()
    }

    fn head(format: Format, size: u64) -> Record<'static> {
        Record::Head(Head { format, size })
    }

    fn content(parts: &[Arc<[u8]>], coming: bool) -> Content {
        Content {
            parts: parts.to_vec(),
            coming,
            format: Some(safe_read::kind::Format::Zip),
            ..Content::default()
        }
    }

    fn body_of(content: &Content, kept: Option<&dyn Any>, again: bool) -> Body {
        let new = New {
            content,
            name: OsStr::new("a.zip"),
            likings: &Likings::default(),
            kept,
            again,
            beside: false,
        };
        let body = Body::new(&new, Encoding::BIG5);
        // As if it was drawn with room for ten rows.
        body.list.set(Area {
            x: 0.0,
            y: 100.0,
            w: 800.0,
            h: 10.0 * ROW,
        });
        body
    }

    fn of(items: &[Item]) -> Body {
        let mut all = vec![head(Format::Zip, 1_000)];
        all.extend(items.iter().map(|item| Record::Item(*item)));
        body_of(&content(&[part(&all)], false), None, false)
    }

    fn selected(body: &Body) -> String {
        body.said(body.selected().unwrap())
    }

    fn is_said(did: Did, words: &[&str]) {
        let Did::Aloud(says) = did else {
            panic!("{did:?}");
        };
        for word in words {
            assert!(says.contains(word), "{word} in {says}");
        }
    }

    #[test]
    fn it_is_gone_through_with_the_keys() {
        let mut body = of(&[item(b"a/b/c"), item(b"a/d"), item(b"e"), item(b"f")]);
        assert_eq!(body.line(), "第 1 / 3 行");
        assert!(!body.says().contains("已选取"));
        is_said(body.moved(Motion::Down), &["a，文件夹，第 1 层，已收合"]);
        is_said(body.moved(Motion::Down), &["e，文件，第 1 层，大小 1 字节"]);
        assert!(body
            .says()
            .ends_with(&format!("已选取：{}", selected(&body))));
        is_said(body.moved(Motion::Home), &["a，"]);
        is_said(body.moved(Motion::Right), &["a，", "已展开，2 项"]);
        is_said(body.moved(Motion::Right), &["b，文件夹，第 2 层"]);
        assert_eq!(body.line(), "第 2 / 5 行");
        // From what is in it to it, and then it closes.
        is_said(body.moved(Motion::Down), &["d，文件，第 2 层"]);
        assert_eq!(body.moved(Motion::Right), Did::Nothing);
        is_said(body.moved(Motion::Left), &["a，"]);
        is_said(body.moved(Motion::Left), &["已收合"]);
        assert_eq!(body.moved(Motion::Left), Did::Nothing);
        is_said(body.moved(Motion::End), &["f，"]);
        assert_eq!(body.moved(Motion::Down), Did::Redraw);
        is_said(body.moved(Motion::PageUp), &["a，"]);
    }

    #[test]
    fn the_mouse_opens_folders_and_nothing_else() {
        let mut body = of(&[item(b"a/b"), item(b"e")]);
        let at = |row: f32, x: f32| (x, 100.0 + (row + 0.5) * ROW);
        let (x, y) = at(0.0, EDGE + 5.0);
        is_said(body.hand(Hand::Down(x, y)), &["a，", "已展开"]);
        is_said(body.hand(Hand::Twice(x, y)), &["已收合"]);
        let (x, y) = at(0.0, 200.0);
        assert_eq!(body.hand(Hand::Down(x, y)), Did::Redraw);
        is_said(body.hand(Hand::Twice(x, y)), &["已展开"]);
        let (x, y) = at(2.0, 200.0);
        is_said(body.hand(Hand::Down(x, y)), &["e，"]);
        assert_eq!(body.hand(Hand::Twice(x, y)), Did::Say(ONLY.into()));
        // Below the last one, and above the first.
        for (x, y) in [at(5.0, 200.0), at(-1.0, 200.0)] {
            assert_eq!(body.hand(Hand::Down(x, y)), Did::Nothing);
            assert_eq!(body.hand(Hand::Twice(x, y)), Did::Nothing);
        }
        is_said(Did::Aloud(selected(&body)), &["e，"]);
    }

    #[test]
    fn it_is_moved_no_further_than_there_is_something() {
        let names: Vec<_> = (0..100).map(|n| format!("{n}").into_bytes()).collect();
        let items: Vec<_> = names.iter().map(|name| item(name)).collect();
        let mut body = of(&items);
        assert_eq!(body.scrolled(-5.0), Did::Nothing);
        assert_eq!(body.scrolled(1e9), Did::Redraw);
        assert_eq!(body.up.get(), 90.0 * f64::from(ROW));
        // What is held of the bar stays under the mouse.
        let (from, high) = body.thumb().unwrap();
        assert_eq!(from + high, 10.0 * ROW);
        body.hand(Hand::Down(795.0, 100.0 + from + 3.0));
        body.hand(Hand::Move(0.0, 100.0 + 3.0));
        assert_eq!(body.up.get(), 0.0);
        body.hand(Hand::Up);
        assert_eq!(body.hand(Hand::Move(0.0, 300.0)), Did::Nothing);
    }

    #[test]
    fn what_is_said_of_an_item_is_what_is_known() {
        let link = |target| Item {
            kind: Kind::Link,
            target,
            size: Some(0),
            ..item(b"link")
        };
        let to = Some(Name::new(b"\\\\server\\share\\a\x07", true));
        for (one, words) in [
            (item(b"a.exe"), &["压缩后 1 字节", "修改时间 未知"][..]),
            (
                Item {
                    size: None,
                    packed: Packed::Never,
                    ..item(b"a")
                },
                &["大小 未知，压缩后 不适用"],
            ),
            (
                Item {
                    packed: Packed::Unknown,
                    locked: true,
                    rough: true,
                    ..item(b"a")
                },
                &["压缩后 未知", "已加密", "大小可能不准确"],
            ),
            (link(to), &["链接，", "目标：\\\\server\\share\\a[U+0007]"]),
            (link(None), &["目标：压缩文件的清单没有记录"]),
            (
                Item {
                    kind: Kind::Special,
                    ..item(b"tty")
                },
                &["tty，特殊项目"],
            ),
            (item("a\u{202E}txt.exe".as_bytes()), &["a[U+202E]txt.exe，"]),
            (
                Item {
                    time: Some(Time::Local(crate::time::Clock {
                        year: 2024,
                        month: 2,
                        day: 29,
                        hour: 13,
                        minute: 45,
                        second: 0,
                    })),
                    ..item(b"a")
                },
                &["2024", "29", "45"],
            ),
        ] {
            let body = of(&[one]);
            is_said(Did::Aloud(selected(&body)), words);
            let all: Vec<_> = body.described(0).into_iter().map(|(_, l)| l).collect();
            assert!(all[0].starts_with(selected(&body).split('，').next().unwrap()));
        }
    }

    #[test]
    fn only_what_is_much_larger_than_what_it_is_packed_in_is_odd() {
        let is_odd = |size: u64, packed, whole: u64| {
            let item = Item {
                size: Some(size),
                packed,
                ..item(b"a")
            };
            let records = [head(Format::SevenZ, whole), Record::Item(item)];
            let body = body_of(&content(&[part(&records)], false), None, false);
            let one = selected(&body).contains("大小异常");
            (one, body.summary()[1].contains("总大小异常"))
        };
        let small = LARGE - 1;
        assert_eq!(is_odd(small, Packed::Is(1), LARGE), (false, false));
        assert_eq!(is_odd(LARGE, Packed::Is(1), LARGE), (true, false));
        let just = 11_000_000;
        assert_eq!(is_odd(just, Packed::Is(11_000), LARGE), (false, false));
        assert_eq!(is_odd(just + 1, Packed::Is(11_000), LARGE), (true, false));
        for unknown in [Packed::Never, Packed::Unknown] {
            assert_eq!(is_odd(just, unknown, 11_000), (false, false));
            assert_eq!(is_odd(just + 1, unknown, 11_000), (true, true));
        }
        // Each of them is not, and all of them are.
        let one = Item {
            size: Some(just),
            packed: Packed::Never,
            ..item(b"a")
        };
        let records = [
            head(Format::TarGz, 11_000),
            Record::Item(one),
            Record::Item(one),
        ];
        let body = body_of(&content(&[part(&records)], false), None, false);
        assert!(!selected(&body).contains("大小异常"));
        assert!(body.summary()[1].contains("总大小异常"));
    }

    #[test]
    fn all_of_it_is_summed_up_as_far_as_it_is_known() {
        let sized = |size| Item { size, ..item(b"a") };
        let body = of(&[sized(Some(u64::MAX)), sized(Some(1))]);
        assert!(body.summary()[1].contains("超出可计算的范围"));
        let body = of(&[sized(Some(5)), sized(None)]);
        assert!(body.summary()[1].contains("解压后共至少 5 字节，另有 1 个大小未知"));
        let mut some = content(
            &[part(&[head(Format::Tar, 9), Record::Item(item(b"a/b"))])],
            false,
        );
        some.partial = Some(safe_read::Partial {
            shown: 1,
            total: None,
            unit: safe_read::Unit::Things,
            why: None,
        });
        let body = body_of(&some, None, false);
        let says = "TAR · 9 字节 · 至少 1 个文件 · 至少 1 个文件夹";
        assert_eq!(body.summary()[0], says);
        assert!(body.summary()[1].contains("解压后共至少 1 字节"));
        let none = body_of(
            &content(&[part(&[head(Format::Zip, 22)])], false),
            None,
            false,
        );
        assert!(none.says().ends_with(EMPTY.s()) && none.line().is_empty());
        assert!(none.buttons().is_empty());
    }

    #[test]
    fn while_it_is_read_nothing_moves_and_little_is_said() {
        let names: Vec<_> = (0..200)
            .map(|n| format!("{:03}", 199 - n).into_bytes())
            .collect();
        let items: Vec<_> = names.iter().map(|name| Record::Item(item(name))).collect();
        let mut parts = vec![part(&[&[head(Format::TarGz, 9)], &items[..50]].concat())];
        let mut body = body_of(&content(&parts, true), None, false);
        assert_eq!(body.line(), "正在读取… 已列出 50 个项目");
        body.scrolled(20.5 * ROW);
        body.hand(Hand::Down(200.0, 100.0 + 3.0 * ROW));
        let (says, at) = (
            body.says(),
            body.now as f64 * f64::from(ROW) - body.up.get(),
        );
        for some in items[50..].chunks(50) {
            parts.push(part(some));
            body.more(&content(&parts, parts.len() < 4));
            // It may wait a while with that.
            if let Some(due) = body.due() {
                assert!(body.coming);
                assert_eq!(body.tick(due), Did::Redraw);
            }
            assert_eq!(body.due(), None);
            assert_eq!(body.tree.rows.len(), 50 * parts.len());
            let now = body.now as f64 * f64::from(ROW) - body.up.get();
            assert_eq!(now, at);
            if body.coming {
                assert_eq!(body.says(), says);
            }
        }
        assert!(body.is_complete() && body.says() != says);
        assert_eq!(body.now, 173);
        // Whoever did nothing yet stays at the beginning.
        let mut body = body_of(&content(&parts[..1], true), None, false);
        body.more(&content(&parts, false));
        assert_eq!((body.now, body.up.get()), (0, 0.0));
        assert!(selected(&body).starts_with("000，"));
    }

    #[test]
    fn another_encoding_changes_only_what_was_guessed() {
        // "功能" and "說明", and one that says it is UTF-8.
        let sure = Item {
            name: Name::new("é/ü".as_bytes(), true),
            ..item(b"")
        };
        let folder = b"\xA5\x5C\xAF\xE0/\xBB\xA1\xA9\xFA.txt";
        let mut body = of(&[item(folder), sure, item(b"a.txt")]);
        assert!(body.line().ends_with("名称编码 Big5（推测）"));
        assert_eq!(body.buttons().len(), 1);
        let labels = |body: &Body| -> Vec<String> {
            let label = |n: &u32| body.tree.label(&body.items, &body.reading, *n);
            body.tree.rows.iter().map(label).collect()
        };
        assert_eq!(labels(&body), ["é", "功能", "a.txt"]);
        body.moved(Motion::Down);
        body.moved(Motion::Down);
        body.moved(Motion::Right);
        is_said(body.moved(Motion::Right), &["說明.txt"]);
        let Did::Menu(menu) = body.press(0) else {
            panic!("no menu");
        };
        assert_eq!((menu.now, menu.choices.len()), (Some(1), 7));
        let to = |name| {
            menu.choices
                .iter()
                .position(|choice| choice == name)
                .unwrap()
        };
        is_said(body.chose(to("GB18030")), &["编码 GB18030"]);
        assert!(!body.line().contains("推测"));
        assert_eq!(labels(&body).len(), 4);
        assert!(labels(&body).contains(&"é".into()) && !labels(&body).contains(&"功能".into()));
        assert!(selected(&body).contains(".txt，文件，第 2 层"));
        // In this one `\` is no part of a letter, so that there are other folders. The same one is selected still.
        body.chose(to("IBM 437"));
        assert!(labels(&body).contains(&"Ñ".into()));
        assert!(selected(&body).contains(".txt，文件，第 3 层"));
        body.chose(to("Big5"));
        assert!(selected(&body).starts_with("說明.txt，文件，第 2 层"));
        assert_eq!(body.sum.unwrap().folders, 2);
        // For the same file it stays, and for another one it is guessed again.
        body.chose(to("Shift_JIS"));
        let kept = body.keep();
        let same = content(&[part(&[Record::Item(item(folder))])], false);
        let again = body_of(&same, kept.as_deref(), true);
        assert!(again.line().ends_with("Shift_JIS"));
        let other = body_of(&same, kept.as_deref(), false);
        assert!(other.line().ends_with("Big5（推测）"));
    }

    #[test]
    fn where_a_link_leads_is_guessed_as_well() {
        let link = Item {
            kind: Kind::Link,
            target: Some(Name::new(b"\xA5\x5C\xAF\xE0/\xBB\xA1\xA9\xFA.txt", false)),
            ..item(b"link")
        };
        let mut body = of(&[link]);
        assert_eq!(body.buttons().len(), 1);
        is_said(Did::Aloud(selected(&body)), &["目标：功能/說明.txt"]);
        let choices = body.reading.choices();
        body.chose(choices.iter().position(|c| *c == Code::Ibm437).unwrap());
        assert!(!selected(&body).contains("功能"));
    }

    #[test]
    fn it_is_empty_only_if_all_was_read() {
        let of = |mark: Option<Mark>, why: bool| {
            let mut all = vec![head(Format::TarGz, 9)];
            all.extend(mark.map(Record::Mark));
            let mut content = content(&[part(&all)], false);
            content.partial = why.then_some(safe_read::Partial {
                shown: 0,
                total: None,
                unit: safe_read::Unit::Things,
                why: None,
            });
            body_of(&content, None, false).says()
        };
        assert!(of(None, false).ends_with(EMPTY.s()));
        for (mark, why) in [
            (None, true),
            (Some(Mark::Late), true),
            (Some(Mark::Doubtful), false),
        ] {
            assert!(of(mark, why).ends_with(NONE.s()));
        }
    }

    #[test]
    fn of_one_that_is_very_deep_there_is_some_name_to_see() {
        for width in [400.0, 620.0, 800.0, 1_600.0] {
            let name = EDGE + Columns::of(width).name;
            for deep in 0..tree::DEEP as u8 {
                let x = inset(deep, width) + 2.0 * SIGN + GAP;
                assert!(name - x >= LEAST_NAME, "{deep} in {width}");
                assert!(inset(deep, width) >= inset(deep.saturating_sub(1), width));
            }
        }
    }

    #[test]
    fn there_are_fewer_columns_where_there_is_no_room() {
        let has = |width| {
            let columns = Columns::of(width);
            assert!(columns.name > 0.0);
            let row = Area {
                w: width,
                ..Area::default()
            };
            let cells = columns.cells(row, ["a", "b", "c"]);
            assert!(cells.iter().all(|(_, at)| at.x + at.w <= width));
            cells.iter().map(|(cell, _)| *cell).collect::<String>()
        };
        assert_eq!(has(800.0), "abc");
        assert_eq!(has(560.0), "ac");
        assert_eq!(has(360.0), "a");
        assert_eq!(has(300.0), "");
    }

    /// All that is written of it and around it.
    fn written(body: &Body) -> Vec<String> {
        let mut all = vec![body.says(), body.line()];
        all.extend(body.notes());
        all.extend(body.buttons().into_iter().map(|own| own.name));
        all.extend(body.summary());
        all.push(body.encoding());
        all.extend((0..body.tree.rows.len()).map(|n| body.said(body.tree.rows[n])));
        let described = |n: &u32| body.described(*n);
        all.extend(
            body.tree
                .rows
                .iter()
                .flat_map(described)
                .map(|(_, text)| text),
        );
        all
    }

    #[track_caller]
    fn is_english(body: &Body) {
        for text in written(body) {
            assert!(!lang::has_chinese(&text), "{text}");
        }
    }

    #[test]
    fn it_is_in_english_too() {
        let link = Item {
            kind: Kind::Link,
            packed: Packed::Never,
            locked: true,
            ..item(b"link")
        };
        let special = Item {
            kind: Kind::Special,
            size: None,
            rough: true,
            ..item(b"tty")
        };
        let unknown = Item {
            size: None,
            ..item(b" ")
        };
        let items = [item(b"a/b"), link, special, item(b"../x"), unknown];
        lang::with(lang::Lang::En, || {
            let mut body = of(&items);
            is_english(&body);
            // The column is as wide as a size, and a level does not go without its number.
            let told = body.described(
                body.tree
                    .rows
                    .iter()
                    .copied()
                    .find(|n| body.kind(body.tree.node(*n)) == Sort::Link)
                    .unwrap(),
            );
            assert!(told[1].1.contains("Compressed: N/A"), "{told:?}");
            assert!(told[1].1.ends_with("Level\u{A0}1"), "{told:?}");
            let row = body
                .tree
                .rows
                .iter()
                .position(|n| body.tree.label(&body.items, &body.reading, *n) == "a");
            body.select(row.unwrap());
            assert!(selected(&body).starts_with("a, Folder, Level 1, Collapsed"));
            body.moved(Motion::Right);
            is_english(&body);
            assert!(selected(&body).starts_with("a, Folder, Level 1, Expanded, 1 item"));
            let first = body.summary()[0].clone();
            assert!(
                first.contains("1 folder · 1 link · 1 special item"),
                "{first}"
            );
            assert!(body.summary()[1].contains("plus 1 item of unknown size"));

            let marks = [
                Mark::Doubtful,
                Mark::Scattered,
                Mark::Items,
                Mark::Index,
                Mark::Unpacked,
                Mark::Late,
            ];
            let mut all = vec![head(Format::TarGz, 9)];
            all.extend(marks.map(Record::Mark));
            let body = body_of(&content(&[part(&all)], false), None, false);
            assert_eq!(body.notes().len(), 6);
            is_english(&body);
            is_english(&body_of(&content(&[part(&all)], true), None, false));
        });
    }
}
