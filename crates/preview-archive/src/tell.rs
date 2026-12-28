//! What is found goes on to who shows it, a little at a time, and no more of it than there may be.

use std::time::{Duration, Instant};

use safe_read::worker::Problem;
use safe_read::Closed;

use crate::list::{write, Format, Head, Item, Mark, Record};

/// So many files and folders of an archive are listed.
pub const ITEMS: u64 = 100_000;
/// So much of an index is read, in bytes once it is unpacked. Of a TAR, which has none, that is the names and what else is
/// written beside its headers.
pub const INDEX: u64 = 64 << 20;
/// So much of a `.tar.gz` is unpacked to find what is in it, and no longer than this.
pub const UNPACKED: u64 = 4 << 30;
pub const LATE: Duration = Duration::from_secs(60);

/// What is found is said this often.
const STEP: Duration = Duration::from_millis(100);
/// Or once it is so much.
const MUCH: usize = 1 << 20;

/// The same numbers, for the tests to have smaller ones.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Limits {
    pub items: u64,
    pub index: u64,
    pub unpacked: u64,
    pub late: Duration,
}

pub(crate) const LIMITS: Limits = Limits {
    items: ITEMS,
    index: INDEX,
    unpacked: UNPACKED,
    late: LATE,
};

/// Why it does not go on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stop {
    Limit(Mark),
    Problem(Problem),
}

impl From<Problem> for Stop {
    fn from(problem: Problem) -> Stop {
        Stop::Problem(problem)
    }
}

impl From<Closed> for Stop {
    fn from(closed: Closed) -> Stop {
        Stop::Problem(Problem::Closed(closed))
    }
}

pub(crate) const DAMAGED: Stop = Stop::Problem(Problem::Damaged);

/// Is given a part, how many files are listed with it, and of how many.
pub(crate) type Say<'a> = dyn FnMut(&[u8], u64, Option<u64>) + 'a;

pub(crate) struct Tell<'a> {
    to: &'a mut Say<'a>,
    pub limits: Limits,
    /// None once it is said.
    head: Option<Head>,
    unsaid: Vec<u8>,
    said: Instant,
    pub count: u64,
    /// How many the archive says there are.
    pub total: Option<u64>,
    index: u64,
}

impl<'a> Tell<'a> {
    pub fn new(to: &'a mut Say<'a>, limits: Limits, head: Head) -> Tell<'a> {
        Tell {
            to,
            limits,
            head: Some(head),
            unsaid: Vec::new(),
            said: Instant::now(),
            count: 0,
            total: None,
            index: 0,
        }
    }

    /// It is another kind of archive than its name says. Too late once anything is said.
    pub fn is(&mut self, format: Format) {
        if let Some(head) = &mut self.head {
            head.format = format;
        }
    }

    pub fn item(&mut self, item: &Item) -> Result<(), Stop> {
        if self.count >= self.limits.items {
            return Err(Stop::Limit(Mark::Items));
        }
        self.count += 1;
        self.write(&Record::Item(*item));
        if self.unsaid.len() >= MUCH {
            self.say();
        }
        Ok(())
    }

    pub fn mark(&mut self, mark: Mark) {
        self.write(&Record::Mark(mark));
    }

    /// So many more bytes of the index are read.
    pub fn charge(&mut self, bytes: usize) -> Result<(), Stop> {
        self.index += bytes as u64;
        if self.index > self.limits.index {
            return Err(Stop::Limit(Mark::Index));
        }
        Ok(())
    }

    /// It came to there, and what is next may take a while. As long as nothing is found nothing is said: what comes to nothing
    /// is no list.
    pub fn reached(&mut self, at: u64) {
        if self.count == 0 || self.said.elapsed() < STEP {
            return;
        }
        if self.unsaid.is_empty() {
            self.write(&Record::Reached(at));
        }
        self.say();
    }

    fn write(&mut self, record: &Record) {
        if let Some(head) = self.head.take() {
            write(&Record::Head(head), &mut self.unsaid);
        }
        write(record, &mut self.unsaid);
    }

    /// Whatever is left, though it may be only what kind of archive it is.
    pub fn end(&mut self) {
        if let Some(head) = self.head.take() {
            write(&Record::Head(head), &mut self.unsaid);
        }
        if !self.unsaid.is_empty() {
            self.say();
        }
    }

    fn say(&mut self) {
        let total = self.total.filter(|total| *total >= self.count);
        (self.to)(&self.unsaid, self.count, total);
        self.unsaid.clear();
        self.said = Instant::now();
    }
}
