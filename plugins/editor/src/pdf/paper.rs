//! One PDF file: its objects, its pages, and the changes made to them.

#[cfg(test)]
use std::collections::BTreeMap;
use std::collections::{BTreeSet, HashSet};
use std::sync::{Arc, OnceLock};

use hayro::hayro_syntax::{DecryptionError, LoadPdfError, Pdf};
use hayro::kurbo::{Affine, Point, Rect};
use lang::{trf, Spoken, Text};
use lopdf::xref::XrefType;
use lopdf::{Dictionary, Document, IncrementalDocument, Object, ObjectId, SaveOptions, Stream};

/// What pages may have from the nodes above them.
pub(super) const INHERITED: [&str; 4] = ["Resources", "MediaBox", "CropBox", "Rotate"];

pub(super) const DAMAGED: Text = Text::new("文件的结构有损坏", "This file’s structure is damaged");

/// How a page is drawn: from the file, or from a small one that has nothing but this page as it is now.
#[derive(Clone)]
pub enum Source {
    File(usize),
    Own(Arc<Pdf>),
}

/// One page as it is now.
#[derive(Clone)]
pub struct Leaf {
    pub id: ObjectId,
    /// Another number whenever something on it changes. A page that is as it was in the file has its place there.
    pub rev: u64,
    /// Its width and height in points as it is seen.
    pub size: (f64, f64),
    /// From the page's own coordinates to those it is seen in: points from the upper left corner.
    pub view: Affine,
    source: Source,
}

impl Leaf {
    pub fn source(&self) -> Source {
        self.source.clone()
    }
}

/// A single page keeps its position until the page list changes.
enum PageHistory {
    Unchanged,
    One(usize, Box<Leaf>),
    All(Vec<Leaf>),
}

impl PageHistory {
    fn swap(&mut self, leaves: &mut Vec<Leaf>) {
        match self {
            Self::Unchanged => {}
            Self::One(nth, leaf) => std::mem::swap(&mut leaves[*nth], leaf),
            Self::All(all) => std::mem::swap(leaves, all),
        }
    }

    fn save_all(&mut self, leaves: &[Leaf]) {
        if !matches!(self, Self::All(_)) {
            // Restore any earlier renewal in the copy so it represents the start of the step.
            let mut before = leaves.to_vec();
            self.swap(&mut before);
            *self = Self::All(before);
        }
    }
}

/// A change: what was before it, or, once it is taken back, what was after it.
struct Step {
    /// Another number for each, to know which is the last.
    nth: u64,
    objects: Vec<(ObjectId, Option<Object>)>,
    seen: HashSet<ObjectId>,
    leaves: PageHistory,
    /// Something that was in the file is gone. It must not stay there.
    erased: bool,
    /// The page to look at.
    page: usize,
}

pub struct Paper {
    bytes: Arc<Vec<u8>>,
    file: Arc<Pdf>,
    pub(super) doc: Document,
    /// The largest number of an object in the file.
    first_new: u32,
    /// Why it may only be looked at.
    pub locked: Option<Text>,
    leaves: Vec<Leaf>,
    /// Cached between changes. Pages can change in a step or when swapping one back.
    widest: OnceLock<f32>,
    done: Vec<Step>,
    undone: Vec<Step>,
    /// The change that is being made.
    now: Option<Step>,
    next: u64,
}

pub(super) fn name(name: &str) -> Object {
    Object::Name(name.into())
}

pub(super) fn is(dict: &Dictionary, key: &[u8], what: &[u8]) -> bool {
    dict.get(key)
        .and_then(Object::as_name)
        .is_ok_and(|n| n == what)
}

pub(super) fn numbers<const N: usize>(doc: &Document, object: &Object) -> Option<[f64; N]> {
    let list = doc.dereference(object).ok()?.1.as_array().ok()?;
    let all: Option<Vec<f64>> = list
        .iter()
        .map(|n| doc.dereference(n).ok()?.1.as_float_f64().ok())
        .collect();
    all?.try_into().ok()
}

