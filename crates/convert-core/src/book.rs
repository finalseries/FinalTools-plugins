//! PDFs that are made here: of pictures, of the pages of others, or of both.
//!
//! A picture is a page of its own, without any margin. A JPEG goes in as it is, so it loses nothing. Of a PDF everything goes
//! along that a page shows or leads to: links, notes, fields that can be filled in, layers, bookmarks. What belongs to a whole
//! document and says nothing of two together does not: its scripts, attached files, the order it is read aloud in. A signature
//! stays to be seen but signs nothing any more, as it was for another file.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::Path;

use lopdf::{dictionary, text_string, Dictionary, Document, Object, ObjectId, Stream};

use crate::picture::{Jpeg, Picture};
use crate::{bytes, Failed, Result};

/// Dots of a picture for an inch, and what a PDF counts in.
const SIZE: f64 = 72.0 / 96.0;
/// A picture is no longer than a sheet of A4.
const LONGEST: f64 = 842.0;
/// Nothing sensible is deeper, and a file may lead in circles.
const DEEPEST: usize = 64;

impl From<lopdf::Error> for Failed {
    fn from(error: lopdf::Error) -> Failed {
        match error {
            lopdf::Error::IO(e) => Failed::File(e),
            _ => Failed::Damaged,
        }
    }
}

/// One to take pages from.
pub struct Source {
    doc: Document,
    pages: Vec<ObjectId>,
    /// Where the names lead that links have.
    names: HashMap<Vec<u8>, Object>,
}

impl Source {
    pub fn read(path: &Path) -> Result<Source> {
        let doc = Document::load_mem(&bytes(path)?)?;
        if doc.trailer.has(b"Encrypt") && !doc.was_encrypted() {
            return Err(Failed::Locked);
        }
        let pages: Vec<_> = doc.page_iter().collect();
        if pages.is_empty() {
            return Err(Failed::Damaged);
        }
        let mut names = HashMap::new();
        if let Ok(root) = doc.catalog() {
            if let Some(old) = dict(&doc, root.get(b"Dests").ok()) {
                names.extend(old.iter().map(|(name, to)| (name.clone(), to.clone())));
            }
            let tree = dict(&doc, root.get(b"Names").ok()).and_then(|n| n.get(b"Dests").ok());
            named(&doc, tree, &mut names, &mut HashSet::new(), 0);
        }
        Ok(Source { doc, pages, names })
    }

    pub fn count(&self) -> usize {
        self.pages.len()
    }

    /// As it is written out: a page and what of it is to be seen.
    fn place(&self, to: &Object) -> Option<Object> {
        let mut to = follow(&self.doc, to)?;
        if let Object::Name(name) | Object::String(name, _) = to {
            to = follow(&self.doc, self.names.get(name)?)?;
        }
        if let Object::Dictionary(d) = to {
            to = follow(&self.doc, d.get(b"D").ok()?)?;
        }
        matches!(to, Object::Array(_)).then(|| to.clone())
    }
}

fn follow<'a>(doc: &'a Document, object: &'a Object) -> Option<&'a Object> {
    doc.dereference(object).ok().map(|(_, o)| o)
}

fn dict<'a>(doc: &'a Document, object: Option<&'a Object>) -> Option<&'a Dictionary> {
    follow(doc, object?)?.as_dict().ok()
}

fn list<'a>(doc: &'a Document, object: Option<&'a Object>) -> &'a [Object] {
    let list = object.and_then(|o| follow(doc, o));
    list.and_then(|l| l.as_array().ok())
        .map_or(&[], |l| l.as_slice())
}

fn named(
    doc: &Document,
    tree: Option<&Object>,
    names: &mut HashMap<Vec<u8>, Object>,
    seen: &mut HashSet<ObjectId>,
    depth: usize,
) {
    if let Some(Object::Reference(id)) = tree {
        if !seen.insert(*id) {
            return;
        }
    }
    let Some(tree) = dict(doc, tree).filter(|_| depth < DEEPEST) else {
        return;
    };
    for two in list(doc, tree.get(b"Names").ok()).as_chunks::<2>().0 {
        if let Some(Object::String(name, _)) = follow(doc, &two[0]) {
            names.insert(name.clone(), two[1].clone());
        }
    }
    for kid in list(doc, tree.get(b"Kids").ok()) {
        named(doc, Some(kid), names, seen, depth + 1);
    }
}

