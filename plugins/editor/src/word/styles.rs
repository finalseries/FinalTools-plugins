//! What a document's styles, theme and numbering say about how a paragraph and its words look.

use std::collections::HashMap;
use std::rc::Rc;

use super::model::{glyph, Block, Par};
use super::xml::{self, El};

/// The order Word's schema has for the properties of a run and of a paragraph. Word refuses files with another.
pub const RUN: &[&str] = &[
    "w:rStyle",
    "w:rFonts",
    "w:b",
    "w:bCs",
    "w:i",
    "w:iCs",
    "w:caps",
    "w:smallCaps",
    "w:strike",
    "w:dstrike",
    "w:outline",
    "w:shadow",
    "w:emboss",
    "w:imprint",
    "w:noProof",
    "w:snapToGrid",
    "w:vanish",
    "w:webHidden",
    "w:color",
    "w:spacing",
    "w:w",
    "w:kern",
    "w:position",
    "w:sz",
    "w:szCs",
    "w:highlight",
    "w:u",
    "w:effect",
    "w:bdr",
    "w:shd",
    "w:fitText",
    "w:vertAlign",
    "w:rtl",
    "w:cs",
    "w:em",
    "w:lang",
    "w:eastAsianLayout",
    "w:specVanish",
    "w:oMath",
    "w:rPrChange",
];
pub const PAR: &[&str] = &[
    "w:pStyle",
    "w:keepNext",
    "w:keepLines",
    "w:pageBreakBefore",
    "w:framePr",
    "w:widowControl",
    "w:numPr",
    "w:suppressLineNumbers",
    "w:pBdr",
    "w:shd",
    "w:tabs",
    "w:suppressAutoHyphens",
    "w:kinsoku",
    "w:wordWrap",
    "w:overflowPunct",
    "w:topLinePunct",
    "w:autoSpaceDE",
    "w:autoSpaceDN",
    "w:bidi",
    "w:adjustRightInd",
    "w:snapToGrid",
    "w:spacing",
    "w:ind",
    "w:contextualSpacing",
    "w:mirrorIndents",
    "w:suppressOverlap",
    "w:jc",
    "w:textDirection",
    "w:textAlignment",
    "w:textboxTightWrap",
    "w:outlineLvl",
    "w:divId",
    "w:cnfStyle",
    "w:rPr",
    "w:sectPr",
    "w:pPrChange",
];

#[derive(Clone, Debug, Default)]
pub struct Style {
    pub id: String,
    pub name: String,
    /// `paragraph`, `character`, `table` or `numbering`.
    pub kind: String,
    pub based: Option<String>,
    pub next: Option<String>,
    pub el: El,
}

#[derive(Clone, Debug, Default)]
pub struct Styles {
    all: HashMap<String, Style>,
    /// In the order of the file.
    order: Vec<String>,
    defaults: El,
    par: Option<String>,
    table: Option<String>,
    fonts: Fonts,
}

#[derive(Clone, Debug, Default)]
struct Fonts {
    /// Latin and East Asian, for headings and for text.
    major: (String, String),
    minor: (String, String),
}

/// How words look, with all styles taken together.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Look {
    pub latin: String,
    pub east: String,
    /// Half points.
    pub size: u32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub caps: bool,
    pub hidden: bool,
    /// None is the colour of the paper's words.
    pub color: Option<u32>,
    pub back: Option<u32>,
    /// 1 above the line, -1 below it.
    pub shift: i8,
}

