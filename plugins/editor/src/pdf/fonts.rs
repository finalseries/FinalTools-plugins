//! Windows' own fonts, of which a PDF gets the letters it needs.

use std::collections::BTreeMap;
use std::path::PathBuf;

use lang::{trf, Spoken, Text};
use lopdf::{Dictionary, Object, ObjectId, StringFormat};
use skrifa::instance::{LocationRef, Size};
use skrifa::raw::tables::os2::SelectionFlags;
use skrifa::raw::TableProvider;
use skrifa::string::StringId;
use skrifa::{FontRef, MetadataProvider};
use subsetter::GlyphRemapper;

use super::paper::{name, Paper};

/// A family: what files may call it, how Windows knows it, and its files: plain, bold, slanted and both.
struct Family {
    names: &'static [&'static str],
    shown: &'static str,
    files: [&'static str; 4],
}

const fn one(
    names: &'static [&'static str],
    shown: &'static str,
    files: [&'static str; 4],
) -> Family {
    Family {
        names,
        shown,
        files,
    }
}

// One language: the names fonts have in files.
const FAMILIES: &[Family] = &[
    one(
        &["microsoftyahei", "msyh", "微软雅黑"],
        "Microsoft YaHei",
        ["msyh.ttc", "msyhbd.ttc", "", ""],
    ),
    one(
        &[
            "simsun",
            "nsimsun",
            "宋体",
            "songti",
            "stsong",
            "sourcehanserif",
            "notoserifcjk",
            "fzshusong",
        ],
        "SimSun",
        ["simsun.ttc", "", "", ""],
    ),
    one(
        &[
            "simhei",
            "黑体",
            "heiti",
            "stheiti",
            "sourcehansans",
            "notosanscjk",
            "pingfang",
        ],
        "SimHei",
        ["simhei.ttf", "", "", ""],
    ),
    one(
        &["fangsong", "仿宋", "stfangsong", "fzfangsong"],
        "FangSong",
        ["simfang.ttf", "", "", ""],
    ),
    one(
        &["kaiti", "楷体", "stkaiti", "fzkai"],
        "KaiTi",
        ["simkai.ttf", "", "", ""],
    ),
    one(
        &["dengxian", "等线"],
        "DengXian",
        ["Deng.ttf", "Dengb.ttf", "", ""],
    ),
    one(
        &["microsoftjhenghei", "msjh"],
        "Microsoft JhengHei",
        ["msjh.ttc", "msjhbd.ttc", "", ""],
    ),
    one(
        &["arial", "helvetica", "liberationsans", "nimbussans"],
        "Arial",
        ["arial.ttf", "arialbd.ttf", "ariali.ttf", "arialbi.ttf"],
    ),
    one(
        &[
            "timesnewroman",
            "times",
            "liberationserif",
            "nimbusrom",
            "cmr",
            "lmroman",
            "sfrm",
        ],
        "Times New Roman",
        ["times.ttf", "timesbd.ttf", "timesi.ttf", "timesbi.ttf"],
    ),
    one(
        &[
            "couriernew",
            "courier",
            "liberationmono",
            "nimbusmono",
            "cmtt",
        ],
        "Courier New",
        ["cour.ttf", "courbd.ttf", "couri.ttf", "courbi.ttf"],
    ),
    one(
        &["calibri", "carlito"],
        "Calibri",
        [
            "calibri.ttf",
            "calibrib.ttf",
            "calibrii.ttf",
            "calibriz.ttf",
        ],
    ),
    one(
        &["cambria"],
        "Cambria",
        [
            "cambria.ttc",
            "cambriab.ttf",
            "cambriai.ttf",
            "cambriaz.ttf",
        ],
    ),
    one(
        &["segoeui"],
        "Segoe UI",
        [
            "segoeui.ttf",
            "segoeuib.ttf",
            "segoeuii.ttf",
            "segoeuiz.ttf",
        ],
    ),
    one(
        &["georgia"],
        "Georgia",
        [
            "georgia.ttf",
            "georgiab.ttf",
            "georgiai.ttf",
            "georgiaz.ttf",
        ],
    ),
    one(
        &["verdana", "dejavusans"],
        "Verdana",
        [
            "verdana.ttf",
            "verdanab.ttf",
            "verdanai.ttf",
            "verdanaz.ttf",
        ],
    ),
    one(
        &["tahoma"],
        "Tahoma",
        ["tahoma.ttf", "tahomabd.ttf", "", ""],
    ),
    one(
        &["consolas"],
        "Consolas",
        [
            "consola.ttf",
            "consolab.ttf",
            "consolai.ttf",
            "consolaz.ttf",
        ],
    ),
    // For what those do not have.
    one(&[], "Malgun Gothic", ["malgun.ttf", "malgunbd.ttf", "", ""]),
    one(&[], "Segoe UI Symbol", ["seguisym.ttf", "", "", ""]),
    one(&[], "SimSun-ExtB", ["simsunb.ttf", "", "", ""]),
];

