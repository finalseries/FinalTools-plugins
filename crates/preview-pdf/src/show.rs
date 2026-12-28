//! A PDF, for the process that reads. What is known at once is said, and then page after page is drawn as it is asked for.
//! Meanwhile the rest of the pages is looked for.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use safe_read::kind::Format;
use safe_read::worker::{Decoder, Extent, Input, Out, Problem};

use safe_read::source::Fault;

use crate::check::{check, whole};
use crate::engine::{self, Engine, No};
use crate::file::{Bytes, File, Guard, SCAN};
use crate::object::Dict;
use crate::pages::Walk;
use crate::part::{asked, About, Asked, Draw, Drawn, Lost, Page, Said};
use crate::single::single;

/// Of what was read this much is kept, and less if somebody else wants the file.
const NEAR: usize = 8 << 20;
/// How long a file is looked through that does not say where its objects are, with all the time the disk takes. The first page
/// is to be seen within ten seconds.
const TIME: Duration = Duration::from_secs(5);
/// And for what is found inside of others.
const INSIDE: Duration = Duration::from_millis(1_500);
/// How many steps to the next pages are made before somebody is heard.
const STEPS: usize = 128;

pub struct Pdf;

impl Decoder for Pdf {
    fn formats(&self) -> &'static [Format] {
        &[Format::Pdf]
    }

    fn show(&self, input: &mut Input, out: &mut Out) -> Result<Extent, Problem> {
        let began = Instant::now();
        input.remember(NEAR);
        let mut file = File::open(input, began + TIME)?;
        let is_open = match file.guard(input)? {
            Guard::None => true,
            Guard::Password => file.open_with(""),
            Guard::Other => return Err(Problem::Protected),
        };
        let (mut book, mut locked) = (None, None);
        let said = if is_open {
            let open = Book::open(file, input, began + TIME)?.ok_or(Problem::Damaged)?;
            let said = open.pages(0);
            book = Some(open);
            said
        } else {
            let most = file.lock.as_ref().map_or(0, |l| l.most()) as u32;
            locked = Some(file);
            Said::Locked { most }
        };
        out.part(&said.to_bytes(), 1, None);
        let mut told = book.as_ref().map_or(0, |b| b.walk.leaves.len());
        out.opens(input)?;
        loop {
            let is_told = |b: &Book| b.walk.is_done && b.is_told;
            let rests = book.as_ref().is_none_or(is_told);
            if let Some(ask) = out.next(input, rests) {
                let mut keep = false;
                match (asked(&ask), &mut book) {
                    (Some(Asked::Draw(draw)), Some(book)) => book.draw(draw, input, out)?,
                    (Some(Asked::Unlock(password)), None) => {
                        let opened = locked.take_if(|file| file.open_with(password));
                        let said = if let Some(file) = opened {
                            let by = Instant::now() + TIME;
                            // It is not to be asked for again if another process goes on with this.
                            keep = true;
                            book = Book::open(file, input, by)?;
                            told = book.as_ref().map_or(0, |b| b.walk.leaves.len());
                            book.as_ref().map_or(Said::Broken, |b| b.pages(0))
                        } else {
                            Said::Wrong
                        };
                        out.part(&said.to_bytes(), 1, None);
                    }
                    _ => out.part(&Said::Lost(Lost::Damaged).to_bytes(), 1, None),
                }
                out.answer(keep);
            } else if let Some(book) = book.as_mut().filter(|b| !is_told(b)) {
                book.walk_on(input, STEPS)?;
                out.part(&book.pages(told).to_bytes(), 1, None);
                out.answer(false);
                told = book.walk.leaves.len();
                book.is_told = book.walk.is_done;
            }
        }
    }
}

/// A file that is open.
struct Book {
    file: File,
    walk: Walk,
    catalog: Option<Dict>,
    about: About,
    engine: Option<Engine>,
    /// The page the engine has.
    open: Option<u32>,
    checked: HashMap<u32, Result<Drawn, Lost>>,
    /// Everybody knows of the last one.
    is_told: bool,
}

