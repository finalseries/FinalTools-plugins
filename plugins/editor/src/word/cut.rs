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
    fn each(blocks: &[Rc<Block>], path: &mut Vec<usize>, out: &mut Vec<Vec<usize>>) {
        for (i, block) in blocks.iter().enumerate() {
            path.push(i);
            match &**block {
                Block::Par(_) => out.push(path.clone()),
                Block::Held(held) => each(&held.blocks, path, out),
                Block::Table(table) => {
                    for (r, row) in table.rows.iter().enumerate() {
                        for (c, cell) in row.cells.iter().enumerate() {
                            path.extend([r, c]);
                            each(&cell.blocks, path, out);
                            path.truncate(path.len() - 2);
                        }
                    }
                }
                Block::Raw(_) => {}
            }
            path.pop();
        }
    }
    let mut out = Vec::new();
    each(blocks, &mut Vec::new(), &mut out);
    out
}

pub fn par<'a>(blocks: &'a [Rc<Block>], path: &[usize]) -> Option<&'a Par> {
    let (&i, rest) = path.split_first()?;
    match &**blocks.get(i)? {
        Block::Par(par) if rest.is_empty() => Some(par),
        Block::Held(held) => par_in(&held.blocks, rest),
        Block::Table(table) => {
            let [r, c, rest @ ..] = rest else { return None };
            par_in(&table.rows.get(*r)?.cells.get(*c)?.blocks, rest)
        }
        _ => None,
    }
}

fn par_in<'a>(blocks: &'a [Rc<Block>], path: &[usize]) -> Option<&'a Par> {
    par(blocks, path)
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
    }

    /// Joins pieces that are alike, and takes fields away that show nothing.
    pub fn tidy(&mut self) {
        let mut i = 0;
        while i < self.items.len() {
            let is = |k: usize, kind: Pair| matches!(self.items.get(k).map(|i| &i.what), Some(What::Mark(m)) if m.kind == kind);
            if is(i, Pair::FieldBegin) {
                let mut end = i + 1;
                while is(end, Pair::FieldPart) {
                    end += 1;
                }
                if is(end, Pair::FieldShows) && is(end + 1, Pair::FieldEnd) {
                    self.items.drain(i..end + 2);
                    continue;
                }
            }
            i += 1;
        }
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

/// Of the marks among pieces that were taken out, those that have to stay.
pub fn orphans(gone: Vec<Item>) -> Vec<Item> {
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
    let kept = gone.into_iter().zip(keep).filter(|(_, keep)| *keep);
    // Alone, without what was around them.
    kept.map(|(mut item, _)| {
        item.within.clear();
        item
    })
    .collect()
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
            trim(&mut held.blocks, (rest, pos.1), after, gone);
            let k = rest.first().copied().unwrap_or(0);
            let len = held.blocks.len();
            if after {
                drop_blocks(&mut held.blocks, (k + 1).min(len)..len, gone);
            } else {
                drop_blocks(&mut held.blocks, 0..k.min(len), gone);
            }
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

fn trim_cell(blocks: &mut Blocks, pos: (&[usize], usize), after: bool, gone: &mut Vec<Item>) {
    trim(blocks, pos, after, gone);
    let k = pos.0.first().copied().unwrap_or(0);
    let len = blocks.len();
    if after {
        drop_blocks(blocks, (k + 1).min(len)..len, gone);
    } else {
        drop_blocks(blocks, 0..k.min(len), gone);
    }
    close(blocks);
}

/// A cell ends with a paragraph, or Word does not open the file.
fn close(blocks: &mut Blocks) {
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
                for (y, x) in cells(table) {
                    if (y, x) < from || (y, x) > to {
                        continue;
                    }
                    let Some(cell) = cell(table, y, x) else {
                        continue;
                    };
                    if from == to {
                        remove(&mut cell.blocks, (in_a, a.1), (in_b, b.1), gone);
                        close(&mut cell.blocks);
                    } else if (y, x) == from {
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
    par.items.extend(next.items);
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
                let from = from.unwrap_or((&[0], 0));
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
                if first > 0 || last + 1 < table.rows.len() {
                    part.src = None;
                    part.rows = table
                        .rows
                        .iter()
                        .take(last + 1)
                        .skip(first)
                        .cloned()
                        .collect();
                }
                out.push(loosen(&Rc::new(Block::Table(part))));
            }
            Block::Raw(_) => {}
        }
    }
    out
}

/// As [`loose`], for all paragraphs in a block. One that has nothing of the kind stays as it is.
fn loosen(block: &Rc<Block>) -> Rc<Block> {
    let mut all = Vec::new();
    pieces(block, &mut all);
    if !all.iter().any(|i| matches!(i.what, What::Mark(_))) {
        return block.clone();
    }
    let mut block = block.clone();
    match Rc::make_mut(&mut block) {
        Block::Par(par) => {
            par.src = None;
            loose(par);
        }
        Block::Held(held) => {
            held.src = None;
            held.blocks.iter_mut().for_each(|b| *b = loosen(b));
        }
        Block::Table(table) => {
            for (r, c) in cells(table) {
                if let Some(cell) = cell(table, r, c) {
                    cell.blocks.iter_mut().for_each(|b| *b = loosen(b));
                }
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
    if par.section().is_some() {
        Rc::make_mut(&mut par.props).remove("w:sectPr");
    }
}
