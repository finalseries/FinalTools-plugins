//! One page as a file of its own, for Windows to read: the page, whatever it needs to be drawn, and nothing else. Streams stay
//! where they are in the real file and are read from there. So a file of thousands of pages opens as fast as one with a single
//! page, one of many gigabytes as well (Windows itself reads none over two), a page that is broken is broken for itself, and
//! nothing that acts by itself, is attached or is somewhere else ever gets to Windows. None of this is written anywhere.

use std::collections::HashSet;

use safe_read::source::Fault;

use crate::crypt::Method;
use crate::file::{Bytes, File};
use crate::object::{Dict, Object};
use crate::pages::Leaf;
use crate::part::Lost;

/// How many objects one page may need.
const MANY: usize = 50_000;
/// How long the file may become.
const LONG: u64 = i32::MAX as u64;

/// What no page needs to be drawn: what happens by itself or with a click, what is attached, and the way to other pages.
const LEFT_OUT: [&[u8]; 16] = [
    b"A",
    b"AA",
    b"B",
    b"Dest",
    b"EF",
    b"FS",
    b"JS",
    b"Kids",
    b"Metadata",
    b"OpenAction",
    b"PA",
    b"PieceInfo",
    b"RF",
    b"StructTreeRoot",
    b"Thumb",
    b"XFA",
];

pub enum Piece {
    Own(Vec<u8>),
    /// From there on in the real file, so many bytes.
    There(u64, u64),
}

impl Piece {
    fn length(&self) -> u64 {
        match self {
            Piece::Own(bytes) => bytes.len() as u64,
            Piece::There(_, length) => *length,
        }
    }
}

/// Pieces one after another, each with where it begins.
#[derive(Default)]
pub struct Single {
    pub pieces: Vec<(u64, Piece)>,
    pub size: u64,
}

impl Single {
    fn own(&mut self) -> &mut Vec<u8> {
        if !matches!(self.pieces.last(), Some((_, Piece::Own(_)))) {
            self.pieces.push((self.end(), Piece::Own(Vec::new())));
        }
        match self.pieces.last_mut() {
            Some((_, Piece::Own(bytes))) => bytes,
            _ => unreachable!("put there above"),
        }
    }

    fn end(&self) -> u64 {
        let last = self.pieces.last();
        last.map_or(0, |(at, piece)| at + piece.length())
    }

    fn there(&mut self, at: u64, length: u64) {
        self.pieces.push((self.end(), Piece::There(at, length)));
    }

    /// The piece that has this place, and where in it that is.
    pub fn find(&self, at: u64) -> Option<(&Piece, u64)> {
        let next = self.pieces.partition_point(|(start, _)| *start <= at);
        let (start, piece) = self.pieces.get(next.checked_sub(1)?)?;
        Some((piece, at - start))
    }
}

struct Making<'a> {
    file: &'a mut File,
    from: &'a mut dyn Bytes,
    to: Single,
    /// Number, generation and place of each object.
    places: Vec<(u32, u16, u64)>,
    seen: HashSet<u32>,
    /// Those that something refers to and that are not there yet.
    next: Vec<u32>,
}