const YAHEI: usize = 0;
const SONG: usize = 1;
const ARIAL: usize = 7;
const TIMES: usize = 8;
const COURIER: usize = 9;

/// Which font something is written in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Style {
    family: usize,
    pub bold: bool,
    pub slanted: bool,
}

impl Style {
    /// The name the screen knows it by.
    pub fn shown(self) -> &'static str {
        FAMILIES[self.family].shown
    }

    /// How it is written down in a note, to be read again.
    pub fn code(self) -> String {
        let (b, i) = (u8::from(self.bold), u8::from(self.slanted));
        format!("{b}{i}{}", self.shown())
    }

    pub fn from_code(code: &str) -> Option<Style> {
        let (how, shown) = code.split_at_checked(2)?;
        Some(Style {
            family: FAMILIES.iter().position(|f| f.shown == shown)?,
            bold: how.starts_with('1'),
            slanted: how.ends_with('1'),
        })
    }

    /// The same for a font that is known here by its name.
    pub fn known(name: &str, flags: i64) -> Option<Style> {
        named(&small(name)).map(|_| Style::like(name, flags))
    }

    /// The one nearest to a font of a file. `flags` are those of its description.
    pub fn like(name: &str, flags: i64) -> Style {
        let small = small(name);
        let has = |all: &[&str]| all.iter().any(|w| small.contains(w));
        let family = named(&small).unwrap_or_else(|| match flags {
            _ if has(&["mono", "code", "typewriter"]) || flags & 1 != 0 => COURIER,
            _ if has(&["serif", "roman", "song", "ming"]) && !has(&["sans"]) || flags & 2 != 0 => {
                TIMES
            }
            _ => ARIAL,
        });
        Style {
            family,
            bold: has(&["bold", "black", "heavy", "semibold"]) || flags & (1 << 18) != 0,
            slanted: has(&["italic", "oblique", "slanted", "cmti"]) || flags & 64 != 0,
        }
    }
}

/// The name of a font without what is not its letters.
fn small(name: &str) -> String {
    let name = name.split_once('+').map_or(name, |n| n.1);
    let small: String = name.chars().filter(|c| c.is_alphanumeric()).collect();
    small.to_lowercase()
}

fn named(small: &str) -> Option<usize> {
    let all = FAMILIES.iter().enumerate();
    all.flat_map(|(i, f)| f.names.iter().map(move |n| (i, n)))
        .filter(|(_, n)| small.starts_with(**n))
        .max_by_key(|(_, n)| n.len())
        .map(|k| k.0)
}

struct Loaded {
    data: Vec<u8>,
    used: GlyphRemapper,
    /// The letters that were asked for, numbered from 1 in the text, with their glyph in the smaller font and how wide
    /// they are. Two of them may look the same.
    letters: Vec<(char, u16, f64)>,
    /// The font has no slant of its own.
    flat: bool,
    /// It has no bold letters of its own.
    thin: bool,
}

/// Whether a font may be put into other files, and only a part of it. One that does not say may not.
fn may(face: &FontRef) -> bool {
    face.os2().is_ok_and(|os2| {
        let told = os2.fs_type();
        // Of several the first versions take the one that allows most.
        let restricted = match os2.version() {
            0..=2 => told & 0xF != 0 && told & 0xC == 0,
            _ => told & 0xF == 2,
        };
        !restricted && (os2.version() < 2 || told & 0x100 == 0)
    })
}

