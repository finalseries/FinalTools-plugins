//! Taking a stretch out of the blocks of a document, putting blocks in, and finding the way through them.

use std::rc::Rc;

use super::model::*;
use super::xml::El;

/// A place in the text: the way to a paragraph, and how many places into it. The way is the number of a block, in a
/// table followed by those of the row and the cell, and so on inside.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Pos {
    pub path: Vec<usize>,
    pub at: usize,
}

impl Pos {
    pub fn new(path: &[usize], at: usize) -> Pos {
        Pos {
            path: path.into(),
            at,
        }
    }
}

pub fn empty_props() -> Rc<El> {
    Rc::new(El::new("w:pPr"))
}

/// The paragraphs in the order they are read.
pub fn paths(blocks: &[Rc<Block>]) -> Vec<Vec<usize>> {
    let mut out = Vec::new();
    visit(blocks, |path, _| out.push(path.to_vec()));
    out
}

pub(super) fn visit(blocks: &[Rc<Block>], mut see: impl FnMut(&[usize], &Par)) {
    fn each(blocks: &[Rc<Block>], path: &mut Vec<usize>, see: &mut impl FnMut(&[usize], &Par)) {
        for (i, block) in blocks.iter().enumerate() {
            path.push(i);
            match &**block {
                Block::Par(par) => see(path, par),
                Block::Held(held) => each(&held.blocks, path, see),
                Block::Table(table) => {
                    for (r, row) in table.rows.iter().enumerate() {
                        for (c, cell) in row.cells.iter().enumerate() {
                            path.extend([r, c]);
                            each(&cell.blocks, path, see);
                            path.truncate(path.len() - 2);
                        }
                    }
                }
                Block::Raw(_) => {}
            }
            path.pop();
        }
    }
    each(blocks, &mut Vec::new(), &mut see);
}

pub fn par<'a>(blocks: &'a [Rc<Block>], path: &[usize]) -> Option<&'a Par> {
    let (&i, rest) = path.split_first()?;
    match &**blocks.get(i)? {
        Block::Par(par) if rest.is_empty() => Some(par),
        Block::Held(held) => par(&held.blocks, rest),
        Block::Table(table) => {
            let [r, c, rest @ ..] = rest else { return None };
            par(&table.rows.get(*r)?.cells.get(*c)?.blocks, rest)
        }
        _ => None,
    }
}

/// The table around a paragraph, the innermost: the way to it, and the row and the cell.
pub fn table<'a>(
    blocks: &'a [Rc<Block>],
    path: &[usize],
) -> Option<(Vec<usize>, &'a Table, usize, usize)> {
    fn each<'a>(
        blocks: &'a [Rc<Block>],
        path: &[usize],
        done: usize,
        whole: &[usize],
    ) -> Option<(Vec<usize>, &'a Table, usize, usize)> {
        let (&i, rest) = path.split_first()?;
        match &**blocks.get(i)? {
            Block::Held(held) => each(&held.blocks, rest, done + 1, whole),
            Block::Table(table) => {
                let [r, c, rest @ ..] = rest else { return None };
                let cell = table.rows.get(*r)?.cells.get(*c)?;
                each(&cell.blocks, rest, done + 3, whole)
                    .or_else(|| Some((whole[..=done].to_vec(), table, *r, *c)))
            }
            _ => None,
        }
    }
    each(blocks, path, 0, path)
}

/// The blocks a paragraph is among.
pub fn among<'a>(blocks: &'a [Rc<Block>], path: &[usize]) -> Option<&'a [Rc<Block>]> {
    let (&i, rest) = path.split_first()?;
    if rest.is_empty() {
        return Some(blocks);
    }
    match &**blocks.get(i)? {
        Block::Held(held) => among(&held.blocks, rest),
        Block::Table(table) => {
            let [r, c, rest @ ..] = rest else { return None };
            among(&table.rows.get(*r)?.cells.get(*c)?.blocks, rest)
        }
        _ => None,
    }
}

/// Changes all paragraphs.
pub fn each_par(blocks: &mut [Rc<Block>], change: &mut dyn FnMut(&mut Par)) {
    for block in blocks {
        match Rc::make_mut(block) {
            Block::Par(par) => {
                par.src = None;
                change(par);
            }
            Block::Held(held) => {
                held.src = None;
                each_par(&mut held.blocks, change);
            }
            Block::Table(table) => {
                for (r, c) in cells(table) {
                    if let Some(cell) = cell(table, r, c) {
                        each_par(&mut cell.blocks, change);
                    }
                }
            }
            Block::Raw(_) => {}
        }
    }
}