/// A bookmark, all of it as it is written but its place among the others.
struct Mark {
    says: Dictionary,
    below: Vec<Mark>,
}

pub struct Book {
    doc: Document,
    /// Of all pages.
    root: ObjectId,
    pages: Vec<ObjectId>,
    marks: Vec<Mark>,
    /// Fields that can be filled in, and what all of them share.
    fields: Vec<Object>,
    field_names: HashSet<String>,
    form: Dictionary,
    layers: Layers,
    files: usize,
}

#[derive(Default)]
struct Layers {
    all: Vec<Object>,
    order: Vec<Object>,
    off: Vec<Object>,
    apply: Vec<Object>,
    one_of: Vec<Object>,
}

impl Book {
    pub fn new() -> Book {
        let mut doc = Document::new();
        doc.version = "1.7".into();
        let root = doc.new_object_id();
        Book {
            doc,
            root,
            pages: Vec::new(),
            marks: Vec::new(),
            fields: Vec::new(),
            field_names: HashSet::new(),
            form: Dictionary::new(),
            layers: Layers::default(),
            files: 0,
        }
    }

    /// The next page is the first of this file.
    pub fn mark(&mut self, path: &Path) {
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        // The number of the page, until it is there.
        let place = Object::Integer(self.pages.len() as i64);
        self.marks.push(Mark {
            says: dictionary! { "Title" => text_string(&name), "Dest" => vec![place, "Fit".into()] },
            below: Vec::new(),
        });
    }

    pub fn picture(&mut self, picture: &Picture) -> Result<()> {
        let (width, height) = (f64::from(picture.size.0), f64::from(picture.size.1));
        let scale = SIZE.min(LONGEST / width.max(height));
        let (w, h) = (width * scale, height * scale);
        let (image, turn) = match picture.as_it_is() {
            Some((head, bytes, turn)) => (self.jpeg(head, bytes, picture), turn),
            // A photo without losses is many times as large, and what it lost it lost before.
            None if picture.is_lossy && !picture.clear => {
                let bytes = picture.held(true, false)?;
                let head = Jpeg::of(&bytes).ok_or(Failed::Damaged)?;
                (self.jpeg(head, bytes, picture), 1)
            }
            None => {
                let parts = if picture.gray { 1 } else { 3 };
                let mut image = lifted(&picture.held(false, false)?, picture.size, parts)?;
                image.dict.set("ColorSpace", self.space(picture, parts));
                if picture.clear {
                    let mut mask = lifted(&picture.held(false, true)?, picture.size, 1)?;
                    mask.dict.set("ColorSpace", "DeviceGray");
                    image.dict.set("SMask", self.doc.add_object(mask));
                }
                (image, 1)
            }
        };
        // Where the corners of what is stored come to be on the page, by the number EXIF has for it.
        let [a, b, c, d, e, f] = match turn {
            2 => [-w, 0.0, 0.0, h, w, 0.0],
            3 => [-w, 0.0, 0.0, -h, w, h],
            4 => [w, 0.0, 0.0, -h, 0.0, h],
            5 => [0.0, -h, -w, 0.0, w, h],
            6 => [0.0, -h, w, 0.0, 0.0, h],
            7 => [0.0, h, w, 0.0, 0.0, 0.0],
            8 => [0.0, h, -w, 0.0, w, 0.0],
            _ => [w, 0.0, 0.0, h, 0.0, 0.0],
        };
        let shows = format!("q {a:.4} {b:.4} {c:.4} {d:.4} {e:.4} {f:.4} cm /P Do Q");
        let shows = Stream::new(Dictionary::new(), shows.into_bytes());
        let (image, shows) = (self.doc.add_object(image), self.doc.add_object(shows));
        let page = dictionary! {
            "Type" => "Page",
            "Parent" => self.root,
            "MediaBox" => vec![0.into(), 0.into(), w.into(), h.into()],
            "Resources" => dictionary! { "XObject" => dictionary! { "P" => image } },
            "Contents" => shows,
        };
        self.pages.push(self.doc.add_object(page));
        Ok(())
    }