fn folders() -> Vec<PathBuf> {
    let from = |key: &str, rest: &str| Some(PathBuf::from(std::env::var_os(key)?).join(rest));
    [
        from("SystemRoot", "Fonts"),
        from("LOCALAPPDATA", "Microsoft/Windows/Fonts"),
    ]
    .into_iter()
    .flatten()
    .collect()
}

impl Loaded {
    fn new(family: usize, style: Style) -> Option<Loaded> {
        let nth = usize::from(style.bold) + 2 * usize::from(style.slanted);
        let files = &FAMILIES[family].files;
        // Without one of its own the plain one is taken, or the bold one.
        let order = [nth, nth & 1, 0];
        let (n, file) = order
            .iter()
            .map(|n| (*n, files[*n]))
            .find(|f| !f.1.is_empty())?;
        let data = folders()
            .iter()
            .find_map(|f| std::fs::read(f.join(file)).ok())?;
        let face = FontRef::from_index(&data, 0).ok()?;
        let sized = face.head().is_ok_and(|h| h.units_per_em() > 0);
        if !sized || !may(&face) || face.glyf().is_err() {
            return None;
        }
        Some(Loaded {
            flat: style.slanted && n < 2,
            thin: style.bold && n & 1 == 0,
            used: GlyphRemapper::new(),
            letters: Vec::new(),
            data,
        })
    }
}

/// The fonts a piece of text needs.
pub struct Set {
    style: Style,
    order: Vec<usize>,
    loaded: BTreeMap<usize, Option<Loaded>>,
    known: BTreeMap<char, Option<(usize, u16, f64)>>,
}

/// Letters of one font: which of the set it is, the bytes that draw them, and how wide they are in heights of the font.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub font: usize,
    pub bytes: Vec<u8>,
    pub wide: f64,
}

impl Set {
    pub fn new(style: Style) -> Set {
        let serif = matches!(style.family, TIMES | SONG);
        let mut order = vec![style.family];
        let more = if serif { [SONG, YAHEI] } else { [YAHEI, SONG] };
        order.extend(more);
        order.extend([
            ARIAL,
            FAMILIES.len() - 3,
            FAMILIES.len() - 2,
            FAMILIES.len() - 1,
        ]);
        Set {
            style,
            order,
            loaded: BTreeMap::new(),
            known: BTreeMap::new(),
        }
    }

    fn load(&mut self, family: usize) -> Option<&mut Loaded> {
        let style = self.style;
        let slot = self.loaded.entry(family);
        slot.or_insert_with(|| Loaded::new(family, style)).as_mut()
    }

    /// The font that has a letter, its number there and how wide it is.
    fn find(&mut self, c: char) -> Option<(usize, u16, f64)> {
        if let Some(known) = self.known.get(&c) {
            return *known;
        }
        if joined(c) {
            return None;
        }
        let mut found = None;
        for family in self.order.clone() {
            let Some(loaded) = self.load(family) else {
                continue;
            };
            let Ok(face) = FontRef::from_index(&loaded.data, 0) else {
                continue;
            };
            let em = f64::from(face.head().map_or(1000, |h| h.units_per_em()));
            let glyph = face.charmap().map(c);
            if let Some((glyph, number)) =
                glyph.and_then(|g| Some((g, g.to_u32().try_into().ok()?)))
            {
                let widths = face.glyph_metrics(Size::unscaled(), LocationRef::default());
                let wide = f64::from(widths.advance_width(glyph).unwrap_or(0.)) / em;
                let glyph = loaded.used.remap(number);
                loaded.letters.push((c, glyph, wide));
                let new = loaded.letters.len() as u16;
                found = Some((family, new, wide));
                break;
            }
        }
        self.known.insert(c, found);
        found
    }

    /// How wide a letter is in heights of the font; none when no font has it.
    pub fn wide(&mut self, c: char) -> Option<f64> {
        self.find(c).map(|f| f.2)
    }

    /// How far the font goes above and below the line letters stand on.
    pub fn height(&mut self) -> (f64, f64) {
        for family in self.order.clone() {
            let face = self.load(family).map(|l| FontRef::from_index(&l.data, 0));
            if let Some(Ok(face)) = face {
                let all = face.metrics(Size::unscaled(), LocationRef::default());
                let em = f64::from(all.units_per_em);
                return (f64::from(all.ascent) / em, -f64::from(all.descent) / em);
            }
        }
        (0.9, 0.2)
    }