/// The blocks a paragraph is among, to change them. What is on the way there no longer is as it was in the file.
pub fn siblings<'a>(blocks: &'a mut Blocks, path: &[usize]) -> Option<&'a mut Blocks> {
    let (&i, rest) = path.split_first()?;
    if rest.is_empty() {
        return Some(blocks);
    }
    match Rc::make_mut(blocks.get_mut(i)?) {
        Block::Held(held) => {
            held.src = None;
            siblings(&mut held.blocks, rest)
        }
        Block::Table(table) => {
            let [r, c, rest @ ..] = rest else { return None };
            siblings(&mut cell(table, *r, *c)?.blocks, rest)
        }
        _ => None,
    }
}

pub fn cell(table: &mut Table, r: usize, c: usize) -> Option<&mut Cell> {
    table.src = None;
    let row = Rc::make_mut(table.rows.get_mut(r)?);
    row.src = None;
    let cell = Rc::make_mut(row.cells.get_mut(c)?);
    cell.src = None;
    Some(cell)
}

pub fn par_mut<'a>(blocks: &'a mut Blocks, path: &[usize]) -> Option<&'a mut Par> {
    let &last = path.last()?;
    match Rc::make_mut(siblings(blocks, path)?.get_mut(last)?) {
        Block::Par(par) => {
            par.src = None;
            Some(par)
        }
        _ => None,
    }
}

pub fn table_mut<'a>(blocks: &'a mut Blocks, path: &[usize]) -> Option<&'a mut Table> {
    let &last = path.last()?;
    match Rc::make_mut(siblings(blocks, path)?.get_mut(last)?) {
        Block::Table(table) => {
            table.src = None;
            Some(table)
        }
        _ => None,
    }
}

impl Par {
    /// Parts the pieces at a place, and gives the number of the first piece with a width after it. Marks that stand
    /// there are before that.
    pub fn split(&mut self, at: usize) -> usize {
        let mut seen = 0;
        for i in 0..self.items.len() {
            let len = self.items[i].what.len();
            if len > 0 && seen == at {
                return i;
            }
            if seen + len > at {
                let What::Text(text) = &mut self.items[i].what else {
                    return i;
                };
                let byte = text
                    .char_indices()
                    .nth(at - seen)
                    .map_or(text.len(), |c| c.0);
                let rest = text.split_off(byte);
                let mut item = self.items[i].clone();
                item.what = What::Text(rest);
                self.items.insert(i + 1, item);
                return i + 1;
            }
            seen += len;
        }
        self.items.len()
    }

    /// The number of the piece that new text at a place comes before: next to what it was typed after.
    pub fn slot(&mut self, at: usize) -> usize {
        let end = self.split(at);
        let mut i = end;
        while i > 0 && self.items[i - 1].what.len() == 0 {
            i -= 1;
        }
        // Not inside a field that ends here: what is there is written anew by Word.
        while i < end {
            let What::Mark(mark) = &self.items[i].what else {
                break;
            };
            if !matches!(mark.kind, Pair::FieldEnd | Pair::End(_) | Pair::None) {
                break;
            }
            i += 1;
        }
        i
    }

    /// The marks that stand at a place.
    pub fn marks(&mut self, at: usize) -> Vec<Rc<Mark>> {
        let end = self.split(at);
        let before = self.items[..end].iter().rev();
        let marks = before.map_while(|i| match &i.what {
            What::Mark(m) => Some(m.clone()),
            _ => None,
        });
        marks.collect()
    }

    /// Puts marks back that were taken out behind a place, after those of `before`, which stood there already.
    pub fn restore(&mut self, at: usize, left: Vec<Item>, before: &[Rc<Mark>]) {
        let end = self.split(at);
        let (_, within) = self.typed(at);
        let here = self.items[..end].iter().rev();
        let after = here
            .take_while(|i| i.what.len() == 0)
            .take_while(
                |i| !matches!(&i.what, What::Mark(m) if before.iter().any(|b| Rc::ptr_eq(b, m))),
            )
            .count();
        let left = left.into_iter().map(|mut item| {
            item.within.clone_from(&within);
            item
        });
        self.items.splice(end - after..end - after, left);
    }

