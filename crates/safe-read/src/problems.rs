//! What went wrong, for whoever looks into it: when, a file's extension and size, and why. No name, no path, nothing of
//! what is in the file. The oldest goes when there is too much.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::reason::Reason;

/// All of it together stays under this.
pub const MAX_BYTES: u64 = 1 << 20;
/// It is kept in so many files, so that the oldest can go without the rest being written anew.
const FILES: u64 = 8;
const MAX_FILE: u64 = MAX_BYTES / FILES;
/// An extension that is longer, or has anything but letters and digits in it, may be part of what the person wrote.
const MAX_EXTENSION: usize = 16;
const OTHER: &str = "other";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub extension: Option<String>,
    pub size: Option<u64>,
    pub reason: Reason,
}

impl Problem {
    fn line(&self, seconds: u64) -> String {
        let plain =
            |e: &&str| e.len() <= MAX_EXTENSION && e.bytes().all(|b| b.is_ascii_alphanumeric());
        let extension = match self.extension.as_deref() {
            None => "-",
            some => some.filter(plain).unwrap_or(OTHER),
        };
        let size = self.size.map_or("-".into(), |s| s.to_string());
        format!("{seconds}\t{extension}\t{size}\t{}\n", self.reason.code())
    }
}

/// The log in a folder of its own.
#[derive(Clone, Debug)]
pub struct Log(PathBuf);

impl Log {
    pub fn new(folder: impl Into<PathBuf>) -> Log {
        Log(folder.into())
    }

    /// Adds one line. A log that cannot be written is no reason to trouble anybody.
    pub fn add(&self, problem: &Problem) {
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let line = problem.line(now.map_or(0, |d| d.as_secs()));
        let _ = self.write(&line);
    }

    fn write(&self, line: &str) -> io::Result<()> {
        fs::create_dir_all(&self.0)?;
        let mut files = self.files()?;
        let mut last = files.last().copied().unwrap_or(0);
        let size = fs::metadata(self.path(last)).map_or(0, |m| m.len());
        if size + line.len() as u64 > MAX_FILE {
            last += 1;
            files.push(last);
        }
        let old = files.len().saturating_sub(FILES as usize);
        for file in &files[..old] {
            fs::remove_file(self.path(*file))?;
        }
        let mut file = fs::File::options()
            .append(true)
            .create(true)
            .open(self.path(last))?;
        file.write_all(line.as_bytes())
    }

    /// The numbers of its files, the oldest first.
    fn files(&self) -> io::Result<Vec<u64>> {
        let number = |path: &Path| -> Option<u64> {
            let name = path.file_name()?.to_str()?;
            name.strip_suffix(".log")?.parse().ok()
        };
        let mut files = Vec::new();
        for entry in fs::read_dir(&self.0)? {
            files.extend(number(&entry?.path()));
        }
        files.sort_unstable();
        Ok(files)
    }

    fn path(&self, file: u64) -> PathBuf {
        self.0.join(format!("{file}.log"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn problem(extension: Option<&str>) -> Problem {
        Problem {
            extension: extension.map(Into::into),
            size: Some(12),
            reason: Reason::Damaged,
        }
    }

    #[test]
    fn a_line_has_four_things_in_it() {
        assert_eq!(problem(Some("jpg")).line(7), "7\tjpg\t12\tdamaged\n");
        assert_eq!(problem(None).line(7), "7\t-\t12\tdamaged\n");
        for private in ["my secret plan", "给老板的信", "a\tb", &"a".repeat(17)] {
            assert_eq!(problem(Some(private)).line(7), "7\tother\t12\tdamaged\n");
        }
    }

    #[test]
    fn the_oldest_goes_first() {
        let folder =
            std::env::temp_dir().join(format!("safe-read-problems-{}", std::process::id()));
        let log = Log::new(&folder);
        let long = |n: u64| format!("{n}{}\n", " ".repeat(8_000));
        let count = MAX_BYTES / 8_000 * 2;
        for n in 0..count {
            log.write(&long(n)).unwrap();
            let sizes = log.files().unwrap().into_iter();
            let all: u64 = sizes
                .map(|f| fs::metadata(log.path(f)).unwrap().len())
                .sum();
            assert!(all <= MAX_BYTES, "{all}");
        }
        let files = log.files().unwrap();
        let kept: String = files
            .iter()
            .map(|f| fs::read_to_string(log.path(*f)).unwrap())
            .collect();
        let kept: Vec<u64> = kept.lines().map(|l| l.trim().parse().unwrap()).collect();
        assert!(kept.len() > 100);
        assert!(kept.windows(2).all(|w| w[1] == w[0] + 1));
        assert_eq!(kept.last(), Some(&(count - 1)));
        fs::remove_dir_all(&folder).unwrap();
    }
}
