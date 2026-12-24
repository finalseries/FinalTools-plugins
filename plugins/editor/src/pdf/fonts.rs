//! Windows' own fonts, of which a PDF gets the letters it needs.

use std::collections::BTreeMap;
use std::path::PathBuf;

use lopdf::{Dictionary, Object, ObjectId, StringFormat};
use subsetter::GlyphRemapper;
use ttf_parser::{name_id, Face};

use super::paper::Paper;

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

    /// The one nearest to a font of a file. `flags` are those of its description.
    pub fn like(name: &str, flags: i64) -> Style {
        let name = name.split_once('+').map_or(name, |n| n.1);
        let small: String = name.chars().filter(|c| c.is_alphanumeric()).collect();
        let small = small.to_lowercase();
        let has = |all: &[&str]| all.iter().any(|w| small.contains(w));
        let known = FAMILIES
            .iter()
            .enumerate()
            .flat_map(|(i, f)| f.names.iter().map(move |n| (i, n)))
            .filter(|(_, n)| small.starts_with(**n))
            .max_by_key(|(_, n)| n.len());
        let family = known.map_or_else(
            || match flags {
                _ if has(&["mono", "code", "typewriter"]) || flags & 1 != 0 => COURIER,
                _ if has(&["serif", "roman", "song", "ming"]) && !has(&["sans"])
                    || flags & 2 != 0 =>
                {
                    TIMES
                }
                _ => ARIAL,
            },
            |k| k.0,
        );
        Style {
            family,
            bold: has(&["bold", "black", "heavy", "semibold"]) || flags & (1 << 18) != 0,
            slanted: has(&["italic", "oblique", "slanted", "cmti"]) || flags & 64 != 0,
        }
    }
}

struct Loaded {
    data: Vec<u8>,
    used: GlyphRemapper,
    /// The letters that were asked for, by their number in the smaller font.
    letters: BTreeMap<u16, (char, f64)>,
    /// The font has no slant of its own.
    flat: bool,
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
        let face = Face::parse(&data, 0).ok()?;
        // Some may not be put into other files.
        let may = face.permissions() != Some(ttf_parser::Permissions::Restricted)
            && face.is_subsetting_allowed();
        if !may || face.tables().glyf.is_none() {
            return None;
        }
        Some(Loaded {
            flat: style.slanted && n < 2,
            used: GlyphRemapper::new(),
            letters: BTreeMap::new(),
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
        let mut found = None;
        for family in self.order.clone() {
            let Some(loaded) = self.load(family) else {
                continue;
            };
            let Ok(face) = Face::parse(&loaded.data, 0) else {
                continue;
            };
            if let Some(glyph) = face.glyph_index(c) {
                let em = f64::from(face.units_per_em());
                let wide = f64::from(face.glyph_hor_advance(glyph).unwrap_or(0)) / em;
                let new = loaded.used.remap(glyph.0);
                loaded.letters.insert(new, (c, wide));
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
            let face = self.load(family).map(|l| Face::parse(&l.data, 0));
            if let Some(Ok(face)) = face {
                let em = f64::from(face.units_per_em());
                return (
                    f64::from(face.ascender()) / em,
                    -f64::from(face.descender()) / em,
                );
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

    /// Puts the fonts into a file: by which of the set they are.
    pub fn embed(&self, paper: &mut Paper) -> Result<BTreeMap<usize, ObjectId>, String> {
        let mut out = BTreeMap::new();
        for (family, loaded) in &self.loaded {
            let Some(loaded) = loaded.as_ref().filter(|l| !l.letters.is_empty()) else {
                continue;
            };
            let id = loaded.embed(paper).ok_or("这个字体放不进 PDF")?;
            out.insert(*family, id);
        }
        Ok(out)
    }
}

fn name(text: &str) -> Object {
    Object::Name(text.into())
}

impl Loaded {
    fn embed(&self, paper: &mut Paper) -> Option<ObjectId> {
        let face = Face::parse(&self.data, 0).ok()?;
        let small = subsetter::subset(&self.data, 0, &self.used).ok()?;
        let called = face
            .names()
            .into_iter()
            .find(|n| n.name_id == name_id::POST_SCRIPT_NAME);
        let called = called.and_then(|n| n.to_string()).unwrap_or("Font".into());
        // Six letters that tell this part of the font from others.
        let mut mark = self
            .letters
            .values()
            .fold(17u32, |h, l| h.wrapping_mul(31).wrapping_add(l.0 as u32));
        let tag: String = (0..6)
            .map(|_| {
                let c = (b'A' + (mark % 26) as u8) as char;
                mark = (mark / 26) ^ mark.rotate_left(11);
                c
            })
            .collect();
        let called = format!("{tag}+{called}");
        let em = f64::from(face.units_per_em());
        let of = |n: i16| (f64::from(n) / em * 1000.).round() as i64;

        let mut file = Dictionary::new();
        file.set("Length1", small.len() as i64);
        let file = paper.add_stream(file, small);
        let bbox = face.global_bounding_box();
        let mut about = Dictionary::new();
        about.set("Type", name("FontDescriptor"));
        about.set("FontName", name(&called));
        about.set("Flags", 4);
        let bbox = [bbox.x_min, bbox.y_min, bbox.x_max, bbox.y_max];
        about.set("FontBBox", bbox.map(|n| Object::Integer(of(n))).to_vec());
        about.set("ItalicAngle", face.italic_angle());
        about.set("Ascent", of(face.ascender()));
        about.set("Descent", of(face.descender()));
        about.set(
            "CapHeight",
            of(face.capital_height().unwrap_or(face.ascender())),
        );
        about.set("StemV", if face.is_bold() { 140 } else { 80 });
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
        let wide = self.letters.iter().flat_map(|(glyph, (_, wide))| {
            let wide = Object::Real((wide * 1e6).round() / 1000.);
            [Object::Integer((*glyph).into()), Object::Array(vec![wide])]
        });
        below.set("W", wide.collect::<Vec<_>>());
        below.set("CIDToGIDMap", name("Identity"));
        let below = paper.add(below);

        // So that it can be copied and found.
        let mut map = String::from(
            "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo \
             << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /Adobe-Identity-UCS def\n\
             /CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n",
        );
        let all: Vec<_> = self.letters.iter().collect();
        for part in all.chunks(100) {
            map += &format!("{} beginbfchar\n", part.len());
            for (glyph, (c, _)) in part {
                let units = c
                    .encode_utf16(&mut [0; 2])
                    .iter()
                    .map(|u| format!("{u:04X}"))
                    .collect::<String>();
                map += &format!("<{glyph:04X}> <{units}>\n");
            }
            map += "endbfchar\n";
        }
        map += "endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n";
        let map = paper.add_stream(Dictionary::new(), map.into_bytes());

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
    bytes.iter().map(|b| *b as char).collect()
}
