//! The pages of a file, one after another. Whatever is wrong with one is its own: the others are there all the same.

use std::collections::HashSet;
use std::rc::Rc;

use safe_read::source::Fault;

use crate::file::{Bytes, File, Thing};
use crate::object::{Dict, Object};
use crate::part::{Lost, Page, PAGES, POINTS};

/// How deep the tree of them may be.
const DEEP: usize = 64;
/// What a page has from those it is in, unless it says so itself.
const PASSED_ON: [&[u8]; 4] = [b"Resources", b"MediaBox", b"CropBox", b"Rotate"];

pub struct Leaf {
    pub number: u32,
    pub generation: u16,
    /// What it has from above.
    pub above: Rc<Dict>,
    pub is: Page,
}

struct Level {
    kids: Rc<[Object]>,
    next: usize,
    above: Rc<Dict>,
}

/// Where it is on its way through them.
pub struct Walk {
    levels: Vec<Level>,
    seen: HashSet<u32>,
    pub leaves: Vec<Leaf>,
    /// How many there are, by what the file says.
    pub said: Option<u64>,
    /// Something is missing.
    pub is_damaged: bool,
    /// Its tree is lost: they were found one by one.
    is_loose: bool,
    pub is_done: bool,
}

impl Walk {
    pub fn new(file: &mut File, from: &mut dyn Bytes) -> Result<Walk, Fault> {
        let root = file.catalog(from)?.map(|c| c.get(b"Pages").clone());
        let mut walk = Walk {
            levels: Vec::new(),
            seen: HashSet::new(),
            leaves: Vec::new(),
            said: None,
            is_damaged: false,
            is_loose: false,
            is_done: false,
        };
        if let Some(root) = root {
            let is = file.follow(from, &root)?;
            walk.said = is
                .dict()
                .and_then(|d| u64::try_from(d.get(b"Count").int()?).ok());
            walk.go_down(Rc::new([root]), Rc::default());
        }
        Ok(walk)
    }

    /// Of a file whose tree of pages is lost.
    pub fn loose(file: &File) -> Walk {
        let kids: Rc<[Object]> = file
            .pages()
            .into_iter()
            .map(|n| Object::Ref(n, 0))
            .collect();
        let mut walk = Walk {
            levels: Vec::new(),
            seen: HashSet::new(),
            leaves: Vec::new(),
            said: None,
            is_damaged: true,
            is_loose: true,
            is_done: false,
        };
        walk.go_down(kids, Rc::default());
        walk
    }

    fn go_down(&mut self, kids: Rc<[Object]>, above: Rc<Dict>) {
        self.levels.push(Level {
            kids,
            next: 0,
            above,
        });
    }

    /// How many pages the file has, as far as that can be known.
    pub fn total(&self) -> Option<u64> {
        let seen = self.leaves.len() as u64;
        match (self.is_loose, self.is_done, self.said) {
            (true, ..) => None,
            // There is more than is looked for.
            (_, true, said) if self.leaves.len() == PAGES && !self.levels.is_empty() => {
                said.filter(|n| *n > seen)
            }
            (_, true, _) => Some(seen),
            // It may say anything.
            (_, false, said) => said.filter(|n| *n >= seen && *n < 10_000_000),
        }
    }

    pub fn has_any(&self) -> bool {
        self.leaves.iter().any(|l| matches!(l.is, Page::Size(..)))
    }

    /// Looks at the next one, be it a page or some of them.
    pub fn step(&mut self, file: &mut File, from: &mut dyn Bytes) -> Result<(), Fault> {
        let Some(level) = self.levels.last_mut() else {
            self.is_done = true;
            return Ok(());
        };
        let Some(kid) = level.kids.get(level.next).cloned() else {
            self.levels.pop();
            return Ok(());
        };
        if self.leaves.len() == PAGES {
            self.is_done = true;
            return Ok(());
        }
        level.next += 1;
        let above = level.above.clone();
        let Object::Ref(number, _) = kid else {
            self.lose();
            return Ok(());
        };
        if !self.seen.insert(number) {
            self.lose();
            return Ok(());
        }
        let thing = file.thing(from, number)?;
        let Some((thing, dict)) = thing.as_ref().and_then(|t| Some((t, t.object.dict()?))) else {
            self.lose();
            return Ok(());
        };
        let kids = dict.has(b"Kids").then(|| dict.get(b"Kids").clone());
        if kids.is_none() && !dict.get(b"Type").is(b"Pages") {
            let above = if self.is_loose {
                Rc::new(climb(file, from, dict)?)
            } else {
                above
            };
            let is = measure(file, from, dict, &above)?;
            self.leaves.push(Leaf {
                number,
                generation: thing.generation,
                above,
                is,
            });
            return Ok(());
        }
        let kids = file.follow(from, &kids.unwrap_or(Object::Null))?;
        match kids.array() {
            Some(kids) if self.levels.len() < DEEP => {
                let above = passed_on(&above, dict);
                self.go_down(kids.into(), above);
            }
            _ => self.lose(),
        }
        Ok(())
    }