    fn jpeg(&mut self, head: Jpeg, bytes: Vec<u8>, picture: &Picture) -> Stream {
        let space = self.space(picture, i64::from(head.parts));
        let mut dict = image((head.width, head.height));
        dict.set("ColorSpace", space);
        dict.set("Filter", "DCTDecode");
        Stream::new(dict, bytes).with_compression(false)
    }

    fn space(&mut self, picture: &Picture, parts: i64) -> Object {
        let kind: &[u8] = if parts == 1 { b"GRAY" } else { b"RGB " };
        let fits = |p: &&Vec<u8>| p.get(16..20) == Some(kind);
        if let Some(profile) = picture.profile.as_ref().filter(fits) {
            let mut profile = Stream::new(dictionary! { "N" => parts }, profile.clone());
            // As it is, it is larger, not wrong.
            let _ = profile.compress();
            return vec!["ICCBased".into(), self.doc.add_object(profile).into()].into();
        }
        if parts == 1 {
            "DeviceGray"
        } else {
            "DeviceRGB"
        }
        .into()
    }

    /// Some pages of another. With the name of its file, that is a bookmark, and those it has are below it.
    pub fn pages(&mut self, from: &Source, which: Range<usize>, name: Option<&Path>) -> Result<()> {
        if let Some(name) = name {
            self.mark(name);
        }
        self.files += 1;
        if from.doc.version.as_str() > self.doc.version.as_str() {
            self.doc.version.clone_from(&from.doc.version);
        }
        let old = from.pages.get(which).ok_or(Failed::Damaged)?;
        let new: Vec<_> = old.iter().map(|_| self.doc.new_object_id()).collect();
        let mut copy = Copy {
            from,
            to: &mut self.doc,
            ids: from.pages.iter().map(|id| (*id, None)).collect(),
            next: Vec::new(),
        };
        let roots = fields(&from.doc, old);
        if old.len() < from.pages.len() {
            // What was filled in on the other pages is nobody's business who gets this one.
            let others = others(&from.doc, old, &roots);
            copy.ids.extend(others.into_iter().map(|id| (id, None)));
        }
        // One that is there twice is meant where it is first.
        for (old, new) in old.iter().zip(&new).rev() {
            copy.ids.insert(*old, Some(*new));
        }
        for (old, new) in old.iter().zip(&new) {
            let page = page(&from.doc, *old)?;
            let mut page = copy.dict(&page, 0);
            page.set("Type", "Page");
            page.set("Parent", self.root);
            copy.to.set_object(*new, page);
        }
        self.pages.extend(new);
        if let (Some(_), Some(mark)) = (name, self.marks.last_mut()) {
            let root = dict(&from.doc, from.doc.catalog()?.get(b"Outlines").ok());
            let mut seen = HashSet::new();
            mark.below = root.map_or(Vec::new(), |root| copy.marks(root, &mut seen, 0));
        }
        self.layers.add(&mut copy);
        let form = dict(&from.doc, from.doc.catalog()?.get(b"AcroForm").ok());
        let mut added = Vec::new();
        if let (Some(form), false) = (form, roots.is_empty()) {
            for root in roots {
                if let Object::Reference(id) = copy.object(&Object::Reference(root), 0) {
                    added.push(id);
                }
            }
            for name in ["DA", "Q", "NeedAppearances"] {
                if let Ok(value) = form.get(name.as_bytes()) {
                    let value = copy.object(value, 0);
                    if !self.form.has(name.as_bytes()) || name == "NeedAppearances" {
                        self.form.set(name, value);
                    }
                }
            }
            if let Some(shared) = dict(&from.doc, form.get(b"DR").ok()) {
                copy.share(shared, &mut self.form);
            }
        }
        copy.rest();
        for id in added {
            self.field(id);
        }
        Ok(())
    }

