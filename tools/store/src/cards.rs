//! What the store's first page shows, as it is written here: the `news` of a plug-in's `store.json`, and `front.json` with
//! what is new in FinalTools itself and the collections. The rules are FinalTools' own ([`crate::news`]). This puts the
//! pictures' addresses where their file names are, and refuses all that FinalTools would leave out without a word, a
//! field it does not know and a card without English among it.

use std::fmt;
use std::path::Path;

use serde::de::{DeserializeOwned, Error, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

use crate::news::{Collection, Kind, News, MAX_COLLECTIONS, MAX_OWN};
use crate::page::{Image, Refusal};
use crate::{is_asset, is_entry_name, sha256, whole_png, INDEX_TAG, RELEASES};

pub const FRONT_FILE: &str = "front.json";
/// What the pictures of FinalTools' own news are named after, as a plug-in's are after its id.
const OWN: &str = "finaltools";

/// A value of JSON in which no object says a field twice, which `Value` alone would take the last of.
#[derive(Debug)]
pub struct Exact(Value);

impl<'de> Deserialize<'de> for Exact {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        struct Any;
        impl<'de> Visitor<'de> for Any {
            type Value = Value;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "a value")
            }

            fn visit_unit<E: Error>(self) -> Result<Value, E> {
                Ok(Value::Null)
            }

            fn visit_bool<E: Error>(self, v: bool) -> Result<Value, E> {
                Ok(v.into())
            }

            fn visit_i64<E: Error>(self, v: i64) -> Result<Value, E> {
                Ok(v.into())
            }

            fn visit_u64<E: Error>(self, v: u64) -> Result<Value, E> {
                Ok(v.into())
            }

            fn visit_f64<E: Error>(self, v: f64) -> Result<Value, E> {
                Ok(v.into())
            }

            fn visit_str<E: Error>(self, v: &str) -> Result<Value, E> {
                Ok(v.into())
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut items: A) -> Result<Value, A::Error> {
                let mut all = Vec::new();
                while let Some(Exact(item)) = items.next_element()? {
                    all.push(item);
                }
                Ok(Value::Array(all))
            }

            fn visit_map<A: MapAccess<'de>>(self, mut fields: A) -> Result<Value, A::Error> {
                let mut all = Map::new();
                while let Some((name, Exact(value))) = fields.next_entry::<String, Exact>()? {
                    if all.contains_key(&name) {
                        return Err(A::Error::custom(format!("{name} is said twice")));
                    }
                    all.insert(name, value);
                }
                Ok(Value::Object(all))
            }
        }
        from.deserialize_any(Any).map(Exact)
    }
}

/// A field that may be left out, where null is not one that is.
pub fn said<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    from: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(from).map(Some)
}

/// The same for one of an enumeration's names.
pub fn said_word<'de, D: Deserializer<'de>, T: DeserializeOwned>(
    from: D,
) -> Result<Option<T>, D::Error> {
    crate::page::word(from).map(Some)
}

/// A file of JSON that is one object, where what is off is told with the field it is in.
pub fn parse<T: DeserializeOwned>(text: &str) -> Result<T, String> {
    let mut from = serde_json::Deserializer::from_str(text);
    let mut at = serde_path_to_error::Track::new();
    let read = crate::page::part(serde_path_to_error::Deserializer::new(&mut from, &mut at));
    let read = read.map_err(|e| format!("{}: {e}", at.path()))?;
    from.end().map_err(|e| e.to_string())?;
    Ok(read)
}

/// The pictures in the folder of a `store.json` or of `front.json`.
pub struct Pictures<'a> {
    pub folder: &'a Path,
    /// Whose they are, which their names in the store begin with.
    pub of: &'a str,
    /// Where they are written under those names. None when they are only looked at.
    pub out: Option<&'a Path>,
}

impl Pictures<'_> {
    /// The picture `file` as the index tells of it, its width and its height. Its name holds its hash, so a new picture never
    /// takes the place of one an index still names.
    pub fn take(&self, file: &str) -> Result<(Image, (u32, u32)), String> {
        let stem = file.strip_suffix(".png").filter(|_| is_entry_name(file));
        let stem = stem.ok_or_else(|| format!("{file:?} is not the name of a .png beside it"))?;
        let bytes = std::fs::read(self.folder.join(file)).map_err(|e| format!("{file}: {e}"))?;
        let size = whole_png(&bytes).map_err(|e| format!("{file}: {e}"))?;
        let sha256 = sha256(&bytes);
        let name = format!("{}-{stem}-{}.png", self.of, &sha256[..12]);
        if let Some(out) = self.out {
            let path = out.join(&name);
            std::fs::write(&path, &bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        }
        Ok((
            Image {
                url: format!("{RELEASES}/{INDEX_TAG}/{name}"),
                size: bytes.len() as u64,
                sha256,
            },
            size,
        ))
    }
}