    fn lose(&mut self) {
        self.is_damaged = true;
        self.leaves.push(Leaf {
            number: 0,
            generation: 0,
            above: Rc::default(),
            is: Page::Lost(Lost::Damaged),
        });
    }
}

fn passed_on(above: &Rc<Dict>, dict: &Dict) -> Rc<Dict> {
    if !PASSED_ON.iter().any(|name| dict.has(name)) {
        return above.clone();
    }
    let mut all = Dict::clone(above);
    for name in PASSED_ON.iter().filter(|n| dict.has(n)) {
        all.set(name, dict.get(name).clone());
    }
    Rc::new(all)
}

/// The same from below, for one that was found without the way to it.
fn climb(file: &mut File, from: &mut dyn Bytes, page: &Dict) -> Result<Dict, Fault> {
    let (mut all, mut at) = (Dict::default(), page.clone());
    for _ in 0..DEEP {
        let Object::Dict(parent) = file.follow(from, at.get(b"Parent"))? else {
            break;
        };
        for name in PASSED_ON {
            if parent.has(name) && !all.has(name) {
                all.set(name, parent.get(name).clone());
            }
        }
        at = parent;
    }
    Ok(all)
}

/// Its own, or what it has from above.
pub fn own<'a>(page: &'a Dict, above: &'a Dict, name: &[u8]) -> &'a Object {
    if page.has(name) {
        page.get(name)
    } else {
        above.get(name)
    }
}

/// How large it is as it is seen: its visible part, turned.
fn measure(
    file: &mut File,
    from: &mut dyn Bytes,
    page: &Dict,
    above: &Dict,
) -> Result<Page, Fault> {
    let mut area = |name: &[u8]| -> Result<Option<[f64; 4]>, Fault> {
        let all = file.follow(from, own(page, above, name))?;
        let Some([a, b, c, d]) = all.array().and_then(|a| <&[Object; 4]>::try_from(a).ok()) else {
            return Ok(None);
        };
        let mut n = [0.0; 4];
        for (to, one) in n.iter_mut().zip([a, b, c, d]) {
            let Some(is) = file.follow(from, one)?.number() else {
                return Ok(None);
            };
            *to = is;
        }
        let [a, b, c, d] = n;
        let area = [a.min(c), b.min(d), a.max(c), b.max(d)];
        Ok(Some(area).filter(|[a, b, c, d]| c > a && d > b))
    };
    // As Windows has it where there is none.
    let media = area(b"MediaBox")?.unwrap_or([0.0, 0.0, 612.0, 792.0]);
    let crop = area(b"CropBox")?.unwrap_or(media);
    let seen = [
        crop[0].max(media[0]),
        crop[1].max(media[1]),
        crop[2].min(media[2]),
        crop[3].min(media[3]),
    ];
    let seen = if seen[2] > seen[0] && seen[3] > seen[1] {
        seen
    } else {
        media
    };
    let unit = file.follow(from, page.get(b"UserUnit"))?.number();
    let unit = unit.filter(|u| *u > 0.0).unwrap_or(1.0);
    let (w, h) = ((seen[2] - seen[0]) * unit, (seen[3] - seen[1]) * unit);
    let turn = file.follow(from, own(page, above, b"Rotate"))?.int();
    let (w, h) = match turn.unwrap_or(0).rem_euclid(180) {
        90 => (h, w),
        _ => (w, h),
    };
    // Numbers of any length can be written, and more than there are cannot be told.
    if !(w.is_finite() && h.is_finite()) {
        return Ok(Page::Lost(Lost::Damaged));
    }
    // What is less than a hundredth of a point over it is over it by how it was counted.
    let is_large = w.max(h) > POINTS + 0.01;
    Ok(if is_large {
        Page::Lost(Lost::Large(w, h))
    } else {
        Page::Size(w, h)
    })
}

/// The page itself.
pub fn page(file: &mut File, from: &mut dyn Bytes, leaf: &Leaf) -> Result<Option<Thing>, Fault> {
    file.thing(from, leaf.number)
}
