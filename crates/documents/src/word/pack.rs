//! The zip a Word file is. Parts that are not changed are copied as they are, still compressed.

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};
use std::rc::Rc;

use lang::{Spoken, Text};
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

use super::xml::{self, El, Node};

/// What all parts may unpack to. A file that is made to fill the memory would.
const LARGEST: u64 = 512 << 20;

const RELS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const TYPES: &str = "[Content_Types].xml";

/// Parts that are not as they are in the file, or not there yet.
pub type Parts = BTreeMap<String, Rc<[u8]>>;

pub struct Pack {
    bytes: Rc<[u8]>,
    /// The part with the document, which nearly always is `word/document.xml`.
    pub main: String,
    /// Somebody signed it: any change makes that void.
    pub signed: bool,
}

type Archive<'a> = ZipArchive<Cursor<&'a [u8]>>;

fn archive(bytes: &[u8]) -> Option<Archive<'_>> {
    ZipArchive::new(Cursor::new(bytes)).ok()
}

fn read_part(zip: &mut Archive<'_>, name: &str) -> Option<Vec<u8>> {
    let part = zip.by_name(name).ok()?;
    let mut out = Vec::new();
    // The size it says it has may be a lie.
    let size = part.size();
    part.take(size + 1).read_to_end(&mut out).ok()?;
    (out.len() as u64 == size).then_some(out)
}

/// Where the relations of a part are.
fn rels_of(part: &str) -> String {
    let (folder, name) = part.rsplit_once('/').unwrap_or(("", part));
    let slash = if folder.is_empty() { "" } else { "/" };
    format!("{folder}{slash}_rels/{name}.rels")
}

/// A target as the name of a part.
fn resolve(from: &str, target: &str) -> String {
    if let Some(whole) = target.strip_prefix('/') {
        return whole.into();
    }
    let mut path: Vec<&str> = from.split('/').collect();
    path.pop();
    for step in target.split('/') {
        match step {
            ".." => {
                path.pop();
            }
            "." => {}
            step => path.push(step),
        }
    }
    path.join("/")
}

impl Pack {
    pub fn open(bytes: Rc<[u8]>) -> Result<Pack, Spoken> {
        if bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
            return Err(
                Text::new(
                    "是旧的 .doc 格式，或者设了密码。请先在 Word 或 WPS 里另存成没有密码的 .docx",
                    "This is an old .doc file, or it has a password. Save it in Word or WPS as a .docx without a password first"
                )
                    .into(),
            );
        }
        let broken = || {
            Spoken::from(Text::new(
                "不是完整的 Word 文件",
                "This isn’t a complete Word document",
            ))
        };
        let mut zip = archive(&bytes).ok_or_else(broken)?;
        let mut whole = 0u64;
        let mut signed = false;
        for i in 0..zip.len() {
            let part = zip.by_index_raw(i).map_err(|_| broken())?;
            whole = whole.saturating_add(part.size());
            signed |= part.name().is_ok_and(|n| n.starts_with("_xmlsignatures/"));
        }
        if whole > LARGEST {
            return Err(Text::new("里面的内容太大了", "What’s inside is too large").into());
        }
        drop(zip);
        let mut pack = Pack {
            bytes,
            main: String::new(),
            signed,
        };
        let rels = pack.text("_rels/.rels").ok_or_else(broken)?;
        let rels = xml::root(&rels).ok_or_else(broken)?;
        let main = rels.els().find(|e| {
            let kind = e.attr("Type").unwrap_or_default();
            kind.ends_with("/officeDocument")
        });
        let main = main.and_then(|e| e.attr("Target")).ok_or_else(broken)?;
        pack.main = resolve("", &main);
        // The signatures may have another name.
        pack.signed |= rels.els().any(|e| {
            let kind = e.attr("Type").unwrap_or_default();
            kind.ends_with("/digital-signature/origin")
        });
        Ok(pack)
    }

    fn part(&self, name: &str) -> Option<Vec<u8>> {
        read_part(&mut archive(&self.bytes)?, name)
    }

    fn text(&self, name: &str) -> Option<String> {
        decode(self.part(name)?)
    }

    pub fn has(&self, name: &str) -> bool {
        archive(&self.bytes).is_some_and(|z| z.index_for_name(name).is_some())
    }

    /// A new file with these parts instead of its own.
    pub fn write(&self, parts: &Parts) -> Option<Vec<u8>> {
        let mut old = archive(&self.bytes)?;
        let mut out = ZipWriter::new(Cursor::new(Vec::with_capacity(self.bytes.len() + 4096)));
        let options = SimpleFileOptions::default();
        for i in 0..old.len() {
            let part = old.by_index_raw(i).ok()?;
            let name = part.name().ok()?.into_owned();
            match parts.get(&name) {
                Some(new) => {
                    drop(part);
                    out.start_file(name, options).ok()?;
                    out.write_all(new).ok()?;
                }
                None => out.raw_copy_file(part).ok()?,
            }
        }
        for (name, new) in parts {
            if old.index_for_name(name).is_none() {
                out.start_file(name.as_str(), options).ok()?;
                out.write_all(new).ok()?;
            }
        }
        Some(out.finish().ok()?.into_inner())
    }
}