    /// Two of one name would be one field, and what is written into the one be in the other.
    fn field(&mut self, id: ObjectId) {
        let Ok(field) = self.doc.get_dictionary(id) else {
            return;
        };
        self.fields.push(id.into());
        let old = field.get_deref(b"T", &self.doc);
        let Some(old) = old.and_then(lopdf::decode_text_string).ok() else {
            return;
        };
        let mut name = old.clone();
        let mut n = self.files;
        while !self.field_names.insert(name.clone()) {
            // A point would be a field in a field.
            name = format!("{n}-{old}");
            n += 1;
        }
        if let (true, Ok(field)) = (name != old, self.doc.get_dictionary_mut(id)) {
            field.set("T", text_string(&name));
        }
    }

    pub fn save(&mut self, path: &Path) -> Result<()> {
        let kids: Vec<Object> = self.pages.iter().map(|id| (*id).into()).collect();
        let count = kids.len() as i64;
        let pages = dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => count };
        self.doc.set_object(self.root, pages);
        let mut root = dictionary! { "Type" => "Catalog", "Pages" => self.root };
        let marks = std::mem::take(&mut self.marks);
        if !marks.is_empty() {
            let id = self.doc.new_object_id();
            let mut all = dictionary! { "Type" => "Outlines", "Count" => marks.len() as i64 };
            self.write_marks(marks, id, &mut all);
            self.doc.set_object(id, all);
            root.set("Outlines", id);
        }
        if !self.fields.is_empty() {
            let mut form = std::mem::take(&mut self.form);
            form.set("Fields", std::mem::take(&mut self.fields));
            root.set("AcroForm", form);
        }
        if let Some(layers) = std::mem::take(&mut self.layers).written() {
            root.set("OCProperties", layers);
        }
        let root = self.doc.add_object(root);
        self.doc.trailer.set("Root", root);
        self.doc.save(path)?;
        Ok(())
    }

    fn write_marks(&mut self, marks: Vec<Mark>, parent: ObjectId, above: &mut Dictionary) {
        let ids: Vec<_> = marks.iter().map(|_| self.doc.new_object_id()).collect();
        if let (Some(first), Some(last)) = (ids.first(), ids.last()) {
            above.set("First", *first);
            above.set("Last", *last);
        }
        for (n, mark) in marks.into_iter().enumerate() {
            let mut says = mark.says;
            says.set("Parent", parent);
            if n > 0 {
                says.set("Prev", ids[n - 1]);
            }
            if let Some(next) = ids.get(n + 1) {
                says.set("Next", *next);
            }
            if let Ok(place) = says.get_mut(b"Dest").and_then(Object::as_array_mut) {
                if let Some(Object::Integer(page)) = place.first() {
                    let page = self.pages.get(*page as usize);
                    place[0] = page.map_or(Object::Null, |id| (*id).into());
                }
            }
            if !mark.below.is_empty() {
                // Less than nothing: they are not to be seen until asked for.
                says.set("Count", -(mark.below.len() as i64));
                self.write_marks(mark.below, ids[n], &mut says);
            }
            self.doc.set_object(ids[n], says);
        }
    }
}