impl Book {
    /// As soon as there is a page to show. None if there is none at all.
    fn open(mut file: File, from: &mut dyn Bytes, by: Instant) -> Result<Option<Book>, Fault> {
        let mut is_found = file.found.is_some();
        loop {
            if is_found {
                file.look_inside(from, by + INSIDE)?;
            }
            let catalog = file.catalog(from)?;
            let mut walk = Walk::new(&mut file, from)?;
            first(&mut walk, &mut file, from, by + INSIDE)?;
            // To look for the rest is only of use if there is time for all of it.
            let is_wrong = !is_found && file.is_wrong && file.size <= SCAN;
            if !walk.has_any() || is_wrong {
                if !is_found {
                    // What it says is not so. Without a look for the rest that would be all.
                    is_found = true;
                    file.is_wrong = false;
                    file.scan(from, by)?;
                    continue;
                }
                walk = Walk::loose(&file);
                first(&mut walk, &mut file, from, by + INSIDE)?;
            }
            if !walk.has_any() {
                return Ok(None);
            }
            let (has_files, is_dynamic) = whole(&mut file, from, catalog.as_ref())?;
            let is_all = file.found.as_ref().is_none_or(|f| f.is_all);
            return Ok(Some(Book {
                file,
                walk,
                catalog,
                about: About {
                    is_damaged: !is_all,
                    has_files,
                    is_dynamic,
                    ..About::default()
                },
                engine: None,
                open: None,
                checked: HashMap::new(),
                is_told: false,
            }));
        }
    }

    fn walk_on(&mut self, from: &mut dyn Bytes, steps: usize) -> Result<(), Fault> {
        for _ in 0..steps {
            if self.walk.is_done {
                break;
            }
            self.walk.step(&mut self.file, from)?;
        }
        Ok(())
    }

    /// Those that were found from this one on.
    fn pages(&self, first: usize) -> Said {
        let leaves = &self.walk.leaves[first..];
        Said::Pages {
            first: first as u32,
            pages: leaves.iter().map(|l| l.is).collect(),
            about: About {
                total: self.walk.total(),
                is_whole: self.walk.is_done,
                is_damaged: self.about.is_damaged || self.walk.is_damaged,
                ..self.about
            },
        }
    }

    fn draw(&mut self, draw: Draw, input: &mut Input, out: &mut Out) -> Result<(), Fault> {
        // It may be asked for before it is found, by whoever saw it before.
        while self.walk.leaves.len() <= draw.page as usize && !self.walk.is_done {
            self.walk_on(input, STEPS)?;
        }
        let said = match self.drawn(draw, input, out)? {
            Ok(drawn) => Said::Drawn(drawn),
            Err(lost) => Said::Lost(lost),
        };
        // The word comes after the dots, for only then it is known.
        out.part(&said.to_bytes(), 1, None);
        Ok(())
    }

    fn drawn(
        &mut self,
        draw: Draw,
        input: &mut Input,
        out: &mut Out,
    ) -> Result<Result<Drawn, Lost>, Fault> {
        let n = draw.page;
        let leaf = self.walk.leaves.get(n as usize).filter(|_| draw.is_fair());
        let Some(leaf) = leaf else {
            return Ok(Err(Lost::Damaged));
        };
        if let Page::Lost(lost) = leaf.is {
            return Ok(Err(lost));
        }
        let checked = match self.checked.get(&n) {
            Some(checked) => *checked,
            None => {
                let checked = check(&mut self.file, input, leaf)?;
                self.checked.insert(n, checked);
                checked
            }
        };
        let drawn = match checked {
            Ok(drawn) => drawn,
            Err(lost) => return Ok(Err(lost)),
        };
        if self.engine.is_none() {
            self.engine = Engine::start().ok();
        }
        let Some(engine) = &self.engine else {
            return Ok(Err(Lost::Damaged));
        };
        if self.open != Some(n) {
            self.open = None;
            let catalog = self.catalog.as_ref();
            let single = match single(&mut self.file, input, catalog, leaf)? {
                Ok(single) => single,
                Err(lost) => return Ok(Err(lost)),
            };
            let words = self
                .file
                .key
                .as_ref()
                .map_or(Vec::new(), |k| k.words.clone());
            let kept = Bytes::kept(input);
            let book = engine::Book {
                single,
                kept,
                words,
            };
            if engine.open(book, input)? == Err(No) {
                return Ok(Err(Lost::Damaged));
            }
            self.open = Some(n);
        }
        let done = engine.draw(draw, input, &mut |dots| out.part(dots, 1, None))?;
        Ok(match done {
            Ok(()) => Ok(drawn),
            Err(No) => Err(Lost::Damaged),
        })
    }
}

/// Goes on until there is one that can be shown, or there is no more time.
fn first(walk: &mut Walk, file: &mut File, from: &mut dyn Bytes, by: Instant) -> Result<(), Fault> {
    while !walk.is_done && !walk.has_any() && Instant::now() < by {
        walk.step(file, from)?;
    }
    Ok(())
}