impl Default for Look {
    fn default() -> Look {
        Look {
            latin: "Times New Roman".into(),
            east: "SimSun".into(),
            size: 20,
            bold: false,
            italic: false,
            underline: false,
            strike: false,
            caps: false,
            hidden: false,
            color: None,
            back: None,
            shift: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
    Justify,
}

/// How a paragraph is set, in twentieths of a point, or in hundredths of a character or line where it says so.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Set {
    pub align: Align,
    pub left: i32,
    pub right: i32,
    pub first: i32,
    pub left_chars: i32,
    pub right_chars: i32,
    pub first_chars: i32,
    pub before: i32,
    pub after: i32,
    pub before_lines: i32,
    pub after_lines: i32,
    pub line: i32,
    /// `exact` or `atLeast`; else `line` is in 240ths of a line.
    pub exact: bool,
    pub least: bool,
    pub grid: bool,
    pub contextual: bool,
    pub page_before: bool,
    /// On the same page as what comes next.
    pub keep: bool,
    pub tabs: Vec<(i32, Stop)>,
    pub top: Option<(u32, u32)>,
    pub bottom: Option<(u32, u32)>,
    pub back: Option<u32>,
    /// The numbering and the level in it.
    pub list: Option<(i32, usize)>,
    pub style: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Stop {
    Left,
    Center,
    Right,
}

pub fn color(text: &str) -> Option<u32> {
    (text.len() == 6).then(|| u32::from_str_radix(text, 16).ok())?
}

pub const HIGHLIGHTS: &[(&str, u32)] = &[
    ("yellow", 0xFFFF00),
    ("green", 0x00FF00),
    ("cyan", 0x00FFFF),
    ("magenta", 0xFF00FF),
    ("lightGray", 0xC0C0C0),
    ("red", 0xFF0000),
    ("blue", 0x0000FF),
    ("darkYellow", 0x808000),
    ("darkGreen", 0x008000),
    ("darkCyan", 0x008080),
    ("darkBlue", 0x000080),
    ("darkMagenta", 0x800080),
    ("darkRed", 0x800000),
    ("darkGray", 0x808080),
    ("black", 0x000000),
];

/// A line of a border: its width in eighths of a point, and its colour.
pub fn line(e: &El) -> Option<(u32, u32)> {
    let kind = e.attr("w:val")?;
    if matches!(&*kind, "nil" | "none") {
        return None;
    }
    let width = e.number("w:sz").unwrap_or(4).clamp(2, 96) as u32;
    let color = e.attr("w:color").and_then(|c| color(&c));
    Some((width, color.unwrap_or(0)))
}

pub fn fill(e: Option<&El>) -> Option<u32> {
    color(&e?.attr("w:fill")?)
}

impl Styles {
    pub fn read(styles: Option<&str>, theme: Option<&str>) -> Styles {
        let mut own = Styles::default();
        if let Some(theme) = theme.and_then(xml::root) {
            let pair = |name| {
                let fonts = theme.deep(name);
                let face = |kind| {
                    fonts?
                        .find(kind)?
                        .attr("typeface")
                        .filter(|f| !f.is_empty())
                };
                let hans = || {
                    let all = fonts?.els();
                    let mut hans = all.filter(|f| f.attr("script").as_deref() == Some("Hans"));
                    hans.next()?.attr("typeface")
                };
                (
                    face("a:latin").unwrap_or_default(),
                    face("a:ea").or_else(hans).unwrap_or_default(),
                )
            };
            own.fonts = Fonts {
                major: pair("a:majorFont"),
                minor: pair("a:minorFont"),
            };
        }
        let Some(root) = styles.and_then(xml::root) else {
            return own;
        };
        own.defaults = root.find("w:docDefaults").cloned().unwrap_or_default();
        for e in root.els().filter(|e| e.name == "w:style") {
            let Some(id) = e.attr("w:styleId") else {
                continue;
            };
            let kind = e.attr("w:type").unwrap_or("paragraph".into());
            let first = matches!(e.attr("w:default").as_deref(), Some("1" | "true" | "on"));
            match &*kind {
                "paragraph" if first => own.par = Some(id.clone()),
                "table" if first => own.table = Some(id.clone()),
                _ => {}
            }
            own.order.push(id.clone());
            let style = Style {
                id: id.clone(),
                name: e.val("w:name").unwrap_or(id.clone()),
                kind,
                based: e.val("w:basedOn"),
                next: e.val("w:next"),
                el: e.clone(),
            };
            own.all.insert(id, style);
        }
        own
    }

    pub fn get(&self, id: &str) -> Option<&Style> {
        self.all.get(id)
    }

    /// The paragraph style of a name, which is in English in every file.
    pub fn named(&self, name: &str) -> Option<&Style> {
        let same = |s: &&Style| s.kind == "paragraph" && s.name.eq_ignore_ascii_case(name);
        self.all.values().find(same)
    }

    /// The paragraph styles, as the file has them.
    pub fn paragraphs(&self) -> impl Iterator<Item = &Style> {
        let all = self.order.iter().filter_map(|id| self.all.get(id));
        all.filter(|s| s.kind == "paragraph")
    }

    pub fn default_par(&self) -> Option<&str> {
        self.par.as_deref()
    }

    /// A style and what it is based on, the most general first.
    fn chain(&self, id: Option<&str>) -> Vec<&Style> {
        let mut out: Vec<&Style> = Vec::new();
        let mut next = id.and_then(|id| self.all.get(id));
        while let Some(style) = next {
            // One that is based on itself has no end.
            if out.len() > 20 {
                break;
            }
            out.push(style);
            next = style.based.as_deref().and_then(|id| self.all.get(id));
        }
        out.reverse();
        out
    }

    pub fn table_chain(&self, id: Option<&str>) -> Vec<&Style> {
        self.chain(id.or(self.table.as_deref()))
    }

    fn face(&self, theme: &str) -> Option<String> {
        let fonts = if theme.starts_with("major") {
            &self.fonts.major
        } else {
            &self.fonts.minor
        };
        let face = if theme.ends_with("EastAsia") {
            &fonts.1
        } else {
            &fonts.0
        };
        (!face.is_empty()).then(|| face.clone())
    }

    fn wear(&self, look: &mut Look, props: &El) {
        if let Some(fonts) = props.find("w:rFonts") {
            let named = |theme: &str, plain: &str| {
                let theme = fonts.attr(theme).and_then(|t| self.face(&t));
                theme.or_else(|| fonts.attr(plain))
            };
            if let Some(font) = named("w:asciiTheme", "w:ascii") {
                look.latin = font;
            }
            if let Some(font) = named("w:eastAsiaTheme", "w:eastAsia") {
                look.east = font;
            }
        }
        let on = |name, old: &mut bool| *old = props.on(name).unwrap_or(*old);
        on("w:b", &mut look.bold);
        on("w:i", &mut look.italic);
        on("w:strike", &mut look.strike);
        on("w:dstrike", &mut look.strike);
        on("w:caps", &mut look.caps);
        on("w:vanish", &mut look.hidden);
        if let Some(size) = props.find("w:sz").and_then(|e| e.number("w:val")) {
            look.size = size.clamp(2, 3276) as u32;
        }
        if let Some(kind) = props.val("w:u") {
            look.underline = kind != "none";
        }
        if let Some(c) = props.val("w:color") {
            look.color = color(&c);
        }
        if let Some(shade) = props.find("w:shd") {
            look.back = fill(Some(shade));
        }
        if let Some(name) = props.val("w:highlight") {
            look.back = HIGHLIGHTS.iter().find(|h| h.0 == name).map(|h| h.1);
        }
        match props.val("w:vertAlign").as_deref() {
            Some("superscript") => look.shift = 1,
            Some("subscript") => look.shift = -1,
            Some(_) => look.shift = 0,
            None => {}
        }
    }

    /// How the words of a paragraph look before their own properties. `table` is what the style of the table says.
    pub fn base(&self, par: &El, table: &[El]) -> Look {
        let mut look = Look::default();
        if let Some(props) = self.defaults.deep("w:rPr") {
            self.wear(&mut look, props);
        }
        for props in table {
            self.wear(&mut look, props);
        }
        let own = par.val("w:pStyle");
        for style in self.chain(own.as_deref().or(self.par.as_deref())) {
            if let Some(props) = style.el.find("w:rPr") {
                self.wear(&mut look, props);
            }
        }
        look
    }

    pub fn look(&self, base: &Look, run: &El) -> Look {
        let mut look = base.clone();
        let chain = self.chain(run.val("w:rStyle").as_deref());
        let chain: Vec<_> = chain.iter().filter_map(|s| s.el.find("w:rPr")).collect();
        for props in &chain {
            self.wear(&mut look, props);
        }
        // Bold words in a style that is bold are not (ECMA-376 part 1, 17.7.3). Among styles that are based on each other the last to say so
        // counts, and what holds for the whole document is not turned (ECMA-376 part 1, 17.7.3).
        let whole = self.defaults.deep("w:rPr");
        let turn = |name: &str, old: bool, new: &mut bool| {
            let own = chain.iter().rev().find_map(|p| p.on(name));
            let whole = whole.is_some_and(|w| w.on(name) == Some(true));
            *new = old != (own == Some(true)) || whole;
        };
        turn("w:b", base.bold, &mut look.bold);
        turn("w:i", base.italic, &mut look.italic);
        turn("w:caps", base.caps, &mut look.caps);
        turn("w:vanish", base.hidden, &mut look.hidden);
        if !chain.iter().any(|p| p.on("w:dstrike") == Some(true)) {
            turn("w:strike", base.strike, &mut look.strike);
        }
        self.wear(&mut look, run);
        look
    }

    pub fn set(&self, par: &El, table: &[El], lists: &Lists) -> Set {
        let mut set = Set {
            line: 240,
            grid: true,
            ..Default::default()
        };
        if let Some(props) = self.defaults.deep("w:pPr") {
            lay(&mut set, props);
        }
        for props in table {
            lay(&mut set, props);
        }
        let own = par.val("w:pStyle");
        let id = own.as_deref().or(self.par.as_deref());
        for style in self.chain(id) {
            if let Some(props) = style.el.find("w:pPr") {
                // The indent of a list is under the one its style has.
                if let Some(level) = numbered(props, &set).and_then(|l| lists.level(l)) {
                    level.props.iter().for_each(|p| lay(&mut set, p));
                }
                lay(&mut set, props);
            }
        }
        if let Some(level) = numbered(par, &set).and_then(|l| lists.level(l)) {
            level.props.iter().for_each(|p| lay(&mut set, p));
        }
        lay(&mut set, par);
        set.style = id.map(Into::into);
        // A number that leads nowhere is none.
        set.list = set.list.filter(|l| lists.level(*l).is_some());
        set
    }
}

/// The list a set of properties names, with what was said before it.
fn numbered(props: &El, before: &Set) -> Option<(i32, usize)> {
    let e = props.find("w:numPr")?;
    let old = before.list.unwrap_or((0, 0));
    let of = |name| e.find(name).and_then(|e| e.number("w:val"));
    let id = of("w:numId").unwrap_or(old.0);
    Some((
        id,
        of("w:ilvl").unwrap_or(old.1 as i32).clamp(0, 8) as usize,
    ))
}

fn lay(set: &mut Set, props: &El) {
    if let Some(jc) = props.val("w:jc") {
        set.align = match &*jc {
            "center" => Align::Center,
            "right" | "end" => Align::Right,
            "both" | "distribute" | "thaiDistribute" | "lowKashida" => Align::Justify,
            _ => Align::Left,
        };
    }
    if let Some(e) = props.find("w:ind") {
        let get = |names: [&str; 2], out: &mut i32, chars: Option<&mut i32>| {
            if let Some(n) = e.number(names[0]).or(e.number(names[1])) {
                *out = n;
                // One in characters that was said before is no longer meant.
                if let Some(chars) = chars {
                    *chars = 0;
                }
            }
        };
        get(
            ["w:left", "w:start"],
            &mut set.left,
            Some(&mut set.left_chars),
        );
        get(
            ["w:right", "w:end"],
            &mut set.right,
            Some(&mut set.right_chars),
        );
        if let Some(n) = e.number("w:firstLine") {
            (set.first, set.first_chars) = (n, 0);
        }
        if let Some(n) = e.number("w:hanging") {
            (set.first, set.first_chars) = (-n, 0);
        }
        let chars = |names: [&str; 2]| e.number(names[0]).or(e.number(names[1]));
        if let Some(n) = chars(["w:leftChars", "w:startChars"]) {
            set.left_chars = n;
        }
        if let Some(n) = chars(["w:rightChars", "w:endChars"]) {
            set.right_chars = n;
        }
        if let Some(n) = e.number("w:firstLineChars") {
            set.first_chars = n;
        }
        if let Some(n) = e.number("w:hangingChars") {
            set.first_chars = -n;
        }
    }
    if let Some(e) = props.find("w:spacing") {
        let get = |name, out: &mut i32| *out = e.number(name).unwrap_or(*out);
        get("w:before", &mut set.before);
        get("w:after", &mut set.after);
        get("w:beforeLines", &mut set.before_lines);
        get("w:afterLines", &mut set.after_lines);
        if let Some(n) = e.number("w:line") {
            set.line = n.clamp(1, 32000);
            let rule = e.attr("w:lineRule").unwrap_or_default();
            set.exact = rule == "exact";
            set.least = rule == "atLeast";
        }
    }
    let on = |name, old: &mut bool| *old = props.on(name).unwrap_or(*old);
    on("w:snapToGrid", &mut set.grid);
    on("w:contextualSpacing", &mut set.contextual);
    on("w:pageBreakBefore", &mut set.page_before);
    on("w:keepNext", &mut set.keep);
    if let Some(tabs) = props.find("w:tabs") {
        for e in tabs.els() {
            let Some(at) = e.number("w:pos") else {
                continue;
            };
            set.tabs.retain(|t| t.0 != at);
            let stop = match e.attr("w:val").as_deref() {
                Some("clear" | "bar") => continue,
                Some("center") => Stop::Center,
                Some("right" | "end" | "decimal") => Stop::Right,
                _ => Stop::Left,
            };
            set.tabs.push((at, stop));
        }
        set.tabs.sort_by_key(|t| t.0);
    }
    if let Some(borders) = props.find("w:pBdr") {
        if let Some(e) = borders.find("w:top") {
            set.top = line(e);
        }
        if let Some(e) = borders.find("w:bottom") {
            set.bottom = line(e);
        }
    }
    if let Some(e) = props.find("w:shd") {
        set.back = fill(Some(e));
    }
    if let Some(list) = numbered(props, set) {
        set.list = (list.0 != 0).then_some(list);
    }
}

#[derive(Clone, Debug, Default)]
pub struct Level {
    start: i32,
    format: String,
    text: String,
    /// `w:pPr` of the level.
    props: Vec<El>,
    pub look: El,
    /// How the number is parted from the words: by a tab, a space or nothing.
    pub part: String,
    /// It begins again after a paragraph of this level or a higher one, counted from 1; never at 0. None is after any
    /// higher one.
    again: Option<i32>,
}

/// What `numbering.xml` says.
#[derive(Clone, Debug, Default)]
pub struct Lists {
    /// The levels of each kind of list.
    kinds: HashMap<i32, Vec<Level>>,
    /// The kind each list is of, and the levels it has otherwise.
    lists: HashMap<i32, (i32, HashMap<usize, Level>)>,
}

fn level(e: &El) -> Level {
    let font = |e: &El| e.find("w:rPr")?.find("w:rFonts")?.attr("w:ascii");
    let mut text = e.val("w:lvlText").unwrap_or_default();
    let mut look = e.find("w:rPr").cloned().unwrap_or(El::new("w:rPr"));
    let format = e.val("w:numFmt").unwrap_or("decimal".into());
    if format == "bullet" {
        let font = font(e).unwrap_or_default();
        let show = |c: char| glyph(&font, c as u32).unwrap_or('•');
        text = text.chars().map(show).collect();
        // Fonts of symbols do not have it by the number it has elsewhere.
        look.remove("w:rFonts");
    }
    Level {
        start: e
            .find("w:start")
            .and_then(|s| s.number("w:val"))
            .unwrap_or(1),
        format,
        text,
        props: e.find("w:pPr").cloned().into_iter().collect(),
        look,
        part: e.val("w:suff").unwrap_or("tab".into()),
        again: e.find("w:lvlRestart").and_then(|r| r.number("w:val")),
    }
}

impl Lists {
    pub fn read(text: Option<&str>) -> Lists {
        let mut own = Lists::default();
        let Some(root) = text.and_then(xml::root) else {
            return own;
        };
        let place = |e: &El| e.number("w:ilvl").unwrap_or(0).clamp(0, 8) as usize;
        for e in root.els().filter(|e| e.name == "w:abstractNum") {
            let Some(id) = e.number("w:abstractNumId") else {
                continue;
            };
            let mut levels = vec![Level::default(); 9];
            for l in e.els().filter(|e| e.name == "w:lvl") {
                levels[place(l)] = level(l);
            }
            own.kinds.insert(id, levels);
        }
        for e in root.els().filter(|e| e.name == "w:num") {
            let kind = e.find("w:abstractNumId").and_then(|a| a.number("w:val"));
            let (Some(id), Some(kind)) = (e.number("w:numId"), kind) else {
                continue;
            };
            let mut other = HashMap::new();
            for o in e.els().filter(|e| e.name == "w:lvlOverride") {
                let at = place(o);
                let old = own.kinds.get(&kind).and_then(|k| k.get(at)).cloned();
                let mut new = o.find("w:lvl").map(level).or(old).unwrap_or_default();
                if let Some(start) = o.find("w:startOverride").and_then(|s| s.number("w:val")) {
                    new.start = start;
                }
                other.insert(at, new);
            }
            own.lists.insert(id, (kind, other));
        }
        own
    }

    pub fn level(&self, (id, at): (i32, usize)) -> Option<&Level> {
        let (kind, other) = self.lists.get(&id)?;
        other.get(&at).or_else(|| self.kinds.get(kind)?.get(at))
    }

    /// Whether a list has a mark before each paragraph and no number.
    pub fn bullet(&self, id: i32) -> bool {
        self.level((id, 0)).is_some_and(|l| l.format == "bullet")
    }

    /// Numbers no list or kind of list has yet.
    pub fn free(&self) -> (i32, i32) {
        let next = |all: Option<&i32>| all.map_or(1, |n| n.saturating_add(1).max(1));
        (next(self.kinds.keys().max()), next(self.lists.keys().max()))
    }
}

/// Counts through a document and says what stands before each paragraph of a list.
#[derive(Default)]
pub struct Counter {
    /// By the kind of list. In Word lists of one `w:abstractNum` are one list with other looks, and go on from each other
    /// unless one says where it begins. ECMA-376 part 1, 17.9.26 has an example: of the lists 5, 5, 6 and 5 of one kind,
    /// where 6 begins at 1 again, the last one is the second and not the third.
    at: HashMap<i32, [Option<i32>; 9]>,
    begun: std::collections::HashSet<i32>,
}

impl Counter {
    /// The number of the item that came last at this level. None for dots, and for what has no number.
    fn number(&self, lists: &Lists, (id, at): (i32, usize)) -> Option<i32> {
        let counted = !matches!(&*lists.level((id, at))?.format, "bullet" | "none");
        self.at.get(&lists.lists.get(&id)?.0)?[at].filter(|_| counted)
    }

    pub fn next(&mut self, lists: &Lists, (id, at): (i32, usize)) -> Option<String> {
        let (kind, other) = lists.lists.get(&id)?;
        let counts = self.at.entry(*kind).or_default();
        // A list that says where it begins does so the first time it comes.
        if self.begun.insert(id) && !other.is_empty() {
            for level in other.keys() {
                counts[*level] = None;
            }
        }
        let own = lists.level((id, at))?;
        counts[at] = Some(counts[at].map_or(own.start, |n| n.saturating_add(1)));
        for (deeper, count) in counts.iter_mut().enumerate().skip(at + 1) {
            let again = lists.level((id, deeper)).and_then(|l| l.again);
            if again.is_none_or(|n| (at as i32) < n) {
                *count = None;
            }
        }
        if own.format == "none" {
            return Some(String::new());
        }
        let mut out = String::new();
        let mut chars = own.text.chars().peekable();
        while let Some(c) = chars.next() {
            let level = chars.peek().and_then(|d| d.to_digit(10));
            let level = level.filter(|d| c == '%' && (1..=9).contains(d));
            let Some(level) = level else {
                out.push(c);
                continue;
            };
            chars.next();
            let level = level as usize - 1;
            let Some(of) = lists.level((id, level)) else {
                continue;
            };
            let n = counts[level].unwrap_or(of.start);
            out.push_str(&number(n, &of.format));
        }
        Some(out)
    }
}

/// A number the way a list writes it.
pub fn number(n: i32, format: &str) -> String {
    let letters = |first: u8| {
        if n < 1 {
            return n.to_string();
        }
        // After z comes aa, then bb.
        let c = (first + ((n - 1) % 26) as u8) as char;
        String::from(c).repeat(((n - 1) / 26 + 1).min(10) as usize)
    };
    match format {
        "lowerLetter" => letters(b'a'),
        "upperLetter" => letters(b'A'),
        "lowerRoman" => roman(n).to_lowercase(),
        "upperRoman" => roman(n),
        "decimalZero" => format!("{n:02}"),
        "decimalFullWidth" | "decimalFullWidth2" => {
            let wide = |c: char| c.to_digit(10).and_then(|d| char::from_u32(0xFF10 + d));
            n.to_string().chars().filter_map(wide).collect()
        }
        "decimalEnclosedCircle" | "decimalEnclosedCircleChinese" if (1..=20).contains(&n) => {
            char::from_u32(0x2460 + n as u32 - 1).unwrap_or('①').into()
        }
        "ideographTraditional" if (1..=10).contains(&n) => "甲乙丙丁戊己庚辛壬癸"
            .chars()
            .nth(n as usize - 1)
            .map(String::from)
            .unwrap_or_default(),
        "chineseCounting"
        | "chineseCountingThousand"
        | "japaneseCounting"
        | "ideographDigital"
        | "taiwaneseCounting"
        | "taiwaneseCountingThousand" => chinese(n, "〇一二三四五六七八九", "十百千"),
        "chineseLegalSimplified" => chinese(n, "零壹贰叁肆伍陆柒捌玖", "拾佰仟"),
        "ideographLegalTraditional" => chinese(n, "零壹貳參肆伍陸柒捌玖", "拾佰仟"),
        _ => n.to_string(),
    }
}

fn roman(n: i32) -> String {
    if !(1..4000).contains(&n) {
        return n.to_string();
    }
    let steps = [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    let (mut n, mut out) = (n, String::new());
    for (value, sign) in steps {
        while n >= value {
            out.push_str(sign);
            n -= value;
        }
    }
    out
}

fn chinese(n: i32, digits: &str, tens: &str) -> String {
    if !(1..10000).contains(&n) {
        return n.to_string();
    }
    let digit = |d: i32| digits.chars().nth(d as usize).unwrap_or('〇');
    let (mut out, mut gap) = (String::new(), false);
    for (power, unit) in [(1000, 2), (100, 1), (10, 0), (1, usize::MAX)] {
        let d = n / power % 10;
        if d == 0 {
            gap = !out.is_empty();
            continue;
        }
        if std::mem::take(&mut gap) {
            out.push(digit(0));
        }
        // Ten to nineteen go without the one.
        if !(d == 1 && power == 10 && out.is_empty() && digits.contains('一')) {
            out.push(digit(d));
        }
        out.extend(tens.chars().nth(unit));
    }
    out
}

/// What stands before a paragraph of a list.
#[derive(Clone, Debug, PartialEq)]
pub struct Marker {
    pub text: String,
    /// Its own number, without those of the levels above that the text may have as well.
    pub number: Option<i32>,
}

/// The words before the paragraphs of lists, by the place of the paragraph in `blocks` and what is in them.
pub fn markers(
    blocks: &[Rc<Block>],
    styles: &Styles,
    lists: &Lists,
) -> HashMap<Vec<usize>, Marker> {
    fn each(blocks: &[Rc<Block>], path: &mut Vec<usize>, see: &mut impl FnMut(&[usize], &Par)) {
        for (i, block) in blocks.iter().enumerate() {
            path.push(i);
            match &**block {
                Block::Par(par) => see(path, par),
                Block::Held(held) => each(&held.blocks, path, see),
                Block::Table(table) => {
                    for (r, row) in table.rows.iter().enumerate() {
                        for (c, cell) in row.cells.iter().enumerate() {
                            path.extend([r, c]);
                            each(&cell.blocks, path, see);
                            path.truncate(path.len() - 2);
                        }
                    }
                }
                Block::Raw(_) => {}
            }
            path.pop();
        }
    }
    let mut out = HashMap::new();
    let mut counter = Counter::default();
    // What a style says about lists is asked for once.
    let mut known: HashMap<Option<String>, Option<(i32, usize)>> = HashMap::new();
    each(blocks, &mut Vec::new(), &mut |path, par| {
        let own = par.props.find("w:numPr");
        let list = if own.is_some() {
            styles.set(&par.props, &[], lists).list
        } else {
            let style = par.props.val("w:pStyle");
            *known
                .entry(style)
                .or_insert_with(|| styles.set(&par.props, &[], lists).list)
        };
        let Some(list) = list else {
            return;
        };
        if let Some(text) = counter.next(lists, list) {
            let number = counter.number(lists, list);
            out.insert(path.to_vec(), Marker { text, number });
        }
    });
    out
}

/// The name Windows knows a font by, and a stand-in for those it does not come with.
pub fn installed(name: &str) -> &str {
    match name.trim_start_matches('@') {
        "宋体" | "新宋体" | "方正小标宋简体" | "方正小标宋_GBK" => "SimSun",
        "黑体" => "SimHei",
        "仿宋" | "仿宋_GB2312" | "FangSong_GB2312" | "方正仿宋_GBK" | "方正仿宋简体" => {
            "FangSong"
        }
        "楷体" | "楷体_GB2312" | "KaiTi_GB2312" | "方正楷体_GBK" | "方正楷体简体" => {
            "KaiTi"
        }
        "微软雅黑" => "Microsoft YaHei",
        "等线" => "DengXian",
        "等线 Light" => "DengXian Light",
        "新細明體" => "PMingLiU",
        "細明體" => "MingLiU",
        "標楷體" => "DFKai-SB",
        "微軟正黑體" => "Microsoft JhengHei",
        name => name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_as_lists_write_them() {
        let of = |n, f| number(n, f);
        assert_eq!(of(14, "upperRoman"), "XIV");
        assert_eq!(of(28, "lowerLetter"), "bb");
        for (n, text) in [
            (1, "一"),
            (10, "十"),
            (12, "十二"),
            (20, "二十"),
            (105, "一百〇五"),
            (110, "一百一十"),
        ] {
            assert_eq!(of(n, "chineseCounting"), text);
        }
        assert_eq!(of(3, "decimalEnclosedCircle"), "③");
        assert_eq!(of(0, "upperRoman"), "0");
    }

    #[test]
    fn lists_count_on_and_begin_again() {
        let text = r#"<w:numbering><w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="chineseCounting"/><w:lvlText w:val="第%1章"/></w:lvl><w:lvl w:ilvl="1"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1.%2"/></w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num><w:num w:numId="2"><w:abstractNumId w:val="0"/><w:lvlOverride w:ilvl="0"><w:startOverride w:val="5"/></w:lvlOverride></w:num></w:numbering>"#;
        let lists = Lists::read(Some(text));
        let mut counter = Counter::default();
        let mut next = |l| counter.next(&lists, l).unwrap();
        assert_eq!(next((1, 0)), "第一章");
        assert_eq!(next((1, 1)), "一.1");
        assert_eq!(next((1, 1)), "一.2");
        assert_eq!(next((1, 0)), "第二章");
        assert_eq!(next((1, 1)), "二.1");
        assert_eq!(next((2, 0)), "第五章");
        assert_eq!(next((2, 0)), "第六章");
        assert_eq!(lists.free(), (1, 3));
    }

    /// The example of ECMA-376 part 1, 17.9.26: "the numbering of the fourth paragraph becomes "2", because it is
    /// incremented based on the new reset value". Were each `w:num` counted for itself, it would be 3.
    #[test]
    fn lists_of_one_kind_go_on_from_each_other() {
        let text = r#"<w:numbering><w:abstractNum w:abstractNumId="4"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1"/></w:lvl></w:abstractNum><w:num w:numId="5"><w:abstractNumId w:val="4"/></w:num><w:num w:numId="6"><w:abstractNumId w:val="4"/><w:lvlOverride w:ilvl="0"><w:startOverride w:val="1"/></w:lvlOverride></w:num></w:numbering>"#;
        let lists = Lists::read(Some(text));
        let mut counter = Counter::default();
        let all = [5, 5, 6, 5].map(|id| counter.next(&lists, (id, 0)).unwrap());
        assert_eq!(all, ["1", "2", "1", "2"]);
    }

    #[test]
    fn a_level_that_counts_on() {
        let level = |n: usize, more: &str| {
            format!(
                r#"<w:lvl w:ilvl="{n}"><w:start w:val="1"/><w:numFmt w:val="decimal"/>{more}<w:lvlText w:val="%{}"/></w:lvl>"#,
                n + 1
            )
        };
        let text = format!(
            r#"<w:numbering><w:abstractNum w:abstractNumId="0">{}{}{}</w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num></w:numbering>"#,
            level(0, ""),
            level(1, r#"<w:lvlRestart w:val="0"/>"#),
            level(2, r#"<w:lvlRestart w:val="1"/>"#),
        );
        let lists = Lists::read(Some(&text));
        let mut counter = Counter::default();
        let mut next = |at| counter.next(&lists, (1, at)).unwrap();
        assert_eq!([0, 1, 2, 1, 2].map(&mut next), ["1", "1", "1", "2", "2"]);
        // The second never begins again, the third only after the first.
        assert_eq!([0, 1, 2].map(&mut next), ["2", "3", "1"]);
    }

    #[test]
    fn bold_in_what_is_bold() {
        let text = r#"<w:styles><w:style w:type="paragraph" w:styleId="A"><w:rPr><w:b/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="B"><w:basedOn w:val="A"/><w:rPr><w:b/></w:rPr></w:style><w:style w:type="character" w:styleId="S"><w:rPr><w:b/><w:i/></w:rPr></w:style></w:styles>"#;
        let styles = Styles::read(Some(text), None);
        let el = |text| xml::root(text).unwrap();
        let base = styles.base(&el(r#"<w:pPr><w:pStyle w:val="B"/></w:pPr>"#), &[]);
        assert!(base.bold);
        let strong = styles.look(&base, &el(r#"<w:rPr><w:rStyle w:val="S"/></w:rPr>"#));
        assert!(!strong.bold && strong.italic);
        let own = styles.look(&base, &el(r#"<w:rPr><w:rStyle w:val="S"/><w:b/></w:rPr>"#));
        assert!(own.bold);
    }

    #[test]
    fn a_style_that_is_based_on_itself() {
        let text = r#"<w:styles><w:style w:type="paragraph" w:styleId="A"><w:basedOn w:val="B"/><w:rPr><w:b/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="B"><w:basedOn w:val="A"/><w:rPr><w:sz w:val="30"/></w:rPr></w:style></w:styles>"#;
        let styles = Styles::read(Some(text), None);
        let par = xml::root(r#"<w:pPr><w:pStyle w:val="A"/></w:pPr>"#).unwrap();
        let look = styles.base(&par, &[]);
        assert!(look.bold && look.size == 30);
    }
}
