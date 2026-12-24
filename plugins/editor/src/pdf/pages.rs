//! Turning, taking away, moving and adding pages.

use std::collections::BTreeMap;

use lopdf::{Document, Object, ObjectId};

use super::paper::{references, Paper, INHERITED};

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
            let mut wanted = from;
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
