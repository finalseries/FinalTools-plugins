//! `theme.json`, one per look (外观主题, 04's REQ-443 to REQ-449): colours, pictures and a character, for the light mode,
//! for the dark one, or for both. It lies beside its pictures in a folder of its own, or in a plug-in's folder. It is data
//! and nothing else: it names no program and no address, and a file it names is one beside it (SAFE-412).
//!
//! Every theme passes [`decode`] before a colour of it is drawn. What is drawn may still differ from what is written here:
//! a text is kept readable whatever a theme says (REQ-446), which is `ft-prefs-core`'s work. `docs/12-themes/design.md`
//! has the format.

use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::manifest::{is_id, is_plain_file, is_text, MAX_AUTHOR, MAX_DESCRIPTION, MAX_NAME};
use crate::version::Version;

/// The file's name in a theme's folder.
pub const FILE: &str = "theme.json";
/// The format this build reads.
pub const FORMAT: u32 = 1;
/// A theme's file is a few hundred bytes; anything over this is refused unread.
pub const MAX_THEME: usize = 64 * 1024;
/// Where the pictures are from and their licence, each.
pub const MAX_CREDIT: usize = 128;
/// The kinds of picture a theme has.
pub const PICTURES: [&str; 2] = ["png", "jpg"];
/// The most bytes a picture has, and the most pixels it is wide and high.
pub const MAX_PICTURE: usize = 4 * 1024 * 1024;
pub const PICTURE_SIZE: (u32, u32) = (1_920, 1_200);
/// How high a character is, in parts of a hundred of the results' height.
pub const CHARACTER_HEIGHT: std::ops::RangeInclusive<u8> = 30..=100;

/// A colour, written `#RRGGBB`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Colour(pub u8, pub u8, pub u8);

impl Colour {
    fn parse(text: &str) -> Option<Colour> {
        let digits = text.strip_prefix('#')?;
        if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let n = u32::from_str_radix(digits, 16).ok()?;
        let [_, r, g, b] = n.to_be_bytes();
        Some(Colour(r, g, b))
    }
}

/// The file as written.
#[derive(Deserialize)]
struct Raw {
    id: String,
    name: String,
    version: String,
    author: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    art: Option<Art>,
    #[serde(default)]
    light: Option<RawSide>,
    #[serde(default)]
    dark: Option<RawSide>,
}

/// Where a theme's pictures are from. The store shows both.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Art {
    pub source: String,
    pub license: String,
}

#[derive(Deserialize)]
struct RawSide {
    #[serde(default)]
    colours: RawColours,
    #[serde(default)]
    images: Images,
    #[serde(default)]
    character: Option<Character>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawColours {
    background: Option<String>,
    text: Option<String>,
    secondary: Option<String>,
    accent: Option<String>,
    border: Option<String>,
    warning: Option<String>,
}

/// The colours a side gives; one it leaves out is the program's own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Colours {
    pub background: Option<Colour>,
    pub text: Option<Colour>,
    pub secondary: Option<Colour>,
    pub accent: Option<Colour>,
    pub border: Option<Colour>,
    pub warning: Option<Colour>,
}

/// The pictures behind the windows (REQ-444), by their file names.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Images {
    /// For every window that has none of its own.
    pub background: Option<String>,
    /// Behind the input row.
    pub input: Option<String>,
    pub history: Option<String>,
    pub centre: Option<String>,
}

/// The corner of the window a character stands in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Corner {
    Left,
    Right,
}

/// The character (REQ-445): a picture that is see-through around it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Character {
    pub image: String,
    pub side: Corner,
    /// One of [`CHARACTER_HEIGHT`].
    pub height: u8,
}

/// The look in one mode.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Side {
    pub colours: Colours,
    pub images: Images,
    pub character: Option<Character>,
}