    /// Takes out what is between two places. Marks at either end stay, and so do those whose other half stays.
    pub fn cut(&mut self, from: usize, to: usize, gone: &mut Vec<Item>) {
        if from >= to {
            return;
        }
        let a = self.split(from);
        self.split(to);
        // The last piece with a width before `to`.
        let (mut seen, mut b) = (0, a);
        for (i, item) in self.items.iter().enumerate() {
            seen += item.what.len();
            if i >= a && item.what.len() > 0 && seen <= to {
                b = i + 1;
            }
        }
        gone.extend(self.items.drain(a..b));
        self.hollow(a);
    }

    /// Takes a field away that shows nothing since what was before the piece `at` is gone. One that never showed
    /// anything stays: Word has not worked it out yet.
    fn hollow(&mut self, at: usize) {
        use Pair::{FieldBegin, FieldEnd, FieldPart, FieldShows};
        // Marks of another sort may stand between those of the field. They stay.
        let kind = |k: usize| match self.items.get(k).map(|i| &i.what) {
            Some(What::Mark(m)) => match m.kind {
                FieldBegin | FieldPart | FieldShows | FieldEnd => Some(Some(&m.kind)),
                _ => Some(None),
            },
            _ => None,
        };
        let other = |k: &usize| kind(*k) == Some(None);
        let Some(end) = (at..).find(|k| !other(k)) else {
            return;
        };
        let shows = (0..end).rev().find(|k| !other(k));
        let Some(shows) = shows.filter(|k| kind(*k) == Some(Some(&FieldShows))) else {
            return;
        };
        let begin = (0..shows)
            .rev()
            .find(|k| !other(k) && kind(*k) != Some(Some(&FieldPart)));
        let begin = begin.filter(|k| kind(*k) == Some(Some(&FieldBegin)));
        let (Some(begin), Some(Some(&FieldEnd))) = (begin, kind(end)) else {
            return;
        };
        let gone: Vec<bool> = (begin..=end).map(|k| !other(&k)).collect();
        let mut gone = std::iter::repeat_n(false, begin).chain(gone);
        self.items.retain(|_| !gone.next().unwrap_or(false));
        // It may have been all that another one around it showed.
        self.hollow(begin);
    }

    /// Takes the fields away that show nothing since something was taken out: those of these marks ([`emptied`]).
    pub fn hollow_all(&mut self, marks: &[Rc<Mark>]) {
        for mark in marks {
            let is = |i: &Item| matches!(&i.what, What::Mark(m) if Rc::ptr_eq(m, mark));
            if let Some(at) = self.items.iter().position(is) {
                self.hollow(at + usize::from(mark.kind == Pair::FieldShows));
            }
        }
    }

    /// Joins pieces that are alike.
    pub fn tidy(&mut self) {
        let mut out: Vec<Item> = Vec::with_capacity(self.items.len());
        for item in self.items.drain(..) {
            if let (What::Text(new), Some(last)) = (&item.what, out.last_mut()) {
                let same = last.look == item.look
                    && last.within.len() == item.within.len()
                    && last
                        .within
                        .iter()
                        .zip(&item.within)
                        .all(|(a, b)| Rc::ptr_eq(a, b));
                if let (What::Text(old), true) = (&mut last.what, same) {
                    old.push_str(new);
                    continue;
                }
            }
            if !matches!(&item.what, What::Text(t) if t.is_empty()) {
                out.push(item);
            }
        }
        self.items = out;
    }

    /// The look and the surroundings that text typed at a place has.
    pub fn typed(&mut self, at: usize) -> (Rc<El>, Vec<Rc<Wrap>>) {
        let i = self.slot(at);
        let wide = |i: &&Item| i.what.len() > 0;
        let before = self.items[..i].iter().rev().find(wide);
        let after = self.items[i..].iter().find(wide);
        let mut within = Vec::new();
        if let (Some(a), Some(b)) = (before, after) {
            // Only where both sides are in it: a link ends where it ends.
            let same = a
                .within
                .iter()
                .zip(&b.within)
                .take_while(|(a, b)| Rc::ptr_eq(a, b));
            within = same.map(|(a, _)| a.clone()).collect();
        }
        let look = before.or(after).map(|i| i.look.clone());
        let look = look.unwrap_or_else(|| {
            // An empty paragraph has the look on its mark.
            let mut look = El::new("w:rPr");
            if let Some(mark) = self.props.find("w:rPr") {
                look.kids = mark.kids.clone();
                look.remove("w:ins");
                look.remove("w:del");
                look.remove("w:rPrChange");
            }
            Rc::new(look)
        });
        (look, within)
    }
}