pub(super) fn rect(doc: &Document, object: &Object) -> Option<Rect> {
    let [a, b, c, d] = numbers(doc, object)?;
    Some(Rect::new(a, b, c, d).abs())
}

pub(super) fn array(all: impl IntoIterator<Item = f64>) -> Object {
    let short = |n: f64| Object::Real((n * 1000.).round() / 1000.);
    Object::Array(all.into_iter().map(short).collect())
}

pub(super) fn array_of(rect: Rect) -> Object {
    array([rect.x0, rect.y0, rect.x1, rect.y1])
}

impl Paper {
    pub fn open(bytes: Vec<u8>) -> Result<Paper, Spoken> {
        let bytes = Arc::new(bytes);
        let file = Pdf::new(bytes.clone()).map_err(|e| match e {
            LoadPdfError::Decryption(DecryptionError::PasswordProtected) => Text::new(
                "要密码才能打开，请先用别的程序去掉密码",
                "It needs a password. Remove the password in another app first",
            ),
            LoadPdfError::Decryption(_) => Text::new(
                "加密的方式这里不认得",
                "It’s encrypted in a way that File Editor doesn’t support",
            ),
            LoadPdfError::Invalid => {
                Text::new("不是 PDF，或已经损坏", "It isn’t a PDF, or it’s damaged")
            }
        })?;
        if file.pages().is_empty() {
            return Err(Text::new("里面没有一页", "It has no pages").into());
        }
        let mut locked = None;
        let doc = match Document::load_mem(&bytes) {
            Ok(doc) if doc.is_encrypted() || doc.was_encrypted() => {
                locked = Some(Text::new("文件加了密", "This file is encrypted"));
                doc
            }
            Ok(doc) => {
                if signed(&doc) {
                    locked = Some(Text::new(
                        "文件有数字签名，改了签名就失效",
                        "This file has a digital signature, which any change would break",
                    ));
                }
                doc
            }
            Err(_) => {
                locked = Some(DAMAGED);
                Document::new()
            }
        };
        let ids: Vec<_> = doc.page_iter().collect();
        let mut leaves = Vec::with_capacity(ids.len());
        for (nth, page) in file.pages().iter().enumerate() {
            let id = page.raw().obj_id();
            let id = id.map_or((0, 0), |id| (id.obj_number, id.gen_number as u16));
            if locked.is_none() && ids.get(nth) != Some(&id) {
                locked = Some(DAMAGED);
            }
            let (w, h) = page.render_dimensions();
            leaves.push(Leaf {
                id,
                rev: nth as u64,
                size: (w.into(), h.into()),
                view: Affine::new(page.initial_transform(true).as_coeffs()),
                source: Source::File(nth),
            });
        }
        if locked.is_none() && ids.len() != leaves.len() {
            locked = Some(DAMAGED);
        }
        Ok(Paper {
            next: leaves.len() as u64,
            first_new: doc.max_id,
            bytes,
            file: file.into(),
            doc,
            locked,
            leaves,
            widest: OnceLock::new(),
            done: Vec::new(),
            undone: Vec::new(),
            now: None,
        })
    }

    /// The file as it was opened.
    pub fn file(&self) -> Arc<Pdf> {
        self.file.clone()
    }

    pub fn size(&self) -> usize {
        self.bytes.len()
    }

    pub fn leaves(&self) -> &[Leaf] {
        &self.leaves
    }

    pub(super) fn widest(&self) -> f32 {
        let measure = || self.leaves.iter().map(|l| l.size.0).fold(1., f64::max) as f32;
        if self.now.is_some() {
            // A step can change the pages again after asking for their width.
            return measure();
        }
        *self.widest.get_or_init(measure)
    }

    /// Which change was the last one. Taken back, it is the one before again.
    pub fn revision(&self) -> u64 {
        self.done.last().map_or(0, |s| s.nth)
    }