impl Layers {
    fn add(&mut self, copy: &mut Copy) {
        let from = &copy.from.doc;
        let root = from.catalog().ok();
        let Some(all) = dict(from, root.and_then(|r| r.get(b"OCProperties").ok())) else {
            return;
        };
        let groups = list(from, all.get(b"OCGs").ok());
        let none = Dictionary::new();
        let how = dict(from, all.get(b"D").ok()).unwrap_or(&none);
        let mut add = |to: &mut Vec<Object>, from: &[Object]| {
            to.extend(from.iter().map(|o| copy.object(o, 0)));
        };
        let of = |key: &[u8]| list(from, how.get(key).ok());
        add(&mut self.all, groups);
        add(&mut self.order, of(b"Order"));
        add(&mut self.apply, of(b"AS"));
        add(&mut self.one_of, of(b"RBGroups"));
        let base = how.get(b"BaseState").ok().and_then(|b| b.as_name().ok());
        if base == Some(b"OFF") {
            let on = of(b"ON");
            let off: Vec<_> = groups.iter().filter(|g| !on.contains(g)).cloned().collect();
            add(&mut self.off, &off);
        } else {
            add(&mut self.off, of(b"OFF"));
        }
    }

    fn written(self) -> Option<Dictionary> {
        if self.all.is_empty() {
            return None;
        }
        let how = dictionary! {
            "Order" => self.order,
            "OFF" => self.off,
            "AS" => self.apply,
            "RBGroups" => self.one_of,
        };
        Some(dictionary! { "OCGs" => self.all, "D" => how })
    }
}

/// A page with what it has from those above it.
fn page(doc: &Document, id: ObjectId) -> Result<Dictionary> {
    let mut page = doc.get_dictionary(id)?.clone();
    let mut above = page.remove(b"Parent");
    for _ in 0..DEEPEST {
        let Some(parent) = dict(doc, above.as_ref()) else {
            break;
        };
        for key in ["Resources", "MediaBox", "CropBox", "Rotate"] {
            if let (false, Ok(value)) = (page.has(key.as_bytes()), parent.get(key.as_bytes())) {
                page.set(key, value.clone());
            }
        }
        above = parent.get(b"Parent").ok().cloned();
    }
    if !page.has(b"MediaBox") {
        // What others take it for.
        page.set("MediaBox", vec![0.into(), 0.into(), 612.into(), 792.into()]);
    }
    // They say where it is in the whole.
    page.remove(b"StructParents");
    page.remove(b"B");
    Ok(page)
}

/// The fields these pages show, each by the uppermost it belongs to.
fn fields(doc: &Document, pages: &[ObjectId]) -> Vec<ObjectId> {
    let mut seen = HashSet::new();
    let mut all = Vec::new();
    for page in pages {
        let page = doc.get_dictionary(*page).ok();
        for note in list(doc, page.and_then(|p| p.get(b"Annots").ok())) {
            let Object::Reference(mut id) = note else {
                continue;
            };
            let Some(mut field) = dict(doc, Some(note)) else {
                continue;
            };
            if field.get(b"Subtype").and_then(Object::as_name).ok() != Some(b"Widget") {
                continue;
            }
            for _ in 0..DEEPEST {
                let Ok(Object::Reference(parent)) = field.get(b"Parent") else {
                    break;
                };
                let Ok(above) = doc.get_dictionary(*parent) else {
                    break;
                };
                (id, field) = (*parent, above);
            }
            if seen.insert(id) {
                all.push(id);
            }
        }
    }
    all
}

/// Fields below these that none of these pages shows.
fn others(doc: &Document, pages: &[ObjectId], roots: &[ObjectId]) -> HashSet<ObjectId> {
    let mut shown = HashSet::new();
    for page in pages {
        let page = doc.get_dictionary(*page).ok();
        for note in list(doc, page.and_then(|p| p.get(b"Annots").ok())) {
            let mut next = Some(note);
            while let Some(Object::Reference(id)) = next {
                if !shown.insert(*id) {
                    break;
                }
                let field = doc.get_dictionary(*id).ok();
                next = field.and_then(|f| f.get(b"Parent").ok());
            }
        }
    }
    let mut others = HashSet::new();
    let mut seen = HashSet::new();
    let mut next = roots.to_vec();
    while let Some(id) = next.pop() {
        if !seen.insert(id) {
            continue;
        }
        if !shown.contains(&id) {
            others.insert(id);
        }
        let kids = doc
            .get_dictionary(id)
            .ok()
            .and_then(|f| f.get(b"Kids").ok());
        let kids = list(doc, kids).iter();
        next.extend(kids.filter_map(|kid| kid.as_reference().ok()));
    }
    others
}