/// A theme that passed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Theme {
    pub id: String,
    pub name: String,
    pub version: Version,
    pub author: String,
    pub description: String,
    pub art: Option<Art>,
    /// At least one of the two is there.
    pub light: Option<Side>,
    pub dark: Option<Side>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Longer than [`MAX_THEME`].
    TooLong,
    /// Not the JSON object of a theme: the reader's own words.
    Json(String),
    /// Of a later format, which a later FinalTools reads.
    Newer(u32),
    Id,
    Name,
    Version,
    Author,
    Description,
    /// It has pictures and does not say where they are from and under which licence, or not within the lengths.
    Art,
    /// Neither `light` nor `dark`, or one with nothing in it.
    Empty,
    /// The colour of this name, such as `light.text`, is not `#RRGGBB`.
    Colour(String),
    /// The picture of this name, such as `dark.input`, is not a plain `.png` or `.jpg` file name.
    Picture(String),
    /// The character's height is out of range.
    Height,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::TooLong => write!(f, "{FILE} is longer than {MAX_THEME} bytes"),
            Refusal::Json(why) => write!(f, "{FILE} is not a theme: {why}"),
            Refusal::Newer(v) => write!(f, "the theme is of format {v}, this build reads {FORMAT}"),
            Refusal::Id => write!(f, "id is not the name of a theme"),
            Refusal::Name => write!(f, "name is not 1 to {MAX_NAME} characters on one line"),
            Refusal::Version => write!(f, "version is not MAJOR.MINOR.PATCH"),
            Refusal::Author => write!(f, "author is not 1 to {MAX_AUTHOR} characters on one line"),
            Refusal::Description => write!(f, "description is not at most {MAX_DESCRIPTION} characters on one line"),
            Refusal::Art => write!(f, "a theme with pictures says in art where they are from (source) and under which licence (license), each 1 to {MAX_CREDIT} characters"),
            Refusal::Empty => write!(f, "a theme has light, dark or both, each with something in it"),
            Refusal::Colour(of) => write!(f, "{of} is not a colour written #RRGGBB"),
            Refusal::Picture(of) => write!(f, "{of} is not a plain .png or .jpg file name"),
            Refusal::Height => write!(f, "the character's height is not {} to {}", CHARACTER_HEIGHT.start(), CHARACTER_HEIGHT.end()),
        }
    }
}

impl std::error::Error for Refusal {}

/// The whole check: the text is a theme and everything in it is as it must be. A field this build does not know is passed
/// over.
pub fn decode(text: &str) -> Result<Theme, Refusal> {
    #[derive(Deserialize)]
    struct Head {
        format: u32,
    }
    if text.len() > MAX_THEME {
        return Err(Refusal::TooLong);
    }
    let json = |e: serde_json::Error| Refusal::Json(e.to_string());
    let doc: Value = serde_json::from_str(text).map_err(json)?;
    // serde reads a struct from an array too, field by field; the format names its fields.
    let array = || Refusal::Json("an array stands where an object belongs".into());
    if doc.is_array() {
        return Err(array());
    }
    // The format first: what a later one looks like is not known here.
    let head = Head::deserialize(&doc).map_err(json)?;
    match head.format {
        FORMAT => {}
        0 => return Err(Refusal::Json("there is no format 0".into())),
        later => return Err(Refusal::Newer(later)),
    }
    if !named_fields(&doc) {
        return Err(array());
    }
    let raw = Raw::deserialize(&doc).map_err(json)?;
    if !is_id(&raw.id) {
        return Err(Refusal::Id);
    }
    if !is_text(&raw.name, MAX_NAME, true) {
        return Err(Refusal::Name);
    }
    let version = Version::parse(&raw.version).ok_or(Refusal::Version)?;
    if !is_text(&raw.author, MAX_AUTHOR, true) {
        return Err(Refusal::Author);
    }
    if !is_text(&raw.description, MAX_DESCRIPTION, false) {
        return Err(Refusal::Description);
    }
    let light = raw.light.map(|s| side("light", s)).transpose()?;
    let dark = raw.dark.map(|s| side("dark", s)).transpose()?;
    let sides = || light.iter().chain(&dark);
    if sides().next().is_none() || sides().any(|s| *s == Side::default()) {
        return Err(Refusal::Empty);
    }
    let credited = |a: &Art| is_text(&a.source, MAX_CREDIT, true) && is_text(&a.license, MAX_CREDIT, true);
    let has_pictures = sides().any(|s| s.character.is_some() || s.images != Images::default());
    if raw.art.as_ref().map_or(has_pictures, |a| !credited(a)) {
        return Err(Refusal::Art);
    }
    Ok(Theme { id: raw.id, name: raw.name, version, author: raw.author, description: raw.description, art: raw.art, light, dark })
}