/// The text of a part, which says it is in UTF-8: that is how it is written when it is changed.
fn decode(bytes: Vec<u8>) -> Option<String> {
    let mut text = unicode(bytes)?;
    let value = declared(&text);
    if let Some(value) = value.filter(|v| !text[v.clone()].eq_ignore_ascii_case("utf-8")) {
        text.replace_range(value, "UTF-8");
    }
    Some(text)
}

/// Where the declaration at the beginning of a part says its encoding.
fn declared(text: &str) -> Option<std::ops::Range<usize>> {
    let blank = |c: char| c.is_ascii_whitespace();
    // Not `<?xml-stylesheet`.
    let inner = text
        .strip_prefix("<?xml")
        .filter(|r| r.starts_with(blank))?;
    let mut rest = inner[..inner.find("?>")?].trim_start();
    while !rest.is_empty() {
        let (name, value) = rest.split_once('=')?;
        let value = value.trim_start();
        let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        let (value, more) = value[1..].split_once(quote)?;
        if name.trim() == "encoding" {
            let at = value.as_ptr() as usize - text.as_ptr() as usize;
            return Some(at..at + value.len());
        }
        rest = more.trim_start();
    }
    None
}

fn unicode(bytes: Vec<u8>) -> Option<String> {
    if bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]) {
        let (text, _, bad) = encoding_rs::UTF_16LE.decode(&bytes);
        return (!bad).then(|| text.into_owned());
    }
    let text = String::from_utf8(bytes).ok()?;
    Some(
        text.strip_prefix('\u{FEFF}')
            .map(Into::into)
            .unwrap_or(text),
    )
}

/// The parts as they are now, with what was changed.
pub struct Now<'a> {
    pub pack: &'a Pack,
    pub parts: &'a mut Parts,
}

/// Reads parts: the changed one if there is one.
pub fn bytes(pack: &Pack, parts: &Parts, name: &str) -> Option<Rc<[u8]>> {
    match parts.get(name) {
        Some(new) => Some(new.clone()),
        None => pack.part(name).map(Into::into),
    }
}

/// Pictures for one export. Only the first picture needs to read the relations,
/// and only the first unchanged picture needs the zip directory.
pub fn media_reader<'a>(
    pack: &'a Pack,
    parts: &'a Parts,
) -> impl FnMut(&str) -> Option<Vec<u8>> + 'a {
    let mut targets = None;
    let mut zip = None;
    move |rel| {
        let targets = targets.get_or_insert_with(|| Targets::new(pack, parts));
        let name = targets.inside(rel)?;
        if let Some(bytes) = parts.get(&name) {
            return Some(bytes.to_vec());
        }
        let zip = zip.get_or_insert_with(|| archive(&pack.bytes)).as_mut()?;
        let mut bytes = read_part(zip, &name)?;
        // The export holds all the pictures at once.
        bytes.shrink_to_fit();
        Some(bytes)
    }
}