/// It may be said by one above it.
fn is_button(doc: &Document, field: &Dictionary) -> bool {
    let mut field = Some(field);
    for _ in 0..DEEPEST {
        let Some(this) = field else {
            break;
        };
        if let Ok(kind) = this.get_deref(b"FT", doc) {
            return kind.as_name().is_ok_and(|kind| kind == b"Btn");
        }
        field = dict(doc, this.get(b"Parent").ok());
    }
    false
}

/// Takes things from one to the other, each once, with all they lead to.
struct Copy<'a> {
    from: &'a Source,
    to: &'a mut Document,
    /// None for pages that do not go along: what leads there leads nowhere.
    ids: HashMap<ObjectId, Option<ObjectId>>,
    next: Vec<(ObjectId, ObjectId)>,
}

impl Copy<'_> {
    fn object(&mut self, object: &Object, depth: usize) -> Object {
        if depth > DEEPEST * 4 {
            return Object::Null;
        }
        match object {
            Object::Reference(id) => {
                let to = match self.ids.get(id) {
                    Some(to) => *to,
                    None => {
                        let new = self.is_wanted(*id).then(|| self.to.new_object_id());
                        self.ids.insert(*id, new);
                        self.next.extend(new.map(|new| (*id, new)));
                        new
                    }
                };
                to.map_or(Object::Null, Object::Reference)
            }
            Object::Array(all) => {
                let all = all.iter().map(|o| self.object(o, depth + 1));
                Object::Array(all.collect())
            }
            Object::Dictionary(d) => Object::Dictionary(self.dict(d, depth)),
            Object::Stream(s) => {
                let mut new = s.clone();
                new.dict = self.dict(&s.dict, depth);
                Object::Stream(new)
            }
            other => other.clone(),
        }
    }

    /// The tree of all pages would bring them all, and a page that is in none is lost anyway.
    fn is_wanted(&self, id: ObjectId) -> bool {
        let Ok(object) = self.from.doc.get_object(id) else {
            return false;
        };
        let dict = object.as_dict();
        !dict.is_ok_and(|d| d.has_type(b"Pages") || d.has_type(b"Page"))
    }

    fn dict(&mut self, old: &Dictionary, depth: usize) -> Dictionary {
        let is = |key: &[u8], name: &[u8]| {
            let value = old.get(key).and_then(Object::as_name);
            value.is_ok_and(|value| value == name)
        };
        let leads = is(b"S", b"GoTo");
        let is_link = is(b"Subtype", b"Link");
        let signs = is(b"FT", b"Sig");
        let mut new = Dictionary::new();
        for (key, value) in old {
            let value = match key.as_slice() {
                b"V" if signs => continue,
                // The names are of the whole. Elsewhere it may be what a font is called.
                b"Dest" if is_link => self.place(value, depth),
                b"Kids" => self.kids(value, depth),
                b"Opt" => self.options(old, value, depth),
                b"D" if leads => self.place(value, depth),
                _ => self.object(value, depth + 1),
            };
            new.set(key.clone(), value);
        }
        new
    }

    /// Without those that do not go along.
    fn kids(&mut self, kids: &Object, depth: usize) -> Object {
        let from = self.from;
        let Some(Object::Array(all)) = follow(&from.doc, kids) else {
            return self.object(kids, depth + 1);
        };
        let all = all.iter().map(|kid| self.object(kid, depth + 1));
        Object::Array(all.filter(|kid| !kid.is_null()).collect())
    }

    /// What each button of a group stands for is in the order of the buttons, so it stays with those that go along.
    fn options(&mut self, field: &Dictionary, options: &Object, depth: usize) -> Object {
        let doc = &self.from.doc;
        let kids = list(doc, field.get(b"Kids").ok());
        let all = list(doc, Some(options));
        if kids.is_empty() || kids.len() != all.len() || !is_button(doc, field) {
            return self.object(options, depth + 1);
        }
        let mut stay = Vec::new();
        for (kid, option) in kids.iter().zip(all) {
            if !self.object(kid, depth + 1).is_null() {
                stay.push(self.object(option, depth + 1));
            }
        }
        Object::Array(stay)
    }

    fn place(&mut self, to: &Object, depth: usize) -> Object {
        let place = self.from.place(to);
        place.map_or(Object::Null, |to| self.object(&to, depth + 1))
    }

    /// Fonts for fields and the like. Of two with one name the first stays.
    fn share(&mut self, shared: &Dictionary, form: &mut Dictionary) {
        let mut all = match form.remove(b"DR") {
            Some(Object::Dictionary(all)) => all,
            _ => Dictionary::new(),
        };
        for (kind, some) in shared {
            let Some(some) = dict(&self.from.doc, Some(some)) else {
                continue;
            };
            let mut of_kind = match all.remove(kind) {
                Some(Object::Dictionary(of_kind)) => of_kind,
                _ => Dictionary::new(),
            };
            for (name, one) in some {
                if !of_kind.has(name) {
                    let one = self.object(one, 0);
                    of_kind.set(name.clone(), one);
                }
            }
            all.set(kind.clone(), of_kind);
        }
        form.set("DR", all);
    }

    fn marks(
        &mut self,
        above: &Dictionary,
        seen: &mut HashSet<ObjectId>,
        depth: usize,
    ) -> Vec<Mark> {
        let from = self.from;
        let mut all = Vec::new();
        let mut next = above.get(b"First").ok();
        while let Some(Object::Reference(id)) = next {
            let old = from.doc.get_dictionary(*id).ok();
            let Some(old) = old.filter(|_| depth < DEEPEST && seen.insert(*id)) else {
                break;
            };
            let mut says = Dictionary::new();
            for key in ["Title", "A", "C", "F"] {
                if let Ok(value) = old.get(key.as_bytes()) {
                    says.set(key, value.clone());
                }
            }
            let mut says = self.dict(&says, 0);
            if let Ok(to) = old.get(b"Dest") {
                says.set("Dest", self.place(to, 0));
            }
            all.push(Mark {
                says,
                below: self.marks(old, seen, depth + 1),
            });
            next = old.get(b"Next").ok();
        }
        all
    }

    /// What all of it leads to.
    fn rest(&mut self) {
        let from = self.from;
        while let Some((old, new)) = self.next.pop() {
            let object = from.doc.get_object(old).unwrap_or(&Object::Null);
            let object = self.object(object, 0);
            self.to.set_object(new, object);
        }
    }
}

