//! Markdown made at random, and changed at random. Only for tests: the ones here, and those of the editor, which include
//! this file.

use super::{Block, Inline, Kind, Marks, What};

/// As a small set of random numbers: the same ones in every run.
pub struct Dice(pub u64);

impl Dice {
    pub fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % sides as u64) as usize
    }
}

pub const PARTS: &[&str] = &[
    "# 标题 one",
    "Setext\n---",
    "plain text, 中文。",
    "a *b* **c** ~~d~~ `e`",
    "***both*** _i_ __b__",
    "line\nnext line  \nhard\\\nbreak",
    "[link](http://a.b \"t\") ![pic](x.png)",
    "[ref] and [this][ref]",
    "**[x](y)** and [**x**](y)",
    "<b>html</b> &amp; \\*not\\*",
    "$a_1$ text[^1]",
    "```rust\nfn a() {}\n\n  b\n```",
    "    indented\n\n    code",
    "---",
    "<div>\nraw\n</div>",
    "> quote\n> more",
    "> - a\n> - b\n>\n> c",
    "- a\n- b\n  - c\n    1. d\n- e",
    "1. one\n2. two\n\n   para\n3. three",
    "* x\n\n* y\n\n  ```\n  z\n  ```",
    "- [ ] t\n- [x] u",
    "- a\n- [ ] mixed",
    "| a | b |\n|---|:-:|\n| 1 | 2 \\| 3 |\n| `x` | **y** |",
    "[ref]: http://ref",
    "[^1]: foot\n    note",
    "- \n- x",
    "-",
    "+ - nested",
    "~~~\ncode\n~~~",
    "> # h\n> > deep",
    "10. ten\n11. eleven",
    "a_b_c *“引”* 字",
    "word**bold**word",
    "https://a.b/c_d_e",
    "<https://a.b>",
];

pub const TEXTS: &[&str] = &[
    "*",
    "_",
    "`",
    "[",
    "]",
    "#",
    "- ",
    "1. ",
    "\\",
    "<",
    ">",
    "|",
    "~",
    "&",
    "$",
    "!",
    " ",
    "  ",
    "字",
    "，",
    "“",
    "a",
    "**",
    "```",
    "---",
    "\n",
    "<b>",
    "http://x.y",
    "[ref]",
    "[^1]",
    ":",
    "=",
    "+",
    "(x)",
    "$1",
    "\u{3000}",
    "😀",
];

pub fn all_runs<'a>(blocks: &'a mut [Block], out: &mut Vec<&'a mut Vec<Inline>>) {
    for block in blocks {
        match &mut block.kind {
            Kind::Paragraph(runs) | Kind::Heading(_, runs) => out.push(runs),
            Kind::Quote(blocks) => all_runs(blocks, out),
            Kind::List(list) => list
                .items
                .iter_mut()
                .for_each(|i| all_runs(&mut i.blocks, out)),
            Kind::Table(t) => t
                .rows
                .iter_mut()
                .for_each(|r| out.extend(r.cells.iter_mut())),
            _ => {}
        }
    }
}

pub fn dump(blocks: &[Block], deep: usize) -> String {
    let pad = "  ".repeat(deep);
    let words = |runs: &[Inline]| {
        let words = runs.iter().map(|r| {
            let m = &r.marks;
            let marks = [
                (m.bold, 'b'),
                (m.italic, 'i'),
                (m.strike, 's'),
                (m.code, 'c'),
                (m.link.is_some(), 'l'),
            ];
            let marks: String = marks.iter().filter(|m| m.0).map(|m| m.1).collect();
            format!("{:?}{marks}", r.what)
        });
        words.collect::<Vec<_>>().join(" ")
    };
    let mut out = String::new();
    for block in blocks {
        out += &match &block.kind {
            Kind::Paragraph(r) => format!("{pad}p {}\n", words(r)),
            Kind::Heading(n, r) => format!("{pad}h{n} {}\n", words(r)),
            Kind::Quote(b) => format!("{pad}quote\n{}", dump(b, deep + 1)),
            Kind::List(l) => {
                let items = l.items.iter();
                let items = items
                    .map(|i| format!("{pad} * {:?}\n{}", i.checked, dump(&i.blocks, deep + 1)));
                format!("{pad}list {:?}\n{}", l.start, items.collect::<String>())
            }
            Kind::Table(t) => {
                let rows = t.rows.iter().map(|r| {
                    let cells: Vec<_> = r.cells.iter().map(|c| words(c)).collect();
                    format!("{pad} {}\n", cells.join(" | "))
                });
                format!("{pad}table\n{}", rows.collect::<String>())
            }
            other => format!("{pad}{other:?}\n"),
        };
    }
    out
}

/// Changes `text` by `change` and gives the file after it.
pub fn paragraph(text: &str) -> Block {
    Block::new(Kind::Paragraph(vec![Inline::text(text, Marks::default())]))
}

pub fn change(blocks: &mut Vec<Block>, dice: &mut Dice) {
    let n = blocks.len();
    match dice.roll(8) {
        0 if n > 0 => drop(blocks.remove(dice.roll(n))),
        1 if n > 0 => {
            let block = blocks[dice.roll(n)].clone();
            blocks.insert(dice.roll(n + 1), block);
        }
        2 => blocks.insert(dice.roll(n + 1), paragraph(TEXTS[dice.roll(TEXTS.len())])),
        3 if n > 0 => {
            let i = dice.roll(n);
            match &mut blocks[i].kind {
                Kind::List(list) => match dice.roll(3) {
                    0 => {
                        let at = dice.roll(list.items.len());
                        change(&mut list.items[at].blocks, dice);
                    }
                    1 => {
                        let item = list.items[dice.roll(list.items.len())].clone();
                        list.items.insert(dice.roll(list.items.len() + 1), item);
                    }
                    _ if list.items.len() > 1 => {
                        list.items.remove(dice.roll(list.items.len()));
                    }
                    _ => {}
                },
                Kind::Quote(blocks) => change(blocks, dice),
                Kind::Table(t) if t.rows.len() > 1 => {
                    let row = t.rows[dice.roll(t.rows.len())].clone();
                    t.rows.insert(1 + dice.roll(t.rows.len()), row);
                }
                _ => {}
            }
        }
        _ => {
            let mut all = Vec::new();
            all_runs(blocks, &mut all);
            if all.is_empty() {
                return;
            }
            let at = dice.roll(all.len());
            let runs = &mut *all[at];
            let text = TEXTS[dice.roll(TEXTS.len())];
            let marks = Marks {
                bold: dice.roll(4) == 0,
                italic: dice.roll(4) == 0,
                strike: dice.roll(8) == 0,
                ..Marks::default()
            };
            let at = dice.roll(runs.len() + 1);
            if let Some(Inline {
                what: What::Text(t),
                ..
            }) = runs.get_mut(at)
            {
                let chars: Vec<_> = t.char_indices().map(|(i, _)| i).collect();
                t.insert_str(chars[dice.roll(chars.len())], text);
            } else {
                runs.insert(at, Inline::text(text, marks));
            }
        }
    }
}