/// How large a picture is at least, and how wide for its height: what FinalTools' pages leave room for.
struct Room {
    width: u32,
    height: u32,
    ratio: (f64, f64),
}

const COVER: Room = Room {
    width: 816,
    height: 600,
    ratio: (1.2, 1.5),
};
const SECTION: Room = Room {
    width: 744,
    height: 1,
    ratio: (1.3, 2.2),
};

/// Takes the picture whose file name is the field `file` of `object`, and gives back what the index has instead.
fn picture(
    object: &mut Map<String, Value>,
    file: &str,
    room: &Room,
    pictures: &Pictures,
) -> Result<Map<String, Value>, String> {
    let name = object
        .remove(file)
        .ok_or_else(|| format!("{file} is missing"))?;
    let name = name
        .as_str()
        .ok_or_else(|| format!("{file} is not the name of a .png"))?;
    let (image, (width, height)) = pictures.take(name).map_err(|e| format!("{file}: {e}"))?;
    let ratio = f64::from(width) / f64::from(height);
    let (least, most) = room.ratio;
    if width < room.width || height < room.height || ratio < least || ratio > most {
        return Err(format!("{file}: {name} is {width} by {height}; at least {} by {}, and {least} to {most} times as wide as high", room.width, room.height));
    }
    match serde_json::to_value(image) {
        Ok(Value::Object(image)) => Ok(image),
        _ => unreachable!("an image is an object"),
    }
}

/// One card. `listed` is as in [`News::check`].
pub fn card(
    Exact(mut written): Exact,
    pictures: &Pictures,
    listed: Option<&str>,
) -> Result<News, String> {
    // What is not of this shape is left for `read` to tell of.
    if let Some(cover) = written.get_mut("cover").and_then(Value::as_object_mut) {
        for (field, value) in
            picture(cover, "file", &COVER, pictures).map_err(|e| format!("cover.{e}"))?
        {
            if cover.insert(field.clone(), value).is_some() {
                return Err(format!("cover.{field} is not a field"));
            }
        }
    }
    let sections = written.get_mut("sections").and_then(Value::as_array_mut);
    for (n, section) in sections.into_iter().flatten().enumerate() {
        let Some(section) = section.as_object_mut() else {
            continue;
        };
        if section.contains_key("image") {
            return Err(format!("sections[{n}].image is not a field"));
        }
        if section.contains_key("shot") {
            let image = picture(section, "shot", &SECTION, pictures)
                .map_err(|e| format!("sections[{n}].{e}"))?;
            section.insert("image".into(), image.into());
        }
    }
    let news: News = read(&written)?;
    news.check(&is_asset, listed)
        .and_then(|()| news.check_english())
        .map_err(|e| told(e, &written))?;
    if news.en.is_none() {
        return Err("en is missing".into());
    }
    Ok(news)
}

/// `front.json` as written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Front {
    #[serde(default)]
    news: Vec<Exact>,
    #[serde(default)]
    collections: Vec<Exact>,
}

/// What `folder` has for the store's first page: what is new in FinalTools itself, and the collections of plug-ins that are
/// `listed`. The pictures are written into `out`.
pub fn front(
    folder: &Path,
    out: Option<&Path>,
    listed: &dyn Fn(&str) -> bool,
) -> Result<(Vec<News>, Vec<Collection>), String> {
    let file = folder.join(FRONT_FILE);
    let off = |e: String| format!("{}: {e}", file.display());
    let text = std::fs::read_to_string(&file).map_err(|e| off(e.to_string()))?;
    let front: Front = parse(&text).map_err(off)?;
    for (many, most, what) in [
        (front.news.len(), MAX_OWN, "news"),
        (front.collections.len(), MAX_COLLECTIONS, "collections"),
    ] {
        if many > most {
            return Err(off(format!("{what}: {many}, at most {most}")));
        }
    }
    let pictures = Pictures {
        folder,
        of: OWN,
        out,
    };
    let own = |(n, written): (usize, Exact)| {
        let news = card(written, &pictures, None).map_err(|e| off(format!("news[{n}].{e}")))?;
        if news.kind != Kind::Feature {
            return Err(off(format!(
                "news[{n}].kind: FinalTools itself has only features"
            )));
        }
        Ok(news)
    };
    let news = front
        .news
        .into_iter()
        .enumerate()
        .map(own)
        .collect::<Result<_, _>>()?;
    let together = |(n, written): (usize, Exact)| {
        collection(&written.0, listed).map_err(|e| off(format!("collections[{n}].{e}")))
    };
    let collections = front
        .collections
        .into_iter()
        .enumerate()
        .map(together)
        .collect::<Result<_, _>>()?;
    Ok((news, collections))
}