    /// Text as it is drawn. The error is a letter no font has.
    pub fn runs(&mut self, text: &str) -> Result<Vec<Run>, char> {
        let mut out: Vec<Run> = Vec::new();
        for c in text.chars() {
            // Marks that only tell how the others are drawn.
            if matches!(c, '\u{200b}'..='\u{200f}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}') {
                continue;
            }
            let (font, glyph, wide) = self.find(c).ok_or(c)?;
            match out.last_mut() {
                Some(run) if run.font == font => {
                    run.bytes.extend(glyph.to_be_bytes());
                    run.wide += wide;
                }
                _ => out.push(Run {
                    font,
                    bytes: glyph.to_be_bytes().into(),
                    wide,
                }),
            }
        }
        Ok(out)
    }

    /// Whether a font of the set has to be slanted by drawing it so.
    pub fn flat(&self, font: usize) -> bool {
        self.loaded
            .get(&font)
            .is_some_and(|l| l.as_ref().is_some_and(|l| l.flat))
    }

    /// Whether a font of the set has to be made bold by drawing it so.
    pub fn thin(&self, font: usize) -> bool {
        let loaded = self.loaded.get(&font);
        loaded.is_some_and(|l| l.as_ref().is_some_and(|l| l.thin))
    }

    /// Puts the fonts into a file: by which of the set they are.
    pub fn embed(&self, paper: &mut Paper) -> Result<BTreeMap<usize, ObjectId>, Spoken> {
        let mut out = BTreeMap::new();
        for (family, loaded) in &self.loaded {
            let Some(loaded) = loaded.as_ref().filter(|l| !l.letters.is_empty()) else {
                continue;
            };
            let id = loaded.embed(paper).ok_or(Text::new(
                "这个字体放不进 PDF",
                "This font can’t be added to a PDF",
            ))?;
            out.insert(*family, id);
        }
        Ok(out)
    }
}

/// Letters that change with those beside them or are written to the left. Here each is only put after the one before.
fn joined(c: char) -> bool {
    matches!(c as u32,
        0x0590..=0x0DFF | 0x0F00..=0x109F | 0x1780..=0x18AF | 0x1900..=0x1CFF | 0xA800..=0xABFF
        | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFE | 0x10800..=0x11FFF | 0x1E800..=0x1EFFF)
}

/// Why a letter cannot be written.
pub fn why(c: char) -> Spoken {
    Spoken::of(|| {
        if joined(c) {
            trf!(
                "“{c}”这种文字的连写和方向这里排不出来",
                "File Editor can’t set the joined or right-to-left letters that “{c}” is one of"
            )
        } else {
            trf!("没有字体写得出“{c}”", "No font has “{c}”")
        }
    })
}

