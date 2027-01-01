//! Turning, taking away, moving and adding pages.

use std::collections::{BTreeMap, HashSet};

use lang::{Spoken, Text};
use lopdf::{Dictionary, Document, Object, ObjectId};

use super::fonts;
use super::paper::{is, references, signed, Paper, DAMAGED, INHERITED};
use super::tokens;
use super::words::escaped;

impl Paper {
    /// Turns a page by quarters, to the right.
    pub fn turn(&mut self, nth: usize, quarters: i64) -> Result<(), Spoken> {
        self.change(nth, |p| {
            let id = p.leaves()[nth].id;
            let now = p.inherited(id, b"Rotate");
            let now = now.and_then(|o| p.doc.dereference(&o).ok()?.1.as_i64().ok());
            let to = (now.unwrap_or(0) + 90 * quarters).rem_euclid(360);
            p.page(nth, |d| d.set("Rotate", to));
            p.renew(nth)
        })
    }

    /// Takes a page out. The last one stays.
    pub fn remove(&mut self, nth: usize) -> Result<(), Spoken> {
        if self.leaves().len() < 2 {
            return Err(Text::new(
                "只剩一页了，不能删",
                "This is the only page, so it can’t be deleted",
            )
            .into());
        }
        self.change(nth, |p| {
            let root = p.flatten()?;
            p.leaves_mut().remove(nth);
            p.arrange(root);
            p.erase();
            Ok(())
        })
    }

    /// Puts a page elsewhere: before the one that is at `to` now.
    pub fn shift(&mut self, nth: usize, to: usize) -> Result<(), Spoken> {
        let to = if to > nth { to - 1 } else { to };
        if to == nth {
            return Ok(());
        }
        self.change(to, |p| {
            let root = p.flatten()?;
            let leaf = p.leaves_mut().remove(nth);
            p.leaves_mut().insert(to, leaf);
            p.arrange(root);
            Ok(())
        })
    }

    /// Puts the pages of another file before the one at `at`. Gives how many there were.
    pub fn insert(&mut self, at: usize, bytes: &[u8]) -> Result<usize, Spoken> {
        let mut other = Document::load_mem(bytes)
            .map_err(|_| Text::new("不是 PDF，或已经损坏", "It isn’t a PDF, or it’s damaged"))?;
        if other.is_encrypted() || other.was_encrypted() {
            return Err(Text::new("那个文件加了密", "That file is encrypted").into());
        }
        if signed(&other) {
            return Err(Text::new(
                "那个文件有数字签名，插进来签名就失效",
                "That file has a digital signature, which inserting it would break",
            )
            .into());
        }
        resolve(&mut other);
        self.change(at, |p| {
            let root = p.flatten()?;
            other.renumber_objects_with(p.doc.max_id + 1);
            let pages: Vec<ObjectId> = other.page_iter().collect();
            if pages.is_empty() {
                return Err(Text::new("里面没有一页", "It has no pages").into());
            }
            p.doc.max_id = other.max_id.max(p.doc.max_id);
            // Only what the pages need, not what else was in that file.
            for id in &pages {
                let up = |key: &[u8]| above(&other, *id, key);
                let own = INHERITED.map(|k| (k, up(k.as_bytes())));
                let Ok(page) = other.get_dictionary_mut(*id) else {
                    return Err(
                        Text::new("里面有一页读不出来", "One of its pages can’t be read").into(),
                    );
                };
                for (key, value) in own {
                    if let Some(value) = value {
                        page.set(key, value);
                    }
                }
                for key in [&b"B"[..], b"StructParents", b"Tabs"] {
                    page.remove(key);
                }
                page.set("Parent", root);
            }
            let form = p.join_form(&mut other)?;
            let mut wanted = pages.clone();
            for object in &form {
                references(object, &mut |r| wanted.push(r));
            }
            let mut taken = BTreeMap::new();
            while let Some(id) = wanted.pop() {
                if id == root || taken.contains_key(&id) {
                    continue;
                }
                if let Some(object) = other.objects.remove(&id) {
                    references(&object, &mut |r| wanted.push(r));
                    taken.insert(id, object);
                }
            }
            for (id, object) in taken {
                p.put(id, object);
            }
            let mut leaves = Vec::new();
            for id in &pages {
                leaves.push(p.leaf(*id)?);
            }
            p.leaves_mut().splice(at..at, leaves);
            p.arrange(root);
            Ok(pages.len())
        })
    }
}

