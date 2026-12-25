//! Turning, taking away, moving and adding pages.

use std::collections::BTreeMap;

use lopdf::{Dictionary, Document, Object, ObjectId};

use super::fonts;
use super::paper::{is, references, signed, Paper, INHERITED};

impl Paper {
    /// Turns a page by quarters, to the right.
    pub fn turn(&mut self, nth: usize, quarters: i64) -> Result<(), String> {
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
    pub fn remove(&mut self, nth: usize) -> Result<(), String> {
        if self.leaves().len() < 2 {
            return Err("只剩一页了，不能删".into());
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
    pub fn shift(&mut self, nth: usize, to: usize) -> Result<(), String> {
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
    pub fn insert(&mut self, at: usize, bytes: &[u8]) -> Result<usize, String> {
        let mut other = Document::load_mem(bytes).map_err(|_| "不是 PDF，或已经损坏")?;
        if other.is_encrypted() || other.was_encrypted() {
            return Err("那个文件加了密".into());
        }
        if signed(&other) {
            return Err("那个文件有数字签名，插进来签名就失效".into());
        }
        resolve(&mut other);
        self.change(at, |p| {
            let root = p.flatten()?;
            other.renumber_objects_with(p.doc.max_id + 1);
            let pages: Vec<ObjectId> = other.page_iter().collect();
            if pages.is_empty() {
                return Err("里面没有一页".into());
            }
            p.doc.max_id = other.max_id.max(p.doc.max_id);
            // Only what the pages need, not what else was in that file.
            let mut from = Vec::new();
            for id in &pages {
                let up = |key: &[u8]| above(&other, *id, key);
                let own = INHERITED.map(|k| (k, up(k.as_bytes())));
                let Ok(page) = other.get_dictionary_mut(*id) else {
                    return Err("里面有一页读不出来".into());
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
                from.push(*id);
            }
            let form = p.join_form(&mut other);
            let mut wanted = from;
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
                let object: Object = object;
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
    fn join_form(&mut self, other: &mut Document) -> Vec<Object> {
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
            return Vec::new();
        };
        let fields = list(other, &form, b"Fields");
        if fields.is_empty() {
            return Vec::new();
        }
        let root = self.doc.trailer.get(b"Root");
        let root = root.and_then(Object::as_reference).ok();
        let catalog = root.and_then(|id| Some((id, self.dict(id)?.clone())));
        let Some((root, mut catalog)) = catalog else {
            return Vec::new();
        };
        let there = catalog.get(b"AcroForm").cloned().ok();
        let own = there.as_ref().and_then(|f| {
            let form = self.doc.dereference(f).ok()?.1;
            form.as_dict().ok().cloned()
        });
        let own = own.filter(|f| !list(&self.doc, f, b"Fields").is_empty());
        // The older way to fill a form says nothing of these pages.
        form.remove(b"XFA");
        let Some(mut own) = own else {
            let form = Object::Dictionary(form);
            let id = self.add(form.clone());
            catalog.set("AcroForm", id);
            self.put(root, catalog);
            return vec![form];
        };
        own.remove(b"XFA");
        let called = |doc: &Document, field: &Object| {
            let field = doc.dereference(field).ok()?.1.as_dict().ok()?;
            let name = field.get_deref(b"T", doc).ok()?.as_str().ok()?;
            Some(fonts::text_of(name))
        };
        let mut all = list(&self.doc, &own, b"Fields");
        let mut names: Vec<String> = all.iter().filter_map(|f| called(&self.doc, f)).collect();
        let look = form.get(b"DA").cloned().ok();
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
                if let Some(look) = look.as_ref().filter(|_| !dict.has(b"DA")) {
                    dict.set("DA", look.clone());
                }
            }
            names.push(free);
            all.push(field.clone());
        }
        own.set("Fields", all);
        if matches!(form.get(b"NeedAppearances"), Ok(Object::Boolean(true))) {
            own.set("NeedAppearances", true);
        }
        // Fonts and the like the fields name, where this form has no others of that name.
        let more = form.get_deref(b"DR", other).ok();
        let more = more.and_then(|d| d.as_dict().ok().cloned());
        let mut with = self.dict_in(&own, b"DR").cloned().unwrap_or_default();
        let mut needed = Vec::new();
        for (key, value) in more.iter().flat_map(Dictionary::iter) {
            let Ok((_, Object::Dictionary(value))) = other.dereference(value) else {
                continue;
            };
            let mut mine = self.dict_in(&with, key).cloned().unwrap_or_default();
            for (name, thing) in value.iter().filter(|v| !mine.has(v.0)).collect::<Vec<_>>() {
                needed.push(thing.clone());
                mine.set(name.clone(), thing.clone());
            }
            with.set(key.clone(), mine);
        }
        own.set("DR", with);
        match there {
            Some(Object::Reference(id)) => self.put(id, own),
            _ => {
                catalog.set("AcroForm", own);
                self.put(root, catalog);
            }
        }
        needed.extend(fields);
        needed
    }
}

/// Makes links that lead to a place by a name of the file's own lead there without it: the names stay behind.
fn resolve(doc: &mut Document) {
    let mut names: BTreeMap<Vec<u8>, Object> = BTreeMap::new();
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
            names.extend(old.iter().filter_map(|(k, v)| Some((k.clone(), place(v)?))));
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
    fn lead(object: &mut Object, names: &BTreeMap<Vec<u8>, Object>) {
        match object {
            Object::Array(list) => list.iter_mut().for_each(|o| lead(o, names)),
            Object::Dictionary(dict) => {
                let go = is(dict, b"S", b"GoTo");
                for (key, may) in [(&b"Dest"[..], true), (b"D", go)] {
                    let name = match dict.get(key) {
                        Ok(Object::Name(name) | Object::String(name, _)) if may => name.clone(),
                        _ => continue,
                    };
                    match names.get(&name) {
                        Some(to) => dict.set(key, to.clone()),
                        // Another place of this name would be a wrong one.
                        None => drop(dict.remove(key)),
                    }
                }
                dict.iter_mut().for_each(|(_, o)| lead(o, names));
            }
            _ => {}
        }
    }
    doc.objects.values_mut().for_each(|o| lead(o, &names));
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