impl Loaded {
    fn embed(&self, paper: &mut Paper) -> Option<ObjectId> {
        let face = FontRef::from_index(&self.data, 0).ok()?;
        let small = subsetter::subset(&self.data, 0, &self.used).ok()?;
        let called = face.localized_strings(StringId::POSTSCRIPT_NAME);
        let called = called.english_or_first();
        let called = called.map_or("Font".into(), |n| n.to_string());
        let all = face.metrics(Size::unscaled(), LocationRef::default());
        let em = f64::from(all.units_per_em);
        let of = |n: f32| (f64::from(n) / em * 1000.).round() as i64;

        let mut file = Dictionary::new();
        file.set("Length1", small.len() as i64);
        let file = paper.add_stream(file, small);
        // Six letters that tell this part of the font from all others in the file.
        let taken = paper.font_tags();
        let mut tags = (file.0..).map(|n| {
            let letter = |i: u32| (b'A' + (n / 26u32.pow(i) % 26) as u8) as char;
            (0..6).map(letter).collect::<String>()
        });
        let tag = tags.find(|t| !taken.contains(t.as_bytes()))?;
        let called = format!("{tag}+{called}");
        let bbox = all.bounds?;
        let mut about = Dictionary::new();
        about.set("Type", name("FontDescriptor"));
        about.set("FontName", name(&called));
        about.set("Flags", 4);
        let bbox = [bbox.x_min, bbox.y_min, bbox.x_max, bbox.y_max];
        about.set("FontBBox", bbox.map(|n| Object::Integer(of(n))).to_vec());
        about.set("ItalicAngle", all.italic_angle);
        about.set("Ascent", of(all.ascent));
        about.set("Descent", of(all.descent));
        about.set("CapHeight", of(all.cap_height.unwrap_or(all.ascent)));
        let bold = face
            .os2()
            .is_ok_and(|o| o.fs_selection().contains(SelectionFlags::BOLD));
        about.set("StemV", if bold { 140 } else { 80 });
        about.set("FontFile2", file);
        let about = paper.add(about);

        let mut system = Dictionary::new();
        system.set("Registry", Object::string_literal("Adobe"));
        system.set("Ordering", Object::string_literal("Identity"));
        system.set("Supplement", 0);
        let mut below = Dictionary::new();
        below.set("Type", name("Font"));
        below.set("Subtype", name("CIDFontType2"));
        below.set("BaseFont", name(&called));
        below.set("CIDSystemInfo", system);
        below.set("FontDescriptor", about);
        below.set("DW", 1000);
        let wide = self.letters.iter().map(|(.., wide)| {
            // In thousandths.
            Object::Real((wide * 1e6).round() / 1000.)
        });
        let wide = Object::Array(wide.collect());
        below.set("W", vec![Object::Integer(1), wide]);
        let glyphs = [0].into_iter().chain(self.letters.iter().map(|l| l.1));
        let glyphs = glyphs.flat_map(u16::to_be_bytes).collect();
        below.set("CIDToGIDMap", paper.add_stream(Dictionary::new(), glyphs));
        let below = paper.add(below);

        let map = paper.add_stream(Dictionary::new(), to_unicode(&self.letters));

        let mut font = Dictionary::new();
        font.set("Type", name("Font"));
        font.set("Subtype", name("Type0"));
        font.set("BaseFont", name(&called));
        font.set("Encoding", name("Identity-H"));
        font.set("DescendantFonts", vec![Object::Reference(below)]);
        font.set("ToUnicode", map);
        Some(paper.add(font))
    }
}

/// Map the numbers in the text to UTF-16 so it can be copied and found.
fn to_unicode(letters: &[(char, u16, f64)]) -> Vec<u8> {
    use std::io::Write;

    fn hex(n: u16) -> [u8; 4] {
        const DIGITS: &[u8] = b"0123456789ABCDEF";
        [12, 8, 4, 0].map(|shift| DIGITS[usize::from((n >> shift) & 15)])
    }

    const START: &[u8] = b"/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo \
        << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /Adobe-Identity-UCS def\n\
        /CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n";
    const END: &[u8] = b"endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n";

    // 14 bytes per line, four more for a surrogate pair, and up to 26 per block.
    let pairs = letters.iter().filter(|(c, ..)| c.len_utf16() == 2).count();
    let body = 14 * letters.len() + 4 * pairs + 26 * letters.len().div_ceil(100);
    let mut map = Vec::with_capacity(START.len() + body + END.len());
    map.extend_from_slice(START);
    let mut cid = 0u16;
    for part in letters.chunks(100) {
        writeln!(map, "{} beginbfchar", part.len()).unwrap();
        for (c, ..) in part {
            cid = cid.wrapping_add(1);
            map.push(b'<');
            map.extend(hex(cid));
            map.extend_from_slice(b"> <");
            for &unit in c.encode_utf16(&mut [0; 2]).iter() {
                map.extend(hex(unit));
            }
            map.extend_from_slice(b">\n");
        }
        map.extend_from_slice(b"endbfchar\n");
    }
    map.extend_from_slice(END);
    map
}

/// Text as PDF files have it beside what is drawn.
pub fn text(text: &str) -> Object {
    if text.is_ascii() {
        return Object::string_literal(text);
    }
    let units = text.encode_utf16().flat_map(u16::to_be_bytes);
    Object::String(
        [0xFE, 0xFF].into_iter().chain(units).collect(),
        StringFormat::Hexadecimal,
    )
}