    fn number(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    /// Makes one change, on a page. One that fails leaves everything as it was.
    pub fn change<T>(
        &mut self,
        page: usize,
        work: impl FnOnce(&mut Paper) -> Result<T, Spoken>,
    ) -> Result<T, Spoken> {
        if let Some(why) = self.locked {
            return Err(why.into());
        }
        self.widest.take();
        let nth = self.number();
        self.now = Some(Step {
            nth,
            objects: Vec::new(),
            seen: HashSet::new(),
            leaves: PageHistory::Unchanged,
            erased: false,
            page,
        });
        let result = work(self);
        let Some(mut step) = self.now.take() else {
            return result;
        };
        if result.is_err() {
            self.swap(&mut step);
        } else if !step.objects.is_empty() {
            self.undone.clear();
            self.done.push(step);
        }
        result
    }

    /// Puts what a step has in the place of what is, which it has then.
    fn swap(&mut self, step: &mut Step) {
        self.widest.take();
        for (id, object) in step.objects.iter_mut().rev() {
            let now = self.doc.objects.remove(id);
            if let Some(object) = std::mem::replace(object, now) {
                self.doc.objects.insert(*id, object);
            }
        }
        // The other way round the last must be the first again.
        step.objects.reverse();
        step.leaves.swap(&mut self.leaves);
    }

    fn history(&mut self, redo: bool) -> &mut Vec<Step> {
        if redo {
            &mut self.undone
        } else {
            &mut self.done
        }
    }

    /// Takes the last change back, or makes it again. Gives the page it was on.
    pub fn back(&mut self, redo: bool) -> Option<usize> {
        let mut step = self.history(redo).pop()?;
        self.swap(&mut step);
        let page = step.page.min(self.leaves.len() - 1);
        self.history(!redo).push(step);
        Some(page)
    }

    pub fn can(&self, redo: bool) -> bool {
        !if redo { &self.undone } else { &self.done }.is_empty()
    }

    // What a change is made with.

    fn note(&mut self, id: ObjectId) {
        let Some(step) = &mut self.now else { return };
        if step.seen.insert(id) {
            step.objects.push((id, self.doc.objects.get(&id).cloned()));
        }
    }

    pub(super) fn put(&mut self, id: ObjectId, object: impl Into<Object>) {
        self.note(id);
        self.doc.objects.insert(id, object.into());
    }

    pub(super) fn add(&mut self, object: impl Into<Object>) -> ObjectId {
        // The numbers of changes that were taken back are not used again: those may be made once more.
        let id = self.doc.new_object_id();
        self.put(id, object);
        id
    }

    /// Adds a stream, packed.
    pub(super) fn add_stream(&mut self, dict: Dictionary, bytes: Vec<u8>) -> ObjectId {
        let mut stream = Stream::new(dict, bytes);
        if !stream.dict.has(b"Filter") {
            let _ = stream.compress();
        }
        self.add(stream)
    }

    pub(super) fn dict(&self, id: ObjectId) -> Option<&Dictionary> {
        match self.doc.objects.get(&id)? {
            Object::Dictionary(dict) => Some(dict),
            Object::Stream(stream) => Some(&stream.dict),
            _ => None,
        }
    }

    pub(super) fn dict_in<'a>(
        &'a self,
        dict: &'a Dictionary,
        key: &[u8],
    ) -> Option<&'a Dictionary> {
        let object = dict.get_deref(key, &self.doc).ok()?;
        match object {
            Object::Dictionary(dict) => Some(dict),
            Object::Stream(stream) => Some(&stream.dict),
            _ => None,
        }
    }

    /// Whether an object came with the file.
    pub(super) fn old(&self, id: ObjectId) -> bool {
        id.0 <= self.first_new
    }

    /// Something of the file goes with this change, and must not stay in it.
    pub(super) fn erase(&mut self) {
        if let Some(step) = &mut self.now {
            step.erased = true;
        }
    }

    /// What the parts of fonts in the file begin their names with.
    pub(super) fn font_tags(&self) -> HashSet<&[u8]> {
        let names = self.doc.objects.values().filter_map(|o| {
            let dict = o.as_dict().ok()?;
            let names = [&b"FontName"[..], b"BaseFont"].map(|k| dict.get_deref(k, &self.doc).ok());
            Some(names.into_iter().flatten().filter_map(|n| n.as_name().ok()))
        });
        let tags = names.flatten().filter(|n| n.get(6) == Some(&b'+'));
        tags.map(|n| &n[..6]).collect()
    }

    /// Takes away an object nothing leads to any more, and those only it led to. Those of the file go when it is written.
    pub(super) fn drop(&mut self, id: ObjectId) {
        if self.old(id) {
            return self.erase();
        }
        let Some(object) = self.doc.objects.get(&id).cloned() else {
            return;
        };
        self.note(id);
        self.doc.objects.remove(&id);
        let mut below = Vec::new();
        references(&object, &mut |r| below.push(r));
        loop {
            // Only what was changed can lead to what is new.
            let steps = self.done.iter().chain(&self.now);
            let changed: HashSet<_> = steps.flat_map(|s| &s.objects).map(|o| o.0).collect();
            let mut used = HashSet::new();
            for object in changed.iter().filter_map(|id| self.doc.objects.get(id)) {
                references(object, &mut |r| {
                    used.insert(r);
                });
            }
            let page = |id| self.dict(id).is_some_and(|d| is(d, b"Type", b"Page"));
            below.retain(|id| !self.old(*id) && !used.contains(id) && !page(*id));
            let gone = std::mem::take(&mut below);
            if gone.is_empty() {
                return;
            }
            for id in gone {
                self.note(id);
                if let Some(object) = self.doc.objects.remove(&id) {
                    references(&object, &mut |r| below.push(r));
                }
            }
        }
    }

    /// What a page has itself or from those above it.
    pub(super) fn inherited(&self, page: ObjectId, key: &[u8]) -> Option<Object> {
        let mut dict = self.dict(page)?;
        for _ in 0..64 {
            if let Ok(found) = dict.get(key) {
                return Some(found.clone());
            }
            dict = self.dict_in(dict, b"Parent")?;
        }
        None
    }

    /// Changes a page's own dictionary.
    pub(super) fn page(&mut self, nth: usize, change: impl FnOnce(&mut Dictionary)) {
        let id = self.leaves[nth].id;
        if let Some(mut dict) = self.dict(id).cloned() {
            change(&mut dict);
            self.put(id, dict);
        }
    }

    pub(super) fn leaves_mut(&mut self) -> &mut Vec<Leaf> {
        if let Some(step) = &mut self.now {
            step.leaves.save_all(&self.leaves);
        }
        &mut self.leaves
    }

    /// A page as its objects are now.
    pub(super) fn leaf(&mut self, id: ObjectId) -> Result<Leaf, Spoken> {
        let bytes = self.alone(id)?;
        let pdf = Pdf::new(Arc::new(bytes)).map_err(|_| {
            Text::new(
                "这一页改完就读不出来了，没有改",
                "Not changed, because the page couldn’t be read after the change",
            )
        })?;
        let page = pdf.pages().first().ok_or(Text::new(
            "这一页改完就读不出来了，没有改",
            "Not changed, because the page couldn’t be read after the change",
        ))?;
        let (w, h) = page.render_dimensions();
        let view = Affine::new(page.initial_transform(true).as_coeffs());
        Ok(Leaf {
            id,
            rev: self.number(),
            size: (w.into(), h.into()),
            view,
            source: Source::Own(pdf.into()),
        })
    }

    /// A page was changed.
    pub(super) fn renew(&mut self, nth: usize) -> Result<(), Spoken> {
        let leaf = self.leaf(self.leaves[nth].id)?;
        if let Some(step) = &mut self.now {
            match &step.leaves {
                PageHistory::Unchanged => {
                    step.leaves = PageHistory::One(nth, Box::new(self.leaves[nth].clone()));
                }
                PageHistory::One(at, _) if *at != nth => step.leaves.save_all(&self.leaves),
                _ => {}
            }
        }
        self.leaves[nth] = leaf;
        Ok(())
    }

    /// A file with one page and what that needs.
    fn alone(&self, id: ObjectId) -> Result<Vec<u8>, Spoken> {
        let mut out = Document::with_version("1.7");
        let mut page = self
            .dict(id)
            .ok_or(Text::new("找不到这一页", "This page can’t be found"))?
            .clone();
        for key in INHERITED {
            if let Some(value) = self.inherited(id, key.as_bytes()) {
                page.set(key, value);
            }
        }
        for key in [
            &b"Parent"[..],
            b"Thumb",
            b"PieceInfo",
            b"B",
            b"AA",
            b"Metadata",
        ] {
            page.remove(key);
        }
        let mut wanted = Vec::new();
        for (_, value) in page.iter() {
            references(value, &mut |r| wanted.push(r));
        }
        let mut catalog = Dictionary::new();
        // Which layers are shown.
        if let Some(layers) = self
            .doc
            .catalog()
            .ok()
            .and_then(|c| c.get(b"OCProperties").ok())
        {
            catalog.set("OCProperties", layers.clone());
            references(layers, &mut |r| wanted.push(r));
        }
        while let Some(id) = wanted.pop() {
            if out.objects.contains_key(&id) {
                continue;
            }
            let Some(object) = self.doc.objects.get(&id) else {
                continue;
            };
            let mut object = object.clone();
            let dict = match &mut object {
                Object::Dictionary(dict) => Some(dict),
                Object::Stream(stream) => Some(&mut stream.dict),
                _ => None,
            };
            if let Some(dict) = dict {
                if [&b"Page"[..], b"Pages", b"Catalog"]
                    .iter()
                    .any(|t| is(dict, b"Type", t))
                {
                    continue;
                }
                // What leads from a note to other pages.
                if dict.has(b"Rect") {
                    for key in [&b"P"[..], b"Parent", b"Popup", b"IRT", b"A", b"AA", b"Dest"] {
                        dict.remove(key);
                    }
                }
            }
            references(&object, &mut |r| wanted.push(r));
            out.objects.insert(id, object);
        }
        out.max_id = self.doc.max_id;
        let root = out.new_object_id();
        page.set("Parent", root);
        out.objects.insert(id, page.into());
        let mut pages = Dictionary::new();
        pages.set("Type", name("Pages"));
        pages.set("Kids", vec![Object::Reference(id)]);
        pages.set("Count", 1);
        out.objects.insert(root, pages.into());
        catalog.set("Type", name("Catalog"));
        catalog.set("Pages", root);
        let catalog = out.add_object(catalog);
        out.trailer.set("Root", catalog);
        let mut bytes = Vec::new();
        out.save_to(&mut bytes)
            .map_err(|e| Spoken::of(|| e.to_string()))?;
        Ok(bytes)
    }

    /// The file as it is now. Where nothing went, what is new follows what was there, which stays as it is byte for byte.
    pub fn write(&self) -> Result<Vec<u8>, Spoken> {
        if self.done.is_empty() {
            return Ok(self.bytes.to_vec());
        }
        let erased = self.done.iter().any(|s| s.erased) || self.doc.xref_recovery.is_some();
        let bytes = if erased { self.whole() } else { self.more() };
        let bytes = bytes.map_err(|e| {
            Spoken::of(|| {
                trf!(
                    "写不出来，没有保存：{e}",
                    "Not saved, because the file couldn’t be written: {e}"
                )
            })
        })?;
        self.check(bytes)
    }

    fn more(&self) -> lopdf::Result<Vec<u8>> {
        // Of the file before only these are looked at.
        let mut before = Document::new();
        before.version.clone_from(&self.doc.version);
        before.trailer = self.doc.trailer.clone();
        before.reference_table = self.doc.reference_table.clone();
        before.xref_start = self.doc.xref_start;
        let mut out = IncrementalDocument::create_from(self.bytes.to_vec(), before);
        let ids: BTreeSet<_> = self
            .done
            .iter()
            .flat_map(|s| &s.objects)
            .map(|o| o.0)
            .collect();
        for id in ids {
            if let Some(object) = self.doc.objects.get(&id) {
                out.new_document.objects.insert(id, object.clone());
            }
        }
        out.new_document.max_id = self.doc.max_id;
        // lopdf writes the original first. Leave room for a small edit without doubling the buffer.
        let len = self.bytes.len();
        let mut bytes = Vec::with_capacity(len + len.min(4096));
        out.save_to(&mut bytes)?;
        Ok(bytes)
    }

    fn whole(&self) -> lopdf::Result<Vec<u8>> {
        let mut out = self.doc.clone();
        let pages: HashSet<_> = self.leaves.iter().map(|l| l.id).collect();
        let gone: Vec<_> = out
            .objects
            .iter()
            .filter(|(id, o)| {
                o.as_dict().is_ok_and(|d| is(d, b"Type", b"Page")) && !pages.contains(id)
            })
            .map(|(id, _)| *id)
            .collect();
        // Fields of a form that were on a page that is gone.
        let mut fields = HashSet::new();
        for id in &gone {
            if let Some(Object::Dictionary(page)) = out.objects.remove(id) {
                if let Ok(Object::Array(notes)) = page.get_deref(b"Annots", &out) {
                    fields.extend(notes.iter().filter_map(|n| n.as_reference().ok()));
                }
            }
        }
        while !fields.is_empty() {
            for id in &fields {
                out.objects.remove(id);
            }
            let kept = |o: &Object| o.as_reference().map_or(true, |r| !fields.contains(&r));
            // Lists of which nothing is left, and the fields that had them: what those say goes as well.
            let mut empty = HashSet::new();
            let mut above = HashSet::new();
            for (id, object) in &mut out.objects {
                let Object::Dictionary(dict) = object else {
                    if let Object::Array(list) = object {
                        let before = list.len();
                        list.retain(kept);
                        if list.is_empty() && before > 0 {
                            empty.insert(*id);
                        }
                    }
                    continue;
                };
                for key in [&b"Kids"[..], b"Fields", b"CO"] {
                    if let Ok(Object::Array(list)) = dict.get_mut(key) {
                        let before = list.len();
                        list.retain(kept);
                        if list.is_empty() && before > 0 && key == b"Kids" {
                            above.insert(*id);
                        }
                    }
                }
                if let Ok(Object::Dictionary(form)) = dict.get_mut(b"AcroForm") {
                    for key in [&b"Fields"[..], b"CO"] {
                        if let Ok(Object::Array(list)) = form.get_mut(key) {
                            list.retain(kept);
                        }
                    }
                }
            }
            let by_list = |o: &Object| {
                let kids = o.as_dict().ok()?.get(b"Kids").ok()?;
                kids.as_reference().ok().filter(|r| empty.contains(r))
            };
            let more = out.objects.iter().filter(|(_, o)| by_list(o).is_some());
            above.extend(more.map(|(id, _)| *id));
            fields = above;
        }
        out.prune_objects();
        let small = matches!(
            out.reference_table.cross_reference_type,
            XrefType::CrossReferenceStream
        );
        let options = SaveOptions {
            use_object_streams: small,
            use_xref_streams: small,
            ..Default::default()
        };
        out.trailer.remove(b"Prev");
        out.trailer.remove(b"XRefStm");
        let mut bytes = Vec::new();
        out.save_with_options(&mut bytes, options)?;
        Ok(bytes)
    }

    /// Reads what is about to be written, and compares the pages that were changed.
    fn check(&self, bytes: Vec<u8>) -> Result<Vec<u8>, Spoken> {
        let wrong = Text::new(
            "写出来的文件和看到的不一样，没有保存",
            "Not saved, because what was written doesn’t match what you see",
        );
        let bytes = Arc::new(bytes);
        let made = Pdf::new(bytes.clone()).map_err(|_| wrong)?;
        let pages = made.pages();
        if pages.len() != self.leaves.len() {
            return Err(wrong.into());
        }
        for (leaf, page) in self.leaves.iter().zip(pages.iter()) {
            let (w, h) = page.render_dimensions();
            if (f64::from(w) - leaf.size.0).abs() + (f64::from(h) - leaf.size.1).abs() > 0.1 {
                return Err(wrong.into());
            }
            if let Source::Own(own) = &leaf.source {
                let count = |page| super::read::Text::of(page).letters.len();
                if own.pages().first().map(count) != Some(count(page)) {
                    return Err(wrong.into());
                }
            }
        }
        drop(made);
        Ok(Arc::try_unwrap(bytes).unwrap_or_else(|b| b.to_vec()))
    }

    /// Puts all pages below one node, each with what it had from those above it, so that they can be put in any order.
    pub(super) fn flatten(&mut self) -> Result<ObjectId, Spoken> {
        let root = self
            .doc
            .catalog()
            .ok()
            .and_then(|c| c.get(b"Pages").ok()?.as_reference().ok());
        let root = root.ok_or(DAMAGED)?;
        // What only the pages may have from now on.
        let bare = self
            .dict(root)
            .is_some_and(|d| INHERITED.iter().all(|k| !d.has(k.as_bytes())));
        let flat = bare
            && self.leaves.iter().all(|l| {
                let up = self
                    .dict(l.id)
                    .and_then(|d| d.get(b"Parent").ok()?.as_reference().ok());
                up == Some(root)
            });
        if !flat {
            for nth in 0..self.leaves.len() {
                self.under(self.leaves[nth].id, root);
            }
        }
        Ok(root)
    }

    /// Puts a page below another node.
    pub(super) fn under(&mut self, id: ObjectId, root: ObjectId) {
        let own = INHERITED.map(|key| (key, self.inherited(id, key.as_bytes())));
        let Some(mut page) = self.dict(id).cloned() else {
            return;
        };
        for (key, value) in own {
            if let Some(value) = value {
                page.set(key, value);
            }
        }
        page.set("Parent", root);
        self.put(id, page);
    }

    /// Writes down which pages there are.
    pub(super) fn arrange(&mut self, root: ObjectId) {
        let kids: Vec<_> = self
            .leaves
            .iter()
            .map(|l| Object::Reference(l.id))
            .collect();
        if let Some(mut dict) = self.dict(root).cloned() {
            dict.set("Count", kids.len() as i64);
            dict.set("Kids", kids);
            // What the pages had from here they have themselves now, and those from another file have their own.
            for key in INHERITED {
                dict.remove(key.as_bytes());
            }
            self.put(root, dict);
        }
    }

    /// Where a point of a page as it is seen is in the page's own coordinates.
    pub(super) fn inside(&self, nth: usize, p: Point) -> Point {
        self.leaves[nth].view.inverse() * p
    }

    #[cfg(test)]
    pub fn objects(&self) -> &BTreeMap<ObjectId, Object> {
        &self.doc.objects
    }
}

/// Calls for all objects one leads to.
pub(super) fn references(object: &Object, found: &mut impl FnMut(ObjectId)) {
    match object {
        Object::Reference(id) => found(*id),
        Object::Array(list) => list.iter().for_each(|o| references(o, found)),
        Object::Dictionary(dict) => dict.iter().for_each(|(_, o)| references(o, found)),
        Object::Stream(stream) => stream.dict.iter().for_each(|(_, o)| references(o, found)),
        _ => {}
    }
}

pub(super) fn signed(doc: &Document) -> bool {
    doc.objects.values().any(|object| {
        let Ok(dict) = object.as_dict() else {
            return false;
        };
        is(dict, b"Type", b"Sig") && dict.has(b"Contents")
            || is(dict, b"FT", b"Sig")
                && matches!(dict.get_deref(b"V", doc), Ok(Object::Dictionary(_)))
            || dict.has(b"ByteRange") && dict.has(b"Contents")
    })
}