/// The marks among pieces that were taken out where a field lost words it showed, while its other half was not there.
pub fn emptied(gone: &[Item]) -> Vec<Rc<Mark>> {
    let (mut out, mut open) = (Vec::new(), Vec::new());
    let mut words = 0;
    for item in gone {
        words += item.what.len();
        let What::Mark(mark) = &item.what else {
            continue;
        };
        match mark.kind {
            Pair::FieldBegin => open.push((None, 0)),
            Pair::FieldShows => {
                if let Some(last) = open.last_mut() {
                    *last = (Some(mark), words);
                }
            }
            // It began before all of this.
            Pair::FieldEnd if open.pop().is_none() && words > 0 => out.push(mark.clone()),
            _ => {}
        }
    }
    let shows = open.into_iter().rev().filter(|o| words > o.1);
    out.extend(shows.filter_map(|o| o.0.cloned()));
    out
}

/// Of the marks among pieces that were taken out, those that have to stay.
pub fn orphans(gone: Vec<Item>) -> Vec<Item> {
    let stay = stay(&gone);
    let kept = gone.into_iter().zip(stay).filter(|(_, stay)| *stay);
    // Alone, without what was around them.
    kept.map(|(mut item, _)| {
        item.within.clear();
        item
    })
    .collect()
}

/// The marks that are of each other, by their numbers: both halves of one, or all parts of a field.
pub fn pairs<'a>(marks: impl Iterator<Item = &'a Item>) -> Vec<Vec<usize>> {
    let mut all: Vec<Vec<usize>> = Vec::new();
    let (mut begun, mut fields) = (std::collections::HashMap::new(), Vec::new());
    for (i, item) in marks.enumerate() {
        let What::Mark(mark) = &item.what else {
            continue;
        };
        let of = match &mark.kind {
            Pair::Begin(id) => {
                begun.insert(id, all.len());
                None
            }
            Pair::FieldBegin => {
                fields.push(all.len());
                None
            }
            Pair::End(id) => begun.remove(id),
            Pair::FieldPart | Pair::FieldShows => fields.last().copied(),
            Pair::FieldEnd => fields.pop(),
            _ => continue,
        };
        match of {
            Some(of) => all[of].push(i),
            None => all.push(vec![i]),
        }
    }
    all
}

/// Which of the pieces that were taken out have to stay: marks whose other half is elsewhere.
pub fn stay(gone: &[Item]) -> Vec<bool> {
    let kinds: Vec<Option<Pair>> = gone
        .iter()
        .map(|i| match &i.what {
            What::Mark(m) => Some(m.kind.clone()),
            _ => None,
        })
        .collect();
    let mut keep: Vec<bool> = kinds
        .iter()
        .map(|k| k.as_ref().is_some_and(|k| *k != Pair::None))
        .collect();
    let (mut begun, mut fields) = (std::collections::HashMap::new(), Vec::new());
    for (i, kind) in kinds.iter().enumerate() {
        match kind {
            Some(Pair::Begin(id)) => {
                begun.insert(id.clone(), i);
            }
            Some(Pair::End(id)) => {
                if let Some(&begin) = begun.get(id) {
                    (keep[begin], keep[i]) = (false, false);
                }
            }
            Some(Pair::FieldBegin) => fields.push(i),
            Some(Pair::FieldEnd) => {
                if let Some(begin) = fields.pop() {
                    for (k, kind) in kinds.iter().enumerate().take(i + 1).skip(begin) {
                        let part = matches!(
                            kind,
                            Some(
                                Pair::FieldBegin
                                    | Pair::FieldPart
                                    | Pair::FieldShows
                                    | Pair::FieldEnd
                            )
                        );
                        keep[k] &= !part;
                    }
                }
            }
            _ => {}
        }
    }
    keep
}