impl Paper {
    /// Makes the fields of another file's form some of this one's. Gives what they need besides themselves.
    fn join_form(&mut self, other: &mut Document) -> Result<Vec<Object>, Spoken> {
        let form = other.catalog().ok().and_then(|c| {
            let form = c.get_deref(b"AcroForm", other).ok()?;
            form.as_dict().ok().cloned()
        });
        let list = |doc: &Document, dict: &Dictionary, key: &[u8]| {
            let all = dict.get_deref(key, doc).ok();
            all.and_then(|a| a.as_array().ok().cloned())
                .unwrap_or_default()
        };
        let Some(mut form) = form else {
            return Ok(Vec::new());
        };
        if form.has(b"XFA") {
            return Err(Text::new(
                "那个文件的表单是 XFA 的，插进来会丢掉里面的数据",
                "That file has an XFA form, and its data would be lost if it were inserted",
            )
            .into());
        }
        let fields = list(other, &form, b"Fields");
        if fields.is_empty() {
            return Ok(Vec::new());
        }
        let root = self.doc.trailer.get(b"Root");
        let root = root.and_then(Object::as_reference).ok();
        let catalog = root.and_then(|id| Some((id, self.dict(id)?.clone())));
        let (root, mut catalog) = catalog.ok_or(DAMAGED)?;
        let there = catalog.get(b"AcroForm").cloned().ok();
        let own = there.as_ref().and_then(|f| {
            let form = self.doc.dereference(f).ok()?.1;
            form.as_dict().ok().cloned()
        });
        if own.as_ref().is_some_and(|f| f.has(b"XFA")) {
            return Err(Text::new(
                "这个文件的表单是 XFA 的，插入别的表单会丢掉里面的数据",
                "This file has an XFA form, and its data would be lost if another form were inserted"
            ).into());
        }
        let own = own.filter(|f| !list(&self.doc, f, b"Fields").is_empty());
        let Some(mut own) = own else {
            let form = Object::Dictionary(form);
            let id = self.add(form.clone());
            catalog.set("AcroForm", id);
            self.put(root, catalog);
            return Ok(vec![form]);
        };
        // Fonts and the like the fields name. Where this form has another one of that name they get a new one.
        let more = form.get_deref(b"DR", other).ok();
        let more = more.and_then(|d| d.as_dict().ok().cloned());
        let mut with = self.dict_in(&own, b"DR").cloned().unwrap_or_default();
        let mut needed = Vec::new();
        let mut fonts = BTreeMap::new();
        for (key, value) in more.iter().flat_map(Dictionary::iter) {
            let Ok((_, Object::Dictionary(value))) = other.dereference(value) else {
                continue;
            };
            let mut mine = self.dict_in(&with, key).cloned().unwrap_or_default();
            for (name, thing) in value.iter() {
                let there = mine.get(name).and_then(|o| self.doc.dereference(o));
                let new = other.dereference(thing);
                // Those with parts of their own are never the same: the numbers of those differ.
                if there.as_ref().ok().map(|o| o.1) == new.ok().map(|o| o.1) {
                    continue;
                }
                let mut free = name.clone();
                for n in 2.. {
                    if !mine.has(&free) && (free == *name || !value.has(&free)) {
                        break;
                    }
                    free = [name, format!("_{n}").as_bytes()].concat();
                }
                if free != *name && key == b"Font" {
                    fonts.insert(name.clone(), free.clone());
                }
                needed.push(thing.clone());
                mine.set(free, thing.clone());
            }
            with.set(key.clone(), mine);
        }
        own.set("DR", with);
        // Only what the form and its fields say: other notes have fonts of their own. The text may be one several share.
        let look = |doc: &Document, dict: &Dictionary| {
            let look = dict.get_deref(b"DA", doc).ok()?.as_str().ok()?;
            Some(Object::string_literal(renamed(look, &fonts)))
        };
        // Where no font got another name all of them stay as they are.
        let mut open = Vec::new();
        if !fonts.is_empty() {
            open.clone_from(&fields);
            if let Some(look) = look(other, &form) {
                form.set("DA", look);
            }
        }
        let mut seen = HashSet::new();
        while let Some(field) = open.pop() {
            let id = field.as_reference().ok().filter(|id| seen.insert(*id));
            let Some((id, dict)) = id.and_then(|id| Some((id, other.get_dictionary(id).ok()?)))
            else {
                continue;
            };
            open.extend(list(other, dict, b"Kids"));
            if let Some(look) = look(other, dict) {
                if let Ok(dict) = other.get_dictionary_mut(id) {
                    dict.set("DA", look);
                }
            }
        }
        let called = |doc: &Document, field: &Object| {
            let field = doc.dereference(field).ok()?.1.as_dict().ok()?;
            let name = field.get_deref(b"T", doc).ok()?.as_str().ok()?;
            Some(fonts::text_of(name))
        };
        let mut all = list(&self.doc, &own, b"Fields");
        let mut names: Vec<String> = all.iter().filter_map(|f| called(&self.doc, f)).collect();
        for field in &fields {
            let name = called(other, field).unwrap_or_default();
            let free = std::iter::once(name.clone())
                .chain((2..).map(|n| format!("{name}_{n}")))
                .find(|n| !names.contains(n))
                .unwrap_or_default();
            let Ok(id) = field.as_reference() else {
                continue;
            };
            if let Ok(dict) = other.get_dictionary_mut(id) {
                // Two fields of one name would be one.
                if free != name {
                    dict.set("T", fonts::text(&free));
                }
                // What that form says for all of its fields.
                for key in [&b"DA"[..], b"Q"] {
                    if let (Ok(all), false) = (form.get(key), dict.has(key)) {
                        dict.set(key, all.clone());
                    }
                }
            }
            names.push(free);
            all.push(field.clone());
        }
        own.set("Fields", all);
        if matches!(form.get(b"NeedAppearances"), Ok(Object::Boolean(true))) {
            own.set("NeedAppearances", true);
        }
        // In which order those are worked out that depend on others.
        let order = list(other, &form, b"CO");
        if !order.is_empty() {
            let own_order = list(&self.doc, &own, b"CO");
            own.set("CO", [own_order, order.clone()].concat());
            needed.extend(order);
        }
        match there {
            Some(Object::Reference(id)) => self.put(id, own),
            _ => {
                catalog.set("AcroForm", own);
                self.put(root, catalog);
            }
        }
        needed.extend(fields);
        Ok(needed)
    }
}