pub fn text(pack: &Pack, parts: &Parts, name: &str) -> Option<String> {
    decode(bytes(pack, parts, name)?.to_vec())
}

fn relations(pack: &Pack, parts: &Parts) -> Option<El> {
    xml::root(&text(pack, parts, &rels_of(&pack.main))?)
}

fn destination(main: &str, e: &El) -> Option<String> {
    let target = e.attr("Target")?;
    if e.attr("TargetMode").as_deref() == Some("External") {
        return Some(target);
    }
    Some(resolve(main, &target))
}

fn find_target(main: &str, rels: &El, rel: &str) -> Option<String> {
    let e = rels.els().find(|e| e.attr("Id").as_deref() == Some(rel))?;
    destination(main, e)
}

/// The part a relation of the document leads to. An address outside is none, whatever its name.
pub fn inside(pack: &Pack, parts: &Parts, rel: &str) -> Option<String> {
    let rels = relations(pack, parts)?;
    let e = rels.els().find(|e| e.attr("Id").as_deref() == Some(rel))?;
    part_of(&pack.main, e)
}

fn part_of(main: &str, e: &El) -> Option<String> {
    let is_outside = e.attr("TargetMode").as_deref() == Some("External");
    destination(main, e).filter(|_| !is_outside)
}

/// Where a relation of the document leads: the name of a part, or an address outside.
pub fn target(pack: &Pack, parts: &Parts, rel: &str) -> Option<String> {
    find_target(&pack.main, &relations(pack, parts)?, rel)
}

/// The same lookup for many links in one reading of the document.
pub struct Targets<'a> {
    main: &'a str,
    rels: El,
    first: std::cell::OnceCell<(String, Option<String>)>,
    by_id: std::cell::OnceCell<std::collections::HashMap<String, usize>>,
}

impl<'a> Targets<'a> {
    pub fn new(pack: &'a Pack, parts: &Parts) -> Self {
        Self {
            main: &pack.main,
            rels: relations(pack, parts).unwrap_or_default(),
            first: Default::default(),
            by_id: Default::default(),
        }
    }

    pub fn get(&self, rel: &str) -> Option<String> {
        // Even one link can span many runs in a document with thousands of relations.
        let (first, target) = self
            .first
            .get_or_init(|| (rel.into(), find_target(self.main, &self.rels, rel)));
        if first == rel {
            return target.clone();
        }
        destination(self.main, self.find(rel)?)
    }

    /// As [`inside`].
    pub fn inside(&self, rel: &str) -> Option<String> {
        part_of(self.main, self.find(rel)?)
    }

    fn find(&self, rel: &str) -> Option<&El> {
        let by_id = self.by_id.get_or_init(|| {
            let mut by_id = std::collections::HashMap::new();
            for (i, child) in self.rels.kids.iter().enumerate() {
                let Node::El(e) = child else { continue };
                if let Some(id) = e.attr("Id") {
                    // As in find_target, the first match wins even if it has no Target.
                    by_id.entry(id).or_insert(i);
                }
            }
            by_id
        });
        match &self.rels.kids[*by_id.get(rel)?] {
            Node::El(e) => Some(e),
            _ => None,
        }
    }
}

/// The part a relation of a kind leads to, such as `styles`.
pub fn kind(pack: &Pack, parts: &Parts, kind: &str) -> Option<String> {
    let rels = xml::root(&text(pack, parts, &rels_of(&pack.main))?)?;
    let end = format!("/{kind}");
    let mut all = rels.els();
    let e = all.find(|e| e.attr("Type").is_some_and(|t| t.ends_with(&end)))?;
    Some(resolve(&pack.main, &e.attr("Target")?))
}