/// Whether nothing in a file of this format that has named fields is written as an array.
fn named_fields(doc: &Value) -> bool {
    let plain = |v: Option<&Value>| !v.is_some_and(Value::is_array);
    let side = |v: Option<&Value>| plain(v) && ["colours", "images", "character"].iter().all(|k| plain(v.and_then(|v| v.get(k))));
    plain(doc.get("art")) && side(doc.get("light")) && side(doc.get("dark"))
}

/// One side, `of` being its name in the file.
fn side(of: &str, raw: RawSide) -> Result<Side, Refusal> {
    let colour = |name: &str, text: &Option<String>| match text {
        None => Ok(None),
        Some(t) => Colour::parse(t).map(Some).ok_or_else(|| Refusal::Colour(format!("{of}.{name}"))),
    };
    let c = &raw.colours;
    let colours = Colours {
        background: colour("background", &c.background)?,
        text: colour("text", &c.text)?,
        secondary: colour("secondary", &c.secondary)?,
        accent: colour("accent", &c.accent)?,
        border: colour("border", &c.border)?,
        warning: colour("warning", &c.warning)?,
    };
    let i = &raw.images;
    let character = raw.character.as_ref().map(|c| &c.image);
    for (name, file) in [("background", i.background.as_ref()), ("input", i.input.as_ref()), ("history", i.history.as_ref()), ("centre", i.centre.as_ref()), ("character", character)] {
        if file.is_some_and(|f| !PICTURES.iter().any(|ext| is_plain_file(f, ext))) {
            return Err(Refusal::Picture(format!("{of}.{name}")));
        }
    }
    if raw.character.as_ref().is_some_and(|c| !CHARACTER_HEIGHT.contains(&c.height)) {
        return Err(Refusal::Height);
    }
    Ok(Side { colours, images: raw.images, character: raw.character })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn whole() -> Value {
        json!({
            "format": 1, "id": "sakura", "name": "樱花", "version": "1.0.0", "author": "A", "description": "春天",
            "art": { "source": "作者原创", "license": "CC BY 4.0" },
            "light": {
                "colours": { "background": "#FFF7FA", "text": "#33202a", "accent": "#B3326B" },
                "images": { "background": "spring.jpg", "input": "input.png" },
                "character": { "image": "girl.png", "side": "right", "height": 80 }
            },
            "dark": { "colours": { "background": "#241820" } }
        })
    }

    /// The whole theme with the value at `at`, a JSON pointer, replaced.
    fn with(at: &str, value: Value) -> Result<Theme, Refusal> {
        let mut doc = whole();
        *doc.pointer_mut(at).unwrap_or_else(|| panic!("{at}")) = value;
        decode(&doc.to_string())
    }

    fn without(from: &str, field: &str) -> Result<Theme, Refusal> {
        let mut doc = whole();
        doc.pointer_mut(from).and_then(Value::as_object_mut).unwrap().remove(field).unwrap();
        decode(&doc.to_string())
    }

    #[test]
    fn a_theme_is_read() {
        let t = decode(&whole().to_string()).unwrap();
        assert_eq!((t.id.as_str(), t.name.as_str(), t.version.to_string().as_str()), ("sakura", "樱花", "1.0.0"));
        let light = t.light.unwrap();
        assert_eq!(light.colours, Colours { background: Some(Colour(0xFF, 0xF7, 0xFA)), text: Some(Colour(0x33, 0x20, 0x2A)), accent: Some(Colour(0xB3, 0x32, 0x6B)), ..Colours::default() });
        assert_eq!((light.images.background.as_deref(), light.images.input.as_deref(), light.images.history), (Some("spring.jpg"), Some("input.png"), None));
        assert_eq!(light.character, Some(Character { image: "girl.png".into(), side: Corner::Right, height: 80 }));
        assert_eq!(t.dark.unwrap().colours.background, Some(Colour(0x24, 0x18, 0x20)));
    }

    #[test]
    fn one_side_is_enough_and_an_unknown_field_is_passed_over() {
        assert!(without("", "dark").unwrap().dark.is_none());
        assert!(without("", "light").unwrap().light.is_none());
        let mut doc = whole();
        doc["later"] = json!([1]);
        doc["light"]["colours"]["glow"] = json!("#000000");
        assert!(decode(&doc.to_string()).is_ok());
    }

    #[test]
    fn a_theme_with_nothing_in_it_is_refused() {
        let bare = |sides: &str| decode(&format!(r#"{{"format":1,"id":"a","name":"A","version":"1.0.0","author":"B"{sides}}}"#));
        assert_eq!(bare(""), Err(Refusal::Empty));
        assert_eq!(bare(r#","light":{}"#), Err(Refusal::Empty));
        assert_eq!(bare(r##","light":{"colours":{"text":"#000000"}},"dark":{"colours":{}}"##), Err(Refusal::Empty));
        assert!(bare(r##","light":{"colours":{"text":"#000000"}}"##).is_ok(), "colours alone need no art");
    }

    #[test]
    fn the_format_comes_first() {
        // What a later format holds is not looked at.
        for later in [r#"{"format":2,"light":[]}"#, r#"{"format":2,"art":[1]}"#, r#"{"format":2,"dark":{"images":[]}}"#, r#"{"format":2,"id":7}"#] {
            assert_eq!(decode(later), Err(Refusal::Newer(2)), "{later}");
        }
        assert!(matches!(decode("[2]"), Err(Refusal::Json(_))), "a list has no format");
        assert!(matches!(decode(r#"{"format":0}"#), Err(Refusal::Json(_))));
        assert!(matches!(without("", "format"), Err(Refusal::Json(_))));
        assert!(matches!(decode("{ broken"), Err(Refusal::Json(_))));
        assert!(matches!(decode("[1]"), Err(Refusal::Json(_))));
        assert_eq!(decode(&" ".repeat(MAX_THEME + 1)), Err(Refusal::TooLong));
    }

    #[test]
    fn who_made_it_follows_the_manifests_rules() {
        for (at, bad, why) in [
            ("/id", "Sakura", Refusal::Id),
            ("/id", "..", Refusal::Id),
            ("/id", "con", Refusal::Id),
            ("/name", "", Refusal::Name),
            ("/name", "a\nb", Refusal::Name),
            ("/version", "1.0", Refusal::Version),
            ("/author", " A", Refusal::Author),
            ("/description", "a\tb", Refusal::Description),
        ] {
            assert_eq!(with(at, json!(bad)), Err(why), "{at} {bad:?}");
        }
    }

    #[test]
    fn a_colour_is_six_digits_after_a_number_sign() {
        for bad in ["FFF7FA", "#FFF", "#FFF7FA0", "#GGGGGG", "#+1+2+3", " #FFF7FA", "red", ""] {
            assert_eq!(with("/light/colours/text", json!(bad)), Err(Refusal::Colour("light.text".into())), "{bad:?}");
        }
        assert_eq!(with("/dark/colours/background", json!("#12")), Err(Refusal::Colour("dark.background".into())));
    }

    /// SAFE-412: nothing outside the theme's own folder is named.
    #[test]
    fn a_picture_is_a_file_beside_the_theme() {
        for bad in ["../a.png", "a/b.png", r"C:\a.png", r"\\host\a.png", "https://a.example/a.png", "a.gif", "a.exe", ".png", "nul.png", "a.png ", "a.png:b.png", ""] {
            assert_eq!(with("/light/images/input", json!(bad)), Err(Refusal::Picture("light.input".into())), "{bad:?}");
            assert_eq!(with("/light/character/image", json!(bad)), Err(Refusal::Picture("light.character".into())), "{bad:?}");
        }
    }

    #[test]
    fn pictures_need_their_source_and_licence() {
        assert_eq!(without("", "art"), Err(Refusal::Art));
        assert_eq!(with("/art/source", json!("")), Err(Refusal::Art));
        assert_eq!(with("/art/license", json!("a".repeat(MAX_CREDIT + 1))), Err(Refusal::Art));
    }

    #[test]
    fn a_character_has_a_corner_and_a_height() {
        for (height, ok) in [(29, false), (30, true), (100, true), (101, false)] {
            assert_eq!(with("/light/character/height", json!(height)).is_ok(), ok, "{height}");
        }
        assert!(matches!(with("/light/character/side", json!("top")), Err(Refusal::Json(_))));
    }

    /// serde would read these by the order of the fields.
    #[test]
    fn named_fields_are_never_an_array() {
        for at in ["/art", "/light", "/light/colours", "/light/images", "/light/character", "/dark"] {
            assert!(matches!(with(at, json!(["#000000", "#000000"])), Err(Refusal::Json(_))), "{at}");
        }
    }
}