fn collection(written: &Value, listed: &dyn Fn(&str) -> bool) -> Result<Collection, String> {
    let read: Collection = read(written)?;
    read.check()
        .and_then(|()| read.check_english())
        .map_err(|e| told(e, written))?;
    if read.en.is_none() {
        return Err("en is missing".into());
    }
    match read.plugins.iter().find(|id| !listed(id)) {
        Some(id) => Err(format!("plugins: {id} is not in the list")),
        None => Ok(read),
    }
}

/// `written` as `T`, when `T` says all of it again: a field that is not among them is one it does not know.
fn read<T: DeserializeOwned + Serialize>(written: &Value) -> Result<T, String> {
    let read: T = serde_path_to_error::deserialize(written)
        .map_err(|e| format!("{}: {}", e.path(), e.inner()))?;
    let again = serde_json::to_value(&read).map_err(|e| e.to_string())?;
    match lost(written, &again) {
        None => Ok(read),
        Some(at) => Err(format!("{} is not a field", at.trim_start_matches('.'))),
    }
}

/// The path to the first part of `written` that `again` does not have.
fn lost(written: &Value, again: &Value) -> Option<String> {
    match (written, again) {
        (Value::Object(w), Value::Object(a)) => w.iter().find_map(|(k, w)| {
            a.get(k)
                .map_or(Some(String::new()), |a| lost(w, a))
                .map(|at| format!(".{k}{at}"))
        }),
        (Value::Array(w), Value::Array(a)) if w.len() == a.len() => w
            .iter()
            .zip(a)
            .enumerate()
            .find_map(|(n, (w, a))| lost(w, a).map(|at| format!("[{n}]{at}"))),
        _ => (written != again).then(String::new),
    }
}