/// All pieces of a block, for what is in it besides words.
pub fn pieces(block: &Block, out: &mut Vec<Item>) {
    match block {
        Block::Par(par) => out.extend(par.items.iter().cloned()),
        Block::Held(held) => held.blocks.iter().for_each(|b| pieces(b, out)),
        Block::Table(table) => {
            let cells = table.rows.iter().flat_map(|r| &r.cells);
            cells.for_each(|c| c.blocks.iter().for_each(|b| pieces(b, out)));
        }
        Block::Raw(_) => {}
    }
}

/// Leaves one empty paragraph of what a cell or a control has from `first` on.
fn clear(blocks: &mut Blocks, gone: &mut Vec<Item>) {
    blocks.iter().for_each(|b| pieces(b, gone));
    let props = blocks.iter().find_map(|b| match &**b {
        Block::Par(par) => Some(par.props.clone()),
        _ => None,
    });
    *blocks = vec![Rc::new(Block::Par(Par::new(
        props.unwrap_or_else(empty_props),
    )))];
}

fn drop_blocks(blocks: &mut Blocks, range: std::ops::Range<usize>, gone: &mut Vec<Item>) {
    for block in blocks.drain(range) {
        pieces(&block, gone);
    }
}

/// Takes out all that comes after a place, or before it.
fn trim(blocks: &mut Blocks, pos: (&[usize], usize), after: bool, gone: &mut Vec<Item>) {
    let Some((&i, rest)) = pos.0.split_first() else {
        return;
    };
    if i >= blocks.len() {
        return;
    }
    match Rc::make_mut(&mut blocks[i]) {
        Block::Par(par) => {
            par.src = None;
            let len = par.len();
            let (a, b) = if after { (pos.1, len) } else { (0, pos.1) };
            par.cut(a, b, gone);
        }
        Block::Held(held) => {
            held.src = None;
            trim_all(&mut held.blocks, (rest, pos.1), after, gone);
        }
        Block::Table(table) => {
            let [r, c, rest @ ..] = rest else { return };
            for (y, x) in cells(table) {
                let (this, there) = ((y, x), (*r, *c));
                let Some(cell) = (this == there || (this > there) == after)
                    .then(|| cell(table, y, x))
                    .flatten()
                else {
                    continue;
                };
                if this == there {
                    trim_cell(&mut cell.blocks, (rest, pos.1), after, gone);
                } else {
                    clear(&mut cell.blocks, gone);
                }
            }
        }
        Block::Raw(_) => {}
    }
}

/// As [`trim`], with the blocks beside the one the place is in. What is gone is in the order it was.
fn trim_all(blocks: &mut Blocks, pos: (&[usize], usize), after: bool, gone: &mut Vec<Item>) {
    let mut own = Vec::new();
    trim(blocks, pos, after, &mut own);
    let k = pos.0.first().copied().unwrap_or(0);
    let len = blocks.len();
    if after {
        gone.append(&mut own);
        drop_blocks(blocks, (k + 1).min(len)..len, gone);
    } else {
        drop_blocks(blocks, 0..k.min(len), gone);
        gone.append(&mut own);
    }
}

fn trim_cell(blocks: &mut Blocks, pos: (&[usize], usize), after: bool, gone: &mut Vec<Item>) {
    trim_all(blocks, pos, after, gone);
    close(blocks);
}

/// A cell ends with a paragraph, or Word does not open the file.
pub(super) fn close(blocks: &mut Blocks) {
    if !matches!(blocks.last().map(|b| &**b), Some(Block::Par(_))) {
        blocks.push(Rc::new(Block::Par(Par::new(empty_props()))));
    }
}

fn cells(table: &Table) -> Vec<(usize, usize)> {
    let rows = table.rows.iter().enumerate();
    rows.flat_map(|(r, row)| (0..row.cells.len()).map(move |c| (r, c)))
        .collect()
}