/// Or why there can be none.
pub fn single(
    file: &mut File,
    from: &mut dyn Bytes,
    catalog: Option<&Dict>,
    leaf: &Leaf,
) -> Result<Result<Single, Lost>, Fault> {
    let (tree, root) = (file.top, file.top + 1);
    let Some(thing) = file.thing(from, leaf.number)? else {
        return Ok(Err(Lost::Damaged));
    };
    let Object::Dict(mut page) = thing.object else {
        return Ok(Err(Lost::Damaged));
    };
    for (name, value) in &leaf.above.0 {
        if !page.has(name) {
            page.set(name, value.clone());
        }
    }
    page.set(b"Type", name("Page"));
    page.set(b"Parent", Object::Ref(tree, 0));
    let mut kept = dict(vec![
        ("Type", name("Catalog")),
        ("Pages", Object::Ref(tree, 0)),
    ]);
    let notes = file.follow(from, page.get(b"Annots"))?;
    let catalog_has = |key: &[u8]| catalog.map_or(Object::Null, |c| c.get(key).clone());
    if let Object::Dict(mut form) = file.follow(from, &catalog_has(b"AcroForm"))? {
        // Its fields are those of this page.
        form.0.retain(|(key, _)| !LEFT_OUT.contains(&&key[..]));
        form.set(b"Fields", notes);
        kept.set(b"AcroForm", Object::Dict(form));
    }
    kept.set(b"OCProperties", catalog_has(b"OCProperties"));
    let mut making = Making {
        file,
        from,
        to: Single::default(),
        places: Vec::new(),
        seen: HashSet::from([leaf.number, tree, root]),
        next: Vec::new(),
    };
    making.to.own().extend(b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n");
    let one = Object::Array(vec![Object::Ref(leaf.number, leaf.generation)]);
    let above = dict(vec![
        ("Type", name("Pages")),
        ("Count", Object::Int(1)),
        ("Kids", one),
    ]);
    making.put(tree, 0, Object::Dict(above), true);
    making.put(root, 0, Object::Dict(kept), false);
    making.put(leaf.number, leaf.generation, Object::Dict(page), false);
    while let Some(number) = making.next.pop() {
        // Without one of them it would be another page.
        if making.places.len() >= MANY {
            return Ok(Err(Lost::Memory));
        }
        making.add(number)?;
    }
    Ok(making.finish(root).ok_or(Lost::Memory))
}

fn dict(all: Vec<(&str, Object)>) -> Dict {
    Dict(all.into_iter().map(|(n, o)| (n.into(), o)).collect())
}

fn name(name: &str) -> Object {
    Object::Name(name.into())
}

impl Making<'_> {
    fn add(&mut self, number: u32) -> Result<(), Fault> {
        let Some(thing) = self.file.thing(self.from, number)? else {
            return Ok(());
        };
        let (generation, mut object) = (thing.generation, thing.object.clone());
        let kind = thing.object.dict().map(|d| d.get(b"Type"));
        let is_way = [
            &b"Page"[..],
            b"Pages",
            b"Catalog",
            b"StructTreeRoot",
            b"StructElem",
        ];
        if kind
            .and_then(Object::name)
            .is_some_and(|kind| is_way.contains(&kind))
        {
            return Ok(());
        }
        let Some(start) = thing.stream else {
            self.put(number, generation, object, false);
            return Ok(());
        };
        let Object::Dict(dict) = &mut object else {
            return Ok(());
        };
        // What it shows is in another file.
        if dict.has(b"F") {
            return Ok(());
        }
        let length = self.file.length(self.from, &thing)?;
        let rest = self.file.size.saturating_sub(start);
        let said = || {
            dict.get(b"Length")
                .int()
                .and_then(|n| u64::try_from(n).ok())
        };
        let length = length.or_else(said).unwrap_or(rest).min(rest);
        dict.set(b"Length", Object::Int(length as i64));
        self.begin(number, generation, object, false);
        self.to.own().extend(b"\nstream\n");
        self.to.there(start, length);
        self.to.own().extend(b"\nendstream\nendobj\n");
        Ok(())
    }

    fn put(&mut self, number: u32, generation: u16, object: Object, is_tree: bool) {
        self.begin(number, generation, object, is_tree);
        self.to.own().extend(b"\nendobj\n");
    }

    fn begin(&mut self, number: u32, generation: u16, mut object: Object, is_tree: bool) {
        if !is_tree {
            leave_out(&mut object);
        }
        refer(&object, &mut |n| {
            if self.seen.insert(n) {
                self.next.push(n);
            }
        });
        if let (Some(lock), Some(key)) = (&self.file.lock, &self.file.key) {
            if lock.texts != Method::None {
                object.texts(&mut |text| key.close(lock.texts, number, generation, text));
            }
        }
        self.places.push((number, generation, self.to.end()));
        let to = self.to.own();
        to.extend(format!("{number} {generation} obj\n").as_bytes());
        object.write(to);
    }

    fn finish(mut self, root: u32) -> Option<Single> {
        let table = self.to.end();
        self.places.sort_unstable();
        let mut end = b"xref\n0 1\n0000000000 65535 f \n".to_vec();
        for (number, generation, at) in &self.places {
            let entry = format!("{number} 1\n{at:010} {generation:05} n \n");
            end.extend(entry.as_bytes());
        }
        let mut trailer = Dict::default();
        for key in [&b"ID"[..], b"Encrypt"] {
            if self.file.guarded.has(key) {
                trailer.set(key, self.file.guarded.get(key).clone());
            }
        }
        trailer.set(b"Size", Object::Int(i64::from(root) + 1));
        trailer.set(b"Root", Object::Ref(root, 0));
        end.extend(b"trailer\n");
        Object::Dict(trailer).write(&mut end);
        end.extend(format!("\nstartxref\n{table}\n%%EOF\n").as_bytes());
        self.to.own().extend(end);
        self.to.size = self.to.end();
        (self.to.size <= LONG).then_some(self.to)
    }
}