/// What a field's look says, with other names for some fonts.
fn renamed(look: &[u8], fonts: &BTreeMap<Vec<u8>, Vec<u8>>) -> Vec<u8> {
    let mut out = look.to_vec();
    for op in tokens::read(look).iter().rev().filter(|o| o.name == b"Tf") {
        let Some(tokens::Value::Name(name)) = op.given.first() else {
            continue;
        };
        if let Some(new) = fonts.get(name) {
            let size = op.numbers::<1>().map_or(0., |n| n[0]);
            let new = [&b"/"[..], &escaped(new), format!(" {size} Tf").as_bytes()].concat();
            out.splice(op.span.clone(), new);
        }
    }
    out
}

type Places = BTreeMap<Vec<u8>, Object>;

/// Makes links that lead to a place by a name of the file's own lead there without it: the names stay behind.
fn resolve(doc: &mut Document) {
    // A name and a text that read the same are not.
    let mut old_names: Places = BTreeMap::new();
    let mut names: Places = BTreeMap::new();
    if let Ok(catalog) = doc.catalog() {
        let place = |to: &Object| {
            let to = doc.dereference(to).ok()?.1;
            let to = match to {
                Object::Dictionary(dict) => dict.get_deref(b"D", doc).ok()?,
                other => other,
            };
            matches!(to, Object::Array(_)).then(|| to.clone())
        };
        if let Ok(Object::Dictionary(old)) = catalog.get_deref(b"Dests", doc) {
            old_names.extend(old.iter().filter_map(|(k, v)| Some((k.clone(), place(v)?))));
        }
        let tree = catalog.get_deref(b"Names", doc);
        let tree = tree.and_then(|n| n.as_dict()?.get_deref(b"Dests", doc));
        let mut open: Vec<&Object> = tree.into_iter().collect();
        let mut seen = 0;
        while let Some(node) = open.pop() {
            seen += 1;
            // One that leads to itself has no end.
            if seen > 100_000 {
                break;
            }
            let Ok(node) = node.as_dict() else { continue };
            if let Ok(Object::Array(kids)) = node.get_deref(b"Kids", doc) {
                open.extend(kids.iter().filter_map(|k| Some(doc.dereference(k).ok()?.1)));
            }
            if let Ok(Object::Array(pairs)) = node.get_deref(b"Names", doc) {
                for [name, to] in pairs.as_chunks::<2>().0 {
                    let name = doc.dereference(name).ok().and_then(|n| n.1.as_str().ok());
                    if let (Some(name), Some(to)) = (name, place(to)) {
                        names.insert(name.into(), to);
                    }
                }
            }
        }
    }
    fn lead(object: &mut Object, all: [&Places; 2]) {
        match object {
            Object::Array(list) => list.iter_mut().for_each(|o| lead(o, all)),
            Object::Dictionary(dict) => {
                let go = is(dict, b"S", b"GoTo");
                for (key, may) in [(&b"Dest"[..], true), (b"D", go)] {
                    let to = match dict.get(key) {
                        Ok(Object::Name(name)) if may => all[0].get(name),
                        Ok(Object::String(name, _)) if may => all[1].get(name),
                        _ => continue,
                    };
                    match to {
                        Some(to) => dict.set(key, to.clone()),
                        // Another place of this name would be a wrong one.
                        None => drop(dict.remove(key)),
                    }
                }
                dict.iter_mut().for_each(|(_, o)| lead(o, all));
            }
            _ => {}
        }
    }
    let all = [&old_names, &names];
    doc.objects.values_mut().for_each(|o| lead(o, all));
}

fn above(doc: &Document, page: ObjectId, key: &[u8]) -> Option<Object> {
    let mut dict = doc.get_dictionary(page).ok()?;
    for _ in 0..64 {
        if let Ok(found) = dict.get(key) {
            return Some(found.clone());
        }
        dict = dict.get_deref(b"Parent", doc).ok()?.as_dict().ok()?;
    }
    None
}