impl Now<'_> {
    fn absent(&self, name: &str) -> Option<bool> {
        Some(
            !self.parts.contains_key(name)
                && archive(&self.pack.bytes)?.index_for_name(name).is_none(),
        )
    }

    pub fn text(&self, name: &str) -> Option<String> {
        text(self.pack, self.parts, name)
    }

    /// Changes the root element of a part. `new` is the part when there is none.
    pub fn edit(&mut self, name: &str, new: &str, change: impl FnOnce(&mut El)) -> Option<()> {
        let text = match self.text(name) {
            Some(text) => text,
            None if self.absent(name)? => new.into(),
            None => return None,
        };
        let at = xml::begin(&text)?;
        let mut root = xml::root(&text)?;
        change(&mut root);
        let mut out = text[..at].to_owned();
        root.write(&mut out);
        self.parts.insert(name.into(), out.into_bytes().into());
        Some(())
    }

    /// Adds a relation of the document, and gives its name.
    pub fn relate(&mut self, kind: &str, target: &str, outside: bool) -> Option<String> {
        let new = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"/>";
        let kind = format!("{RELS}/{kind}");
        let mut id = String::new();
        self.edit(&rels_of(&self.pack.main), new, |root| {
            let same = |e: &&El| {
                e.attr("Type").as_deref() == Some(&kind)
                    && e.attr("Target").as_deref() == Some(target)
                    && (e.attr("TargetMode").as_deref() == Some("External")) == outside
            };
            if let Some(old) = root.els().find(same).and_then(|e| e.attr("Id")) {
                id = old;
                return;
            }
            let ids: Vec<_> = root.els().filter_map(|e| e.attr("Id")).collect();
            let mut n = ids.len() + 1;
            while ids.contains(&format!("rId{n}")) {
                n += 1;
            }
            id = format!("rId{n}");
            root.kids
                .push(Node::El(relation(&id, &kind, target, outside)));
        })?;
        Some(id)
    }

    /// Says what a new part is.
    fn declare(&mut self, name: &str, mime: &str) -> Option<()> {
        self.edit(TYPES, "", |root| {
            let part = format!("/{name}");
            let has = root.els().any(|e| {
                e.attr("PartName")
                    .is_some_and(|p| p.eq_ignore_ascii_case(&part))
            });
            if !has {
                let e = El::new("Override")
                    .with("PartName", &part)
                    .with("ContentType", mime);
                root.kids.push(Node::El(e));
            }
        })
    }

    /// The part of a kind, made when there is none.
    pub fn need(&mut self, name: &str, mime: &str, new: &str) -> Option<String> {
        if let Some(there) = kind(self.pack, self.parts, name) {
            return Some(there);
        }
        let part = resolve(&self.pack.main, &format!("{name}.xml"));
        if !self.absent(&part)? {
            return None;
        }
        self.parts.insert(part.clone(), new.as_bytes().into());
        self.declare(&part, mime)?;
        self.relate(name, &format!("{name}.xml"), false)?;
        Some(part)
    }

    /// Puts a picture into the file, and gives the relation that leads to it.
    pub fn picture(&mut self, bytes: &[u8], end: &str) -> Option<String> {
        let name = self.picture_part(bytes, end)?;
        self.relate("image", &name, false)
    }

    fn picture_part(&mut self, bytes: &[u8], end: &str) -> Option<String> {
        let mime = match end {
            "png" => "image/png",
            "jpeg" => "image/jpeg",
            "gif" => "image/gif",
            "bmp" => "image/bmp",
            _ => return None,
        };
        // Only read the ZIP directory if a candidate isn't among the unsaved parts.
        let zip = std::cell::LazyCell::new(|| archive(&self.pack.bytes));
        let mut n = 1;
        let name = loop {
            let name = format!("media/image{n}.{end}");
            let part = resolve(&self.pack.main, &name);
            match self.parts.get(&part) {
                Some(there) if **there == *bytes => break name,
                Some(_) => {}
                None if zip
                    .as_ref()
                    .is_some_and(|z| z.index_for_name(&part).is_some()) => {}
                None => {
                    self.parts.insert(part, bytes.into());
                    break name;
                }
            }
            n += 1;
        };
        drop(zip);
        self.edit(TYPES, "", |root| {
            let has = root.els().any(|e| {
                e.attr("Extension")
                    .is_some_and(|x| x.eq_ignore_ascii_case(end))
            });
            if !has {
                let e = El::new("Default")
                    .with("Extension", end)
                    .with("ContentType", mime);
                // These come first.
                root.kids.insert(0, Node::El(e));
            }
        })?;
        Some(name)
    }
}