/// Takes that out of everything that says what it is. In others these may be names somebody gave.
fn leave_out(object: &mut Object) {
    match object {
        Object::Array(all) => all.iter_mut().for_each(leave_out),
        Object::Dict(dict) => {
            let has_name = |key: &[u8]| dict.get(key).name().is_some();
            let is_one = has_name(b"Type")
                || has_name(b"Subtype")
                || has_name(b"FT")
                || dict.get(b"T").text().is_some();
            dict.0.retain(|(key, value)| {
                *value != Object::Null && !(is_one && LEFT_OUT.contains(&&key[..]))
            });
            dict.0.iter_mut().for_each(|(_, value)| leave_out(value));
        }
        _ => {}
    }
}

fn refer(object: &Object, to: &mut impl FnMut(u32)) {
    match object {
        Object::Ref(number, _) => to(*number),
        Object::Array(all) => all.iter().for_each(|o| refer(o, to)),
        Object::Dict(dict) => dict.0.iter().for_each(|(_, o)| refer(o, to)),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_is_found_in_its_piece() {
        let mut single = Single::default();
        single.own().extend(b"abc");
        single.there(1_000, 50);
        single.there(2_000, 0);
        single.own().extend(b"xy");
        assert!(matches!(single.find(2), Some((Piece::Own(_), 2))));
        assert!(matches!(single.find(3), Some((Piece::There(1_000, 50), 0))));
        assert!(matches!(
            single.find(52),
            Some((Piece::There(1_000, 50), 49))
        ));
        assert!(matches!(single.find(54), Some((Piece::Own(_), 1))));
        assert_eq!(single.end(), 55);
    }

    #[test]
    fn what_acts_is_left_out_but_not_a_name_that_somebody_gave() {
        let read = |text: &str| {
            let mut object = crate::object::Reader::new(text.as_bytes(), 0, true)
                .object()
                .unwrap();
            leave_out(&mut object);
            let mut to = Vec::new();
            object.write(&mut to);
            String::from_utf8(to).unwrap()
        };
        assert_eq!(
            read("<</Font <</A 1 0 R /AA 2 0 R>>>>"),
            "<</Font <</A 1 0 R/AA 2 0 R>>>>"
        );
        assert_eq!(
            read("<</XObject <</Fields 1 0 R /A 2 0 R>>>>"),
            "<</XObject <</Fields 1 0 R/A 2 0 R>>>>"
        );
        assert_eq!(
            read("<</Subtype /Link /A <</S /URI>>>>"),
            "<</Subtype /Link>>"
        );
        assert_eq!(
            read("[<</T <41> /Kids [1 0 R] /V 3>>]"),
            "[<</T <41>/V 3>> ]"
        );
    }
}
