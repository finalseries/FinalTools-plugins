//! The file for a decoder that reads on from where it is.

use std::cell::{Cell, RefCell};
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::rc::Rc;

use safe_read::source::Fault;
use safe_read::worker::{Input, Problem};

/// Pieces of so much are asked for: each is a word to whoever waits.
const PIECE: usize = 1 << 18;

pub struct File<'a, 'b> {
    input: &'a mut Input<'b>,
    at: u64,
    head_end: u64,
    failed: Failed,
}

/// Why it could not be read. The decoder only says that it could not.
#[derive(Clone, Default)]
pub struct Failed(Rc<Cell<Option<Fault>>>);

impl Failed {
    /// What is wrong, once the decoder gave up.
    pub fn why(&self) -> Problem {
        self.0.get().map_or(Problem::Damaged, Problem::Reading)
    }
}

impl<'a, 'b> File<'a, 'b> {
    pub fn new(input: &'a mut Input<'b>) -> (BufReader<File<'a, 'b>>, Failed) {
        Self::buffered(input, 0)
    }

    /// Split the first piece at the end of what was read to tell the format.
    pub fn for_header(input: &'a mut Input<'b>) -> (BufReader<Self>, Failed) {
        let head_end = input.head().len() as u64;
        Self::buffered(input, head_end)
    }

    fn buffered(input: &'a mut Input<'b>, head_end: u64) -> (BufReader<Self>, Failed) {
        let failed = Failed::default();
        let file = File {
            input,
            at: 0,
            head_end,
            failed: failed.clone(),
        };
        (BufReader::with_capacity(PIECE, file), failed)
    }
}

// read_at fills the request. If the head isn't enough, ask only for the rest of the same piece.
fn request(at: u64, head_end: u64, len: usize) -> usize {
    if head_end == 0 || at >= PIECE as u64 {
        return len;
    }
    let end = if at < head_end {
        head_end
    } else {
        PIECE as u64
    };
    len.min((end - at) as usize)
}

impl Read for File<'_, '_> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        let len = request(self.at, self.head_end, into.len());
        let read = self
            .input
            .read_at(self.at, &mut into[..len])
            .map_err(|fault| {
                self.failed.0.set(Some(fault));
                io::Error::other("the file")
            })?;
        self.at += read as u64;
        Ok(read)
    }
}

impl Seek for File<'_, '_> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let to = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::Current(by) => self.at.checked_add_signed(by),
            SeekFrom::End(by) => self.input.size().checked_add_signed(by),
        };
        self.at = to.ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.at)
    }
}

/// The same for one that is begun anew again and again, while others look into the file as well.
pub struct Tape<'c, 'a, 'b> {
    input: &'c RefCell<&'a mut Input<'b>>,
    at: u64,
    failed: Failed,
}

impl<'c, 'a, 'b> Tape<'c, 'a, 'b> {
    pub fn new(input: &'c RefCell<&'a mut Input<'b>>) -> (BufReader<Tape<'c, 'a, 'b>>, Failed) {
        let failed = Failed::default();
        let tape = Tape {
            input,
            at: 0,
            failed: failed.clone(),
        };
        (BufReader::with_capacity(PIECE, tape), failed)
    }

    /// As [`File`] does it, from the same place.
    fn file<T>(&mut self, how: impl FnOnce(&mut File) -> io::Result<T>) -> io::Result<T> {
        let mut input = self.input.borrow_mut();
        let mut file = File {
            input: &mut input,
            at: self.at,
            head_end: 0,
            failed: self.failed.clone(),
        };
        let did = how(&mut file);
        self.at = file.at;
        did
    }
}

impl Read for Tape<'_, '_, '_> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        self.file(|file| file.read(into))
    }
}

impl Seek for Tape<'_, '_, '_> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.file(|file| file.seek(to))
    }
}

#[test]
fn only_the_first_piece_is_split_for_the_header() {
    assert_eq!(request(0, 0, PIECE), PIECE);
    assert_eq!(request(0, 4096, PIECE), 4096);
    assert_eq!(request(8, 4096, 32), 32);
    assert_eq!(request(4095, 4096, PIECE), 1);
    assert_eq!(request(4096, 4096, PIECE), PIECE - 4096);
    assert_eq!(request(PIECE as u64, 4096, PIECE), PIECE);
}