fn relation(id: &str, kind: &str, target: &str, outside: bool) -> El {
    let mut rel = El::new("Relationship")
        .with("Id", id)
        .with("Type", kind)
        .with("Target", target);
    if outside {
        rel.set("TargetMode", "External");
    }
    rel
}

/// Only for a new document. Links and pictures share the numbers after styles (rId1).
#[derive(Default)]
pub struct NewRelations {
    /// By whether it is outside, and where it leads.
    ids: BTreeMap<(bool, String), String>,
    entries: Vec<Node>,
}

impl NewRelations {
    pub fn hyperlink(&mut self, href: &str) -> String {
        self.add("hyperlink", href, true)
    }

    pub fn picture(&mut self, now: &mut Now, bytes: &[u8], end: &str) -> Option<String> {
        let name = now.picture_part(bytes, end)?;
        Some(self.add("image", &name, false))
    }

    fn add(&mut self, kind: &str, target: &str, outside: bool) -> String {
        if let Some(id) = self.ids.get(&(outside, target.to_owned())) {
            return id.clone();
        }
        let id = format!("rId{}", self.entries.len() + 2);
        let rel = relation(&id, &format!("{RELS}/{kind}"), target, outside);
        // As in Now::relate, match the target as it was written (XML drops some characters).
        self.ids
            .entry((outside, rel.attr("Target").unwrap()))
            .or_insert_with(|| id.clone());
        self.entries.push(Node::El(rel));
        id
    }

    pub fn write(self, now: &mut Now) -> Option<()> {
        if self.entries.is_empty() {
            return Some(());
        }
        now.edit(&rels_of(&now.pack.main), "", |root| {
            root.kids.extend(self.entries)
        })
    }
}