pub fn text_of(bytes: &[u8]) -> String {
    if let [0xFE, 0xFF, rest @ ..] = bytes {
        let units: Vec<_> = rest
            .as_chunks()
            .0
            .iter()
            .map(|b| u16::from_be_bytes(*b))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    if let [0xEF, 0xBB, 0xBF, rest @ ..] = bytes {
        return String::from_utf8_lossy(rest).into();
    }
    bytes.iter().map(|b| letter(*b)).collect()
}

/// A letter of the encoding such texts have (ISO 32000-1, annex D).
fn letter(b: u8) -> char {
    const LOW: [char; 8] = ['˘', 'ˇ', 'ˆ', '˙', '˝', '˛', '˚', '˜'];
    const HIGH: [char; 33] = [
        '•', '†', '‡', '…', '—', '–', 'ƒ', '⁄', '‹', '›', '−', '‰', '„', '“', '”', '‘', '’', '‚',
        '™', 'ﬁ', 'ﬂ', 'Ł', 'Œ', 'Š', 'Ÿ', 'Ž', 'ı', 'ł', 'œ', 'š', 'ž', '\u{fffd}', '€',
    ];
    match b {
        0x18..=0x1F => LOW[usize::from(b - 0x18)],
        0x80..=0xA0 => HIGH[usize::from(b - 0x80)],
        _ => b.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn to_unicode_matches_formatted_bytes_through_the_last_cid() {
        use std::fmt::Write;

        let chars = "\0\n<>()\\&Aé中ﬁ\u{d7ff}\u{e000}\u{ffff}\u{10000}🦀\u{10ffff}";
        let letters: Vec<_> = chars
            .chars()
            .cycle()
            .take(usize::from(u16::MAX))
            .map(|c| (c, 7, 0.5))
            .collect();
        for n in [0, 1, 99, 100, 101, 200, 201, 65534, 65535] {
            let mut expected = String::from(
                "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo \
                 << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /Adobe-Identity-UCS def\n\
                 /CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n",
            );
            for start in (0..n).step_by(100) {
                let end = n.min(start + 100);
                writeln!(expected, "{} beginbfchar", end - start).unwrap();
                for cid in start + 1..=end {
                    let c = letters[cid - 1].0;
                    write!(expected, "<{cid:04X}> <").unwrap();
                    for unit in c.to_string().encode_utf16() {
                        write!(expected, "{unit:04X}").unwrap();
                    }
                    expected += ">\n";
                }
                expected += "endbfchar\n";
            }
            expected += "endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n";
            assert!(to_unicode(&letters[..n]) == expected.as_bytes(), "{n} CIDs");
        }
    }

    #[test]
    fn to_unicode_round_trips_an_embedded_font() {
        use crate::pdf::made::{Drawn, Thing, Words};

        let text = "PDF <&> (\\) café 123 PDF";
        let line = Thing::Words {
            base: 30.,
            size: 10.,
            font: ("Courier New".into(), false, false),
            color: 0,
            letters: text
                .chars()
                .enumerate()
                .map(|(i, c)| (c, 10. + i as f64 * 6.))
                .collect(),
        };
        let page = Drawn {
            pages: vec![vec![line]],
            sizes: vec![(300., 60.)],
            pictures: vec![],
        };
        let (bytes, missing) = page.write().unwrap();
        assert!(missing.letters.is_empty());
        let paper = Paper::open(bytes).unwrap();
        assert_eq!(Words::of(&paper).read()[0][0].text, text);
    }

    #[test]
    fn texts_without_a_mark_of_their_encoding() {
        assert_eq!(text_of(b"\x80 5 \xA0 \xE9\x8D"), "• 5 € é“");
        for one in ["ab", "中文 €", "a\nb"] {
            let Object::String(bytes, _) = text(one) else {
                panic!()
            };
            assert_eq!(text_of(&bytes), one);
        }
    }

    #[test]
    fn letters_that_have_to_be_joined_are_refused() {
        let mut set = Set::new(Style::default());
        assert_eq!(set.runs("aש"), Err('ש'));
        assert!(why('ש').contains("方向") && !why('\u{10FFFF}').contains("方向"));
    }

    #[test]
    fn letters_that_look_the_same_have_two_numbers() {
        let mut set = Set::new(Style::default());
        // A space and one that does not break are one glyph in most fonts.
        let runs = set.runs(" \u{a0} ").unwrap();
        let [one] = &runs[..] else { panic!("{runs:?}") };
        assert_eq!(one.bytes, [0, 1, 0, 2, 0, 1]);
    }
}