/// What rule is broken, and how wide each text there is: what is too long is too long by a count nobody makes by eye.
fn told(Refusal(part): Refusal, written: &Value) -> String {
    fn texts(v: &Value, all: &mut String) {
        match v {
            Value::String(text) => {
                // As `crate::news` counts them.
                let halves: usize = text.chars().map(|c| if c.is_ascii() { 1 } else { 2 }).sum();
                all.push_str(&format!("\n    {} wide: {text}", halves as f64 / 2.0));
            }
            Value::Array(items) => items.iter().for_each(|v| texts(v, all)),
            Value::Object(fields) => fields.values().for_each(|v| texts(v, all)),
            _ => {}
        }
    }
    let field = part.rsplit('.').next().unwrap_or(part);
    let mut all = format!("{field} breaks a rule of the format");
    texts(&written[field], &mut all);
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::path::PathBuf;

    struct Scratch(PathBuf);

    impl Scratch {
        /// A folder with a cover, a picture for a section, and some that are no good for either.
        fn new(name: &str) -> Scratch {
            let dir =
                std::env::temp_dir().join(format!("ft-store-cards-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("out")).unwrap();
            for (name, width, height) in [
                ("cover", 816, 600),
                ("part", 744, 420),
                ("narrow", 815, 600),
                ("low", 816, 599),
                ("tall", 816, 681),
                ("flat", 901, 600),
                ("small", 743, 420),
            ] {
                std::fs::write(dir.join(format!("{name}.png")), drawn(width, height)).unwrap();
            }
            Scratch(dir)
        }

        fn pictures(&self) -> Pictures<'_> {
            Pictures {
                folder: &self.0,
                of: "echo",
                out: None,
            }
        }

        fn card(&self, text: &str) -> Result<News, String> {
            card(parse(text)?, &self.pictures(), Some("0.4.0"))
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn drawn(width: u32, height: u32) -> Vec<u8> {
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Grayscale);
        let mut writer = encoder.write_header().unwrap();
        writer
            .write_image_data(&vec![7; (width * height) as usize])
            .unwrap();
        writer.finish().unwrap();
        out
    }

    #[test]
    fn a_file_is_an_object_and_not_a_list_of_its_fields() {
        let dir = Scratch::new("list");
        let file = dir.0.join(FRONT_FILE);
        std::fs::write(&file, r#"{ "news": [], "collections": [] }"#).unwrap();
        front(&dir.0, None, &|_| true).unwrap();
        std::fs::write(&file, "[[], []]").unwrap();
        let off = front(&dir.0, None, &|_| true).unwrap_err();
        assert!(off.contains("expected an object"), "{off}");
    }

    #[test]
    fn the_example_of_the_skill_can_be_taken_as_it_is() {
        let example = include_str!("../../../.agents/skills/store-news/example.json");
        let told: crate::Told = parse(example).unwrap();
        let dir = Scratch::new("example");
        std::fs::copy(dir.0.join("cover.png"), dir.0.join("news-cover.png")).unwrap();
        for shot in ["consoles.png", "paused.png"] {
            std::fs::copy(dir.0.join("part.png"), dir.0.join(shot)).unwrap();
        }
        card(told.news.unwrap(), &dir.pictures(), Some(&told.version)).unwrap();
    }

    fn feature() -> Value {
        json!({
            "kind": "feature", "since": "0.4.0", "date": "2026-12-28", "title": "拖进来，就认得是哪台", "lead": "不用再自己选",
            "cover": { "file": "cover.png", "background": "#15142B", "ink": "light" },
            "points": ["拖进就能玩", "自动认出", "从头开始"],
            "sections": [{ "title": "拖进来", "text": "把文件拖进窗口。", "shot": "part.png" }, { "title": "从头", "text": "按一下。" }],
            "steps": ["打开", "拖进去"],
            "en": {
                "title": "Drop a game in", "lead": "No more picking", "points": ["Drop", "Find", "Restart"],
                "sections": [{ "title": "Drop", "text": "Drop it." }, { "title": "Restart", "text": "Press." }], "steps": ["Open", "Drop"],
            },
        })
    }

    #[test]
    fn a_card_has_addresses_where_its_file_names_were() {
        let s = Scratch::new("card");
        let out = s.0.join("out");
        let news = card(
            Exact(feature()),
            &Pictures {
                out: Some(&out),
                ..s.pictures()
            },
            Some("0.4.0"),
        )
        .unwrap();
        let name = format!("echo-cover-{}.png", &news.cover.image.sha256[..12]);
        assert_eq!(
            news.cover.image.url,
            format!("{RELEASES}/{INDEX_TAG}/{name}")
        );
        assert_eq!(std::fs::read(out.join(name)).unwrap(), drawn(816, 600));
        assert!(news.sections[0]
            .image
            .as_ref()
            .unwrap()
            .url
            .contains("echo-part-"));
        assert_eq!(news.sections[1].image, None);
        assert_eq!(
            s.card(&feature().to_string()).unwrap(),
            news,
            "looking writes nothing and says the same"
        );
    }

    #[test]
    fn what_finaltools_would_leave_out_is_told_with_its_field() {
        let s = Scratch::new("off");
        for (at, to, why) in [
            ("/title", json!("一二三四五六七八九"), "title breaks a rule"),
            (
                "/title",
                json!("一二三四五六七八九"),
                "9 wide: 一二三四五六七八九",
            ),
            ("/title", json!(null), "title: invalid type: null"),
            ("/since", json!("0.4.1"), "since"),
            ("/points", json!([]), "points: empty"),
            ("/points/1", json!(3), "points[1]: invalid type"),
            ("/en", json!(null), "en"),
            ("/en/steps/0", json!("x".repeat(121)), "60.5 wide"),
            (
                "/en/sections/0/more",
                json!("x"),
                "en.sections[0].more is not a field",
            ),
            ("/before", json!(""), "before: empty"),
            ("/before", json!("以前"), "before breaks a rule"),
            ("/price", json!("x"), "price is not a field"),
            (
                "/cover/url",
                json!("https://a.example/a.png"),
                "cover.url is not a field",
            ),
            ("/cover/alt", json!("x"), "cover.alt is not a field"),
            ("/cover/file", json!("gone.png"), "cover.file: gone.png"),
            (
                "/cover/file",
                json!("../cover.png"),
                "is not the name of a .png",
            ),
            ("/cover/file", json!(1), "cover.file is not the name"),
            ("/cover/file", json!("narrow.png"), "815 by 600"),
            ("/cover/file", json!("low.png"), "816 by 599"),
            ("/cover/file", json!("tall.png"), "816 by 681"),
            ("/cover/file", json!("flat.png"), "901 by 600"),
            (
                "/sections/0/shot",
                json!("small.png"),
                "sections[0].shot: small.png is 743",
            ),
            (
                "/sections/0/shot",
                json!(null),
                "sections[0].shot is not the name",
            ),
            (
                "/sections/1/image",
                json!({}),
                "sections[1].image is not a field",
            ),
            (
                "/sections/1/alt",
                json!("x"),
                "sections[1].alt is not a field",
            ),
        ] {
            let mut v = feature();
            let (holder, field) = at.rsplit_once('/').unwrap();
            match v.pointer_mut(holder).unwrap() {
                Value::Array(items) => items[field.parse::<usize>().unwrap()] = to,
                fields => fields[field] = to,
            }
            let e = s.card(&v.to_string()).unwrap_err();
            assert!(e.contains(why), "{at}: {e}");
        }
        for (at, why) in [
            ("en", "en is missing"),
            ("lead", "missing field `lead`"),
            ("cover", "missing field `cover`"),
        ] {
            let mut v = feature();
            v.as_object_mut().unwrap().remove(at);
            let e = s.card(&v.to_string()).unwrap_err();
            assert!(e.contains(why), "{at}: {e}");
        }
        let text = feature().to_string();
        for twice in [r#""lead":"不用再自己选""#, r#""title":"Drop""#] {
            let twice = text.replacen(twice, &format!("{twice},{twice}"), 1);
            let e = s.card(&twice).unwrap_err();
            assert!(twice != text && e.contains("is said twice"), "{e}");
        }
    }

    #[test]
    fn the_front_has_features_and_collections_of_what_is_listed() {
        let s = Scratch::new("front");
        let together = json!({ "title": "打一句话", "lead": "马上有答案", "background": "#FFD60A", "ink": "dark", "plugins": ["a", "b"], "en": { "title": "Just type", "lead": "Answers at once" } });
        let made = |v: &Value| {
            std::fs::write(s.0.join(FRONT_FILE), v.to_string()).unwrap();
            front(&s.0, Some(&s.0.join("out")), &|id| id.len() == 1)
        };
        // Higher than any version listed: it is FinalTools' own.
        let mut own = feature();
        own["since"] = json!("9.0.0");
        let (news, collections) =
            made(&json!({ "news": [own], "collections": [together] })).unwrap();
        assert!(news[0].cover.image.url.contains("/finaltools-cover-"));
        assert_eq!(collections[0].plugins, ["a", "b"]);
        assert_eq!(made(&json!({})).unwrap(), (vec![], vec![]));
        let with = |field: &str, to: Value| {
            let mut c = together.clone();
            c[field] = to;
            json!({ "collections": [c] })
        };
        let mut new = feature();
        for field in ["points", "sections", "steps"] {
            new.as_object_mut().unwrap().remove(field);
            new["en"].as_object_mut().unwrap().remove(field);
        }
        new["kind"] = json!("new");
        let mut alone = with("title", json!("一"));
        alone["collections"][0]
            .as_object_mut()
            .unwrap()
            .remove("en");
        for (v, why) in [
            (json!({ "news": [new] }), "news[0].kind"),
            (
                json!({ "news": vec![own.clone(); 6] }),
                "news: 6, at most 5",
            ),
            (
                json!({ "collections": vec![together.clone(); 5] }),
                "collections: 5, at most 4",
            ),
            (json!({ "new": [] }), "unknown field `new`"),
            (json!({ "news": null }), "news: invalid type"),
            (
                with("plugins", json!(["a", "gone"])),
                "collections[0].plugins: gone is not in the list",
            ),
            (with("plugins", json!(["a", "a"])), "plugins breaks a rule"),
            (with("ink", json!("light")), "background breaks a rule"),
            (with("more", json!(1)), "collections[0].more is not a field"),
            (
                with("en", json!({ "title": "x" })),
                "en: missing field `lead`",
            ),
            (alone, "collections[0].en is missing"),
        ] {
            let e = made(&v).unwrap_err();
            assert!(e.contains(why) && e.contains(FRONT_FILE), "{why}: {e}");
        }
    }
}
