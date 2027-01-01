//! Files with several names (hard links). Windows says neither in a folder's list nor anywhere cheap
//! how many names a file has, only its number: that of its record in the table of the drive. So one bit
//! is kept for each record, 2 MB for 16 million, and the size counts for the first name that is seen.
//!
//! This covers every file of an NTFS drive of this computer, whatever its size or place. Not covered:
//! other file systems (FAT has no such files, ReFS and network drives may), where each name counts.
//! A file made in the place of one deleted during the scan may get its record, and then counts nothing.

use std::sync::atomic::{AtomicU64, Ordering};

pub struct Links(Vec<AtomicU64>);

/// The upper 16 bits of a number say how often the record was used.
const RECORD: u64 = (1 << 48) - 1;

impl Links {
    /// `records` as [`crate::win::records`] says it: 0 when it does not.
    pub fn new(records: u64) -> Links {
        // The table grows by the files made during the scan. Those beyond count with each name.
        let room = if records == 0 { 0 } else { records + (1 << 20) };
        // More than NTFS can have is no answer to trust with memory.
        let room = if room > 1 << 33 { 0 } else { room };
        Links((0..room.div_ceil(64)).map(|_| AtomicU64::new(0)).collect())
    }

    /// Whether this file was not seen under another name before.
    pub fn is_first(&self, number: u64) -> bool {
        let record = number & RECORD;
        // Only one of two threads has to find the bit unset, and nothing else depends on it.
        let old = self.0.get((record / 64) as usize).map(|w| {
            let bit = 1 << (record % 64);
            w.fetch_or(bit, Ordering::Relaxed) & bit
        });
        record == 0 || old.unwrap_or(0) == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_each_record_once() {
        let links = Links::new(100);
        assert!(links.is_first(5 | 3 << 48));
        assert!(!links.is_first(5 | 3 << 48));
        assert!(links.is_first(6 | 3 << 48));
        // Beyond the table, and of a drive without one, nothing is known.
        assert!(links.is_first(1 << 40) && links.is_first(1 << 40));
        let none = Links::new(0);
        assert!(none.is_first(5) && none.is_first(5));
    }
}