/// Takes out what is between two places. A table stays unless it is wholly between them.
pub fn remove(
    blocks: &mut Blocks,
    a: (&[usize], usize),
    b: (&[usize], usize),
    gone: &mut Vec<Item>,
) {
    let (Some((&i, in_a)), Some((&j, in_b))) = (a.0.split_first(), b.0.split_first()) else {
        return;
    };
    if i.max(j) >= blocks.len() {
        return;
    }
    if i == j {
        match Rc::make_mut(&mut blocks[i]) {
            Block::Par(par) => {
                par.src = None;
                par.cut(a.1, b.1, gone);
            }
            Block::Held(held) => {
                held.src = None;
                remove(&mut held.blocks, (in_a, a.1), (in_b, b.1), gone);
            }
            Block::Table(table) => {
                let ([r1, c1, in_a @ ..], [r2, c2, in_b @ ..]) = (in_a, in_b) else {
                    return;
                };
                let (from, to) = ((*r1, *c1), (*r2, *c2));
                if from == to {
                    // Check the physical cell before cell() invalidates the table and row sources.
                    if table.rows.get(*r1).is_none_or(|row| *c1 >= row.cells.len()) {
                        return;
                    }
                    if let Some(cell) = cell(table, *r1, *c1) {
                        remove(&mut cell.blocks, (in_a, a.1), (in_b, b.1), gone);
                        close(&mut cell.blocks);
                    }
                    return;
                }
                for (y, x) in cells(table) {
                    if (y, x) < from || (y, x) > to {
                        continue;
                    }
                    let Some(cell) = cell(table, y, x) else {
                        continue;
                    };
                    if (y, x) == from {
                        trim_cell(&mut cell.blocks, (in_a, a.1), true, gone);
                    } else if (y, x) == to {
                        trim_cell(&mut cell.blocks, (in_b, b.1), false, gone);
                    } else {
                        clear(&mut cell.blocks, gone);
                    }
                }
            }
            Block::Raw(_) => {}
        }
        return;
    }
    trim(blocks, (&[&[i], in_a].concat(), a.1), true, gone);
    let middle = gone.len();
    trim(blocks, (&[&[j], in_b].concat(), b.1), false, gone);
    let last = gone.split_off(middle);
    drop_blocks(blocks, i + 1..j, gone);
    gone.extend(last);
    join(blocks, i);
}

/// Makes a paragraph and the one after it one.
pub fn join(blocks: &mut Blocks, i: usize) -> bool {
    let next = blocks.get(i + 1).map(|b| &**b);
    let (Some(Block::Par(_)), Some(Block::Par(next))) = (blocks.get(i).map(|b| &**b), next) else {
        return false;
    };
    let next = next.clone();
    blocks.remove(i + 1);
    let Block::Par(par) = Rc::make_mut(&mut blocks[i]) else {
        return false;
    };
    par.src = None;
    let section = next.section().or(par.section()).cloned();
    if par.len() == 0 {
        par.props = next.props.clone();
    }
    if par.section() != section.as_ref() {
        let props = Rc::make_mut(&mut par.props);
        props.remove("w:sectPr");
        if let Some(section) = section {
            props.put(section, super::styles::PAR);
        }
    }
    let seam = par.items.len();
    par.items.extend(next.items);
    par.hollow(seam);
    par.tidy();
    true
}