/// An empty document, set as Word sets one in Chinese.
pub fn new() -> Vec<u8> {
    let parts = [
        (TYPES, include_str!("new/types.xml")),
        ("_rels/.rels", include_str!("new/rels.xml")),
        ("word/document.xml", include_str!("new/document.xml")),
        (
            "word/_rels/document.xml.rels",
            include_str!("new/document.rels.xml"),
        ),
        ("word/styles.xml", include_str!("new/styles.xml")),
    ];
    let mut out = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, text) in parts {
        // Into memory, which does not fail.
        let _ = out.start_file(name, SimpleFileOptions::default());
        let _ = out.write_all(text.as_bytes());
    }
    out.finish().map(Cursor::into_inner).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_that_is_changed_says_it_is_utf_8() {
        let text = "<?xml version=\"1.0\" encoding='UTF-16'?><a b=\"中\"/>";
        let wide = [0xFEFF]
            .into_iter()
            .chain(text.encode_utf16())
            .flat_map(u16::to_le_bytes);
        assert_eq!(
            decode(wide.collect()).unwrap(),
            "<?xml version=\"1.0\" encoding='UTF-8'?><a b=\"中\"/>"
        );
        assert_eq!(decode(b"<a/>".into()).unwrap(), "<a/>");
    }

    #[test]
    fn pictures_fill_gaps_and_reuse_only_unsaved_matches() {
        let pack = Pack::open(new().into()).unwrap();
        let saved = Parts::from([
            ("word/media/image1.png".into(), b"same".as_slice().into()),
            ("word/media/image3.png".into(), b"third".as_slice().into()),
        ]);
        let pack = Pack::open(pack.write(&saved).unwrap().into()).unwrap();
        let mut parts = Parts::new();
        let mut now = Now {
            pack: &pack,
            parts: &mut parts,
        };
        let same = now.picture(b"same", "png").unwrap();
        assert_eq!(now.picture(b"same", "png").unwrap(), same);
        let other = now.picture(b"other", "png").unwrap();
        let written = Pack::open(pack.write(&parts).unwrap().into()).unwrap();
        let empty = Parts::new();
        for (id, name, data) in [
            (same, "word/media/image2.png", b"same".as_slice()),
            (other, "word/media/image4.png", b"other".as_slice()),
        ] {
            assert_eq!(target(&written, &empty, &id).as_deref(), Some(name));
            assert_eq!(written.part(name).unwrap(), data);
        }
        for (name, data) in saved {
            assert_eq!(written.part(&name).unwrap(), &*data);
        }
        let types = written.text(TYPES).unwrap();
        assert_eq!(types.matches("Extension=\"png\"").count(), 1);
        assert!(types.contains("ContentType=\"image/png\""));
    }

    #[test]
    fn picture_types_are_checked_before_adding_a_part() {
        let pack = Pack::open(new().into()).unwrap();
        let mut parts = Parts::new();
        let mut now = Now {
            pack: &pack,
            parts: &mut parts,
        };
        assert!(now.picture(b"unknown", "xyz").is_none());
        assert!(now.parts.is_empty());
        for end in ["png", "jpeg", "gif", "bmp"] {
            let name = now.picture_part(b"first", end).unwrap();
            assert_eq!(name, format!("media/image1.{end}"));
            let types = now.text(TYPES).unwrap();
            assert!(types.contains(&format!("ContentType=\"image/{end}\"")));
        }
    }

    #[test]
    fn only_a_second_distinct_link_needs_an_index() {
        let pack = Pack::open(new().into()).unwrap();
        let mut parts = Parts::new();
        let rels = r#"<Relationships>
            <Relationship Id="a"/>
            <Relationship Id="a" Target="ignored"/>
            <Relationship Id="b" Target="first"/>
            <Relationship Id="b" Target="ignored"/>
        </Relationships>"#;
        parts.insert(rels_of(&pack.main), rels.as_bytes().into());
        for (first, second) in [("a", "b"), ("b", "a"), ("missing", "b")] {
            let targets = Targets::new(&pack, &parts);
            let expected = target(&pack, &parts, first);
            assert_eq!(targets.get(first), expected);
            assert_eq!(targets.get(first), expected);
            assert!(targets.by_id.get().is_none());
            assert_eq!(targets.get(second), target(&pack, &parts, second));
            assert!(targets.by_id.get().is_some());
            assert_eq!(targets.get(first), expected);
        }
    }

    #[test]
    fn pictures_use_the_current_parts_and_keep_reading_after_a_bad_entry() {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        let stored =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        for (name, data) in [
            ("_rels/.rels", include_str!("new/rels.xml")),
            ("word/bad", "corrupt me"),
            ("word/good", "original"),
            ("word/changed", "old"),
        ] {
            zip.start_file(name, stored).unwrap();
            zip.write_all(data.as_bytes()).unwrap();
        }
        let mut bytes = zip.finish().unwrap().into_inner();
        let at = bytes.windows(10).position(|w| w == b"corrupt me").unwrap();
        bytes[at] ^= 1; // Wrong CRC, intact directory.
        let pack = Pack::open(bytes.into()).unwrap();
        let rels = r#"<Relationships>
            <Relationship Id="bad" Target="bad"/>
            <Relationship Id="missing" Target="missing"/>
            <Relationship Id="outside" Target="good" TargetMode="External"/>
            <Relationship Id="empty"/>
            <Relationship Id="empty" Target="good"/>
            <Relationship Id="good" Target="./good"/>
            <Relationship Id="good" Target="changed"/>
            <Relationship Id="changed" Target="changed"/>
        </Relationships>"#;
        let mut parts = Parts::new();
        parts.insert(rels_of(&pack.main), rels.as_bytes().into());
        parts.insert("word/changed".into(), b"new".as_slice().into());
        {
            let mut read = media_reader(&pack, &parts);
            assert_eq!(read("bad"), None);
            assert_eq!(read("good").unwrap(), b"original");
            for id in ["missing", "outside", "empty", "unknown", "bad"] {
                assert_eq!(read(id), None);
            }
            assert_eq!(read("changed").unwrap(), b"new");
            assert_eq!(read("good").unwrap(), b"original");
        }
        parts.insert(rels_of(&pack.main), b"\x80".as_slice().into());
        assert_eq!(media_reader(&pack, &parts)("good"), None);
    }

    #[test]
    fn a_link_to_the_name_of_a_picture_is_another_relation() {
        for link_first in [true, false] {
            let pack = Pack::open(new().into()).unwrap();
            let mut parts = Parts::new();
            let mut now = Now {
                pack: &pack,
                parts: &mut parts,
            };
            let mut relations = NewRelations::default();
            let before = link_first.then(|| relations.hyperlink("media/image1.png"));
            let picture = relations.picture(&mut now, b"png", "png").unwrap();
            let link = before.unwrap_or_else(|| relations.hyperlink("media/image1.png"));
            assert_ne!(link, picture);
            relations.write(&mut now).unwrap();
            assert_eq!(inside(&pack, &parts, &link), None);
            let part = inside(&pack, &parts, &picture);
            assert_eq!(part.as_deref(), Some("word/media/image1.png"));
        }
    }

    #[test]
    fn an_address_outside_is_no_part_of_the_same_name() {
        let pack = Pack::open(new().into()).unwrap();
        let mut parts = Parts::new();
        let rels = r#"<Relationships><Relationship Id="a" Target="word/media/image1.png" TargetMode="External"/></Relationships>"#;
        parts.insert(rels_of(&pack.main), rels.as_bytes().into());
        parts.insert("word/media/image1.png".into(), b"png".as_slice().into());
        assert_eq!(media_reader(&pack, &parts)("a"), None);
    }

    #[test]
    fn only_absent_relationships_are_initialized() {
        let bytes = new();
        let mut original = archive(&bytes).unwrap();
        let name = "word/_rels/document.xml.rels";
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        for i in 0..original.len() {
            let part = original.by_index_raw(i).unwrap();
            if part.name().unwrap() != name {
                zip.raw_copy_file(part).unwrap();
            }
        }
        let pack = Pack::open(zip.finish().unwrap().into_inner().into()).unwrap();
        let mut parts = Parts::new();
        let mut now = Now {
            pack: &pack,
            parts: &mut parts,
        };
        let id = now
            .relate("hyperlink", "https://example.com", true)
            .unwrap();
        assert_eq!(
            target(&pack, now.parts, &id).as_deref(),
            Some("https://example.com")
        );
        now.parts.insert(name.into(), (&b"\x80"[..]).into());
        assert!(now
            .relate("hyperlink", "https://example.com", true)
            .is_none());
        assert_eq!(&*now.parts[name], b"\x80");
    }

    #[test]
    fn a_relation_to_a_file_outside_is_not_one_to_a_part() {
        let pack = Pack::open(new().into()).unwrap();
        let mut parts = Parts::new();
        let mut now = Now {
            pack: &pack,
            parts: &mut parts,
        };
        let out = now.relate("image", "media/image1.png", true).unwrap();
        let own = now.relate("image", "media/image1.png", false).unwrap();
        assert_ne!(out, own);
        assert_eq!(now.relate("image", "media/image1.png", true).unwrap(), out);
    }
}