fn image((width, height): (u32, u32)) -> Dictionary {
    dictionary! {
        "Type" => "XObject",
        "Subtype" => "Image",
        "Width" => width,
        "Height" => height,
        "BitsPerComponent" => 8,
    }
}

/// The dots of a PNG that was made here, as they are: a PDF packs them the same way.
fn lifted(png: &[u8], size: (u32, u32), parts: i64) -> Result<Stream> {
    let kind = if parts == 1 { 0 } else { 2 };
    // Eight bits, its colours, and nothing of what else there is.
    if png.get(24..29) != Some(&[8, kind, 0, 0, 0]) {
        return Err(Failed::Damaged);
    }
    let mut dots = Vec::with_capacity(png.len());
    let mut rest = &png[8..];
    while let Some((head, after)) = rest.split_first_chunk::<8>() {
        let length = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
        let data = after.get(..length).ok_or(Failed::Damaged)?;
        if &head[4..] == b"IDAT" {
            dots.extend(data);
        }
        rest = after.get(length + 4..).unwrap_or_default();
    }
    let mut dict = image(size);
    dict.set("Filter", "FlateDecode");
    let how = dictionary! {
        "Predictor" => 15,
        "Colors" => parts,
        "BitsPerComponent" => 8,
        "Columns" => size.0,
    };
    dict.set("DecodeParms", how);
    Ok(Stream::new(dict, dots).with_compression(false))
}