/// A copy of what is between two places. Bookmarks and comments are of one place only and are not copied.
pub fn slice(blocks: &[Rc<Block>], a: (&[usize], usize), b: (&[usize], usize)) -> Blocks {
    let (Some((&i, in_a)), Some((&j, in_b))) = (a.0.split_first(), b.0.split_first()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (k, block) in blocks.iter().enumerate().take(j + 1).skip(i) {
        let from = (k == i).then_some((in_a, a.1));
        let to = (k == j).then_some((in_b, b.1));
        match &**block {
            Block::Par(par) => {
                let mut par = par.clone();
                par.src = None;
                par.attrs.clear();
                let len = par.len();
                let (from, to) = (from.map_or(0, |f| f.1), to.map_or(len, |t| t.1));
                let mut gone = Vec::new();
                par.cut(to, len, &mut gone);
                par.cut(0, from, &mut gone);
                loose(&mut par);
                out.push(Rc::new(Block::Par(par)));
            }
            Block::Held(held) => {
                let last = paths(&held.blocks).pop().unwrap_or_default();
                // The first block, however deep, and all of it.
                let (mut first, mut inside) = (vec![0], &held.blocks);
                while let Some(Block::Held(held)) = inside.first().map(|b| &**b) {
                    first.push(0);
                    inside = &held.blocks;
                }
                let from = from.unwrap_or((&first, 0));
                let to = to.unwrap_or((&last, usize::MAX));
                out.extend(slice(&held.blocks, from, to));
            }
            Block::Table(table) => {
                let row = |p: (&[usize], usize)| p.0.first().copied();
                let first = from.and_then(row).unwrap_or(0);
                let last = to.and_then(row).unwrap_or(table.rows.len());
                if let (Some((pa, at)), Some((pb, bt))) = (from, to) {
                    if let ([r1, c1, in_a @ ..], [r2, c2, in_b @ ..]) = (pa, pb) {
                        if (r1, c1) == (r2, c2) {
                            let cell = &table.rows[*r1].cells[*c1];
                            out.extend(slice(&cell.blocks, (in_a, at), (in_b, bt)));
                            continue;
                        }
                    }
                }
                let mut part = table.clone();
                let mut gone = Vec::new();
                for (y, x) in cells(table) {
                    // Cells that are only in the same rows are copied empty.
                    let place = |p: Option<(&[usize], usize)>| match p?.0 {
                        [r, c, ..] => Some((*r, *c)),
                        _ => None,
                    };
                    let (a, b) = (place(from), place(to));
                    let out = a.is_some_and(|a| (y, x) < a) || b.is_some_and(|b| (y, x) > b);
                    let ends = [(b, to, true), (a, from, false)];
                    let ends = ends.into_iter().filter(|e| e.0 == Some((y, x)));
                    let ends: Vec<_> = ends.collect();
                    if !out && ends.is_empty() || !(first..=last).contains(&y) {
                        continue;
                    }
                    let Some(cell) = cell(&mut part, y, x) else {
                        continue;
                    };
                    if out {
                        clear(&mut cell.blocks, &mut gone);
                    }
                    for (_, end, after) in ends {
                        if let Some((path, at)) = end {
                            trim_cell(&mut cell.blocks, (&path[2..], at), after, &mut gone);
                        }
                    }
                }
                if first > 0 || last + 1 < table.rows.len() {
                    part.src = None;
                    part.rows = part.rows.drain(..).take(last + 1).skip(first).collect();
                }
                out.push(loosen(&Rc::new(Block::Table(part))));
            }
            Block::Raw(_) => {}
        }
    }
    out
}

/// As [`loose`], for all paragraphs in a block. What stands between rows and cells may only be once as well.
fn loosen(block: &Rc<Block>) -> Rc<Block> {
    let mut block = block.clone();
    match Rc::make_mut(&mut block) {
        Block::Par(par) => {
            par.src = None;
            par.attrs.clear();
            loose(par);
        }
        Block::Held(held) => {
            held.src = None;
            held.blocks.iter_mut().for_each(|b| *b = loosen(b));
        }
        Block::Table(table) => {
            for (r, c) in cells(table) {
                if let Some(cell) = cell(table, r, c) {
                    cell.lead.clear();
                    // The number of a content control is there once as well.
                    let bare = |b: &Rc<Block>| match &**b {
                        Block::Held(held) => held.blocks.iter().map(loosen).collect(),
                        _ => vec![loosen(b)],
                    };
                    cell.blocks = cell.blocks.iter().flat_map(bare).collect();
                    close(&mut cell.blocks);
                }
            }
            table.tail.clear();
            for row in &mut table.rows {
                let row = Rc::make_mut(row);
                row.lead.clear();
                row.tail.clear();
                row.attrs.clear();
            }
        }
        Block::Raw(_) => {}
    }
    block
}

/// Takes away what may only be once in a document, and halves of what comes in two.
fn loose(par: &mut Par) {
    let half: Vec<Item> = orphans(par.items.clone());
    par.items.retain(|item| match &item.what {
        What::Mark(m) => {
            let field = matches!(
                m.kind,
                Pair::FieldBegin | Pair::FieldPart | Pair::FieldShows | Pair::FieldEnd
            );
            field
                && !half
                    .iter()
                    .any(|h| matches!(&h.what, What::Mark(h) if Rc::ptr_eq(h, m)))
        }
        _ => true,
    });
    for item in &mut par.items {
        item.within
            .retain(|w| matches!(w.kind, Within::Link { .. }));
    }
    if par.section().is_some() {
        Rc::make_mut(&mut par.props).remove("w:sectPr");
    }
}
