//! The two programs that get a song from YouTube, so that nobody has to install anything: yt-dlp, and QuickJS, which works
//! out the riddle on YouTube's page for it. Each comes from where its makers publish it, and is only run once it is what they
//! say it is. YouTube changes often and yt-dlp with it, so it is looked for a new one each day.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use super::Why;
use crate::{net, win};

const PROGRAMS: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/";
/// What is written there of each program: its hash and its name.
const SUMS: &str = "SHA2-256SUMS";
const PROGRAM: &str = "yt-dlp.exe";
/// This one stays as it is, so that its hash is known here.
const RUNTIME: &str =
    "https://github.com/quickjs-ng/quickjs/releases/download/v0.19.0/qjs-windows-x86_64.exe";
const RUNTIME_HASH: &str = "b1315b129faab4fd7fa466946289f33446917476e86cbb5ad523124318e6628c";
/// More than either has.
const MOST: usize = 100 << 20;
const DAY: Duration = Duration::from_secs(24 * 60 * 60);
/// One that does not do it any more may have been mended since.
const HOUR: Duration = Duration::from_secs(60 * 60);
/// The mark of when it was looked for a new one last. It has something in it: an empty one that is written empty stays as old
/// as it was.
const LOOKED: &str = "looked";
const SAID: &str = "last-error.txt";

/// Gets what is at an address, and tells the part of it that is there, of a hundred.
pub type Get = Box<dyn Fn(&str, &mut dyn FnMut(u8)) -> Option<Vec<u8>> + Send + Sync>;

/// Where the two are.
#[derive(Clone, Debug, PartialEq)]
pub struct Programs {
    pub program: PathBuf,
    /// None for whatever the person has.
    pub runtime: Option<PathBuf>,
}

pub struct Kit {
    folder: PathBuf,
    get: Get,
    /// What QuickJS is to be.
    runtime: String,
    /// Whoever comes while they are fetched waits for them.
    one: Mutex<()>,
}

/// Of the whole, in which the small one hardly counts.
const SMALL: u8 = 8;

impl Kit {
    pub fn new(folder: PathBuf) -> Kit {
        Kit::by(
            folder,
            Box::new(|url, on| {
                let (status, all) = net::fetch(url, MOST, on)?;
                (status == 200).then_some(all)
            }),
            RUNTIME_HASH.into(),
        )
    }

    pub(super) fn by(folder: PathBuf, get: Get, runtime: String) -> Kit {
        Kit {
            folder,
            get,
            runtime,
            one: Mutex::new(()),
        }
    }

    /// The two, fetched first when they are not there. `on` is told how much of them is there meanwhile.
    pub fn programs(&self, on: &mut dyn FnMut(u8)) -> Result<Programs, Why> {
        let _one = self.one.lock().unwrap_or_else(PoisonError::into_inner);
        let runtime = named(&self.folder, "qjs", &self.runtime);
        if !is_whole(&runtime) {
            on(0);
            let whole = (self.get)(RUNTIME, &mut |part| on(scaled(part, 0, SMALL)));
            self.keep(whole, &self.runtime, &runtime)
                .ok_or(Why::NoProgram)?;
        }
        let program = match self.newest() {
            Some(program) => program,
            None => {
                on(SMALL);
                self.renew(&mut |part| on(scaled(part, SMALL, 100)))
                    .ok_or(Why::NoProgram)?
            }
        };
        let runtime = Some(runtime);
        Ok(Programs { program, runtime })
    }

    /// Whether there is a newer yt-dlp now than there was. It is looked for once a day, and once an hour when it did not do
    /// what it is there for.
    pub fn is_renewed(&self, failed: bool) -> bool {
        let Ok(_one) = self.one.try_lock() else {
            return false;
        };
        let looked = std::fs::metadata(self.folder.join(LOOKED)).and_then(|m| m.modified());
        // One from the future is of a clock that was wrong.
        let age = looked.map(|l| SystemTime::now().duration_since(l).unwrap_or(DAY));
        if age.is_ok_and(|age| age < if failed { HOUR } else { DAY }) {
            return false;
        }
        // One that does not come is not asked for again at once either.
        let _ = std::fs::create_dir_all(&self.folder);
        let _ = std::fs::write(self.folder.join(LOOKED), b"1");
        let before = self.newest();
        let now = self.renew(&mut |_| ());
        now.is_some() && now != before
    }

    /// What yt-dlp said when it last got nothing, for whoever looks into it.
    pub fn note(&self, words: &str) {
        let _ = std::fs::write(self.folder.join(SAID), words);
    }

    /// The yt-dlp that came last and is still what it was then.
    fn newest(&self) -> Option<PathBuf> {
        let all = std::fs::read_dir(&self.folder).ok()?.flatten();
        let own = all.filter(|f| f.file_name().to_string_lossy().starts_with("yt-dlp-"));
        let when = |f: &std::fs::DirEntry| f.metadata().and_then(|m| m.modified()).ok();
        let mut own: Vec<_> = own.map(|f| (when(&f), f.path())).collect();
        own.sort();
        own.into_iter().rev().map(|f| f.1).find(|f| is_whole(f))
    }

    /// The yt-dlp its makers published last, which may be here already.
    fn renew(&self, on: &mut dyn FnMut(u8)) -> Option<PathBuf> {
        let sums = (self.get)(&format!("{PROGRAMS}{SUMS}"), &mut |_| ())?;
        let hash = hash_of(&String::from_utf8_lossy(&sums), PROGRAM)?;
        let to = named(&self.folder, "yt-dlp", &hash);
        if !is_whole(&to) {
            let whole = (self.get)(&format!("{PROGRAMS}{PROGRAM}"), on);
            self.keep(whole, &hash, &to)?;
            self.sweep(&to);
        }
        let _ = std::fs::write(self.folder.join(LOOKED), b"1");
        Some(to)
    }

    /// Puts it there if it is what it is to be. Half of one is never there under that name.
    fn keep(&self, whole: Option<Vec<u8>>, hash: &str, to: &Path) -> Option<()> {
        let whole = whole.filter(|w| win::sha256(w).as_deref() == Some(hash))?;
        std::fs::create_dir_all(&self.folder).ok()?;
        let part = to.with_extension("part");
        std::fs::write(&part, whole).ok()?;
        std::fs::rename(&part, to).ok()
    }

    /// The ones before it go. One that runs just now cannot, and goes the next time.
    fn sweep(&self, new: &Path) {
        let all = std::fs::read_dir(&self.folder).into_iter().flatten();
        for file in all.flatten().map(|f| f.path()) {
            let name = file.file_name().unwrap_or_default().to_string_lossy();
            if name.starts_with("yt-dlp-") && file != new {
                let _ = std::fs::remove_file(&file);
            }
        }
    }
}

fn scaled(part: u8, from: u8, to: u8) -> u8 {
    from + (u16::from(part.min(100)) * u16::from(to - from) / 100) as u8
}

/// Each has its hash in its name, so that a new one never takes the place of one that runs, and that it can be told whether
/// it still is what it was.
fn named(folder: &Path, name: &str, hash: &str) -> PathBuf {
    folder.join(format!("{name}-{hash}.exe"))
}

/// Whether it is what its name says.
fn is_whole(file: &Path) -> bool {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let hash = name.strip_suffix(".exe").and_then(|n| n.rsplit_once('-'));
    let Some((_, hash)) = hash else { return false };
    std::fs::read(file).is_ok_and(|all| win::sha256(&all).as_deref() == Some(hash))
}

/// What a list of hashes says of this file.
fn hash_of(sums: &str, name: &str) -> Option<String> {
    let own = sums
        .lines()
        .filter_map(|l| l.split_once(char::is_whitespace));
    let (hash, _) = own
        .into_iter()
        .find(|(_, of)| of.trim_start_matches([' ', '*']).trim_end() == name)?;
    let whole = hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit());
    whole.then(|| hash.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::Folder;
    use std::sync::Arc;

    /// What the makers have, and the addresses that were asked for.
    #[derive(Default)]
    struct Makers {
        program: Vec<u8>,
        sum: Option<String>,
        asked: Vec<String>,
    }

    fn kit(folder: &Path, makers: &Arc<Mutex<Makers>>) -> Kit {
        let makers = makers.clone();
        let runtime = win::sha256(b"js").unwrap();
        std::fs::write(named(folder, "qjs", &runtime), b"js").unwrap();
        Kit::by(
            folder.into(),
            Box::new(move |url, on| {
                let mut makers = crate::lock(&makers);
                makers.asked.push(url.into());
                on(50);
                if url.ends_with(SUMS) {
                    let sum = makers.sum.clone();
                    let sum = sum.or(win::sha256(&makers.program))?;
                    let other = "0".repeat(64);
                    return Some(
                        format!("{other}  yt-dlp\n{sum}  yt-dlp.exe\n{other}  yt-dlp.exe.zip\n")
                            .into_bytes(),
                    );
                }
                match url {
                    RUNTIME => Some(b"js".into()),
                    _ => url.ends_with(PROGRAM).then(|| makers.program.clone()),
                }
            }),
            runtime,
        )
    }

    fn old(folder: &Path) {
        let file = std::fs::File::options()
            .write(true)
            .open(folder.join(LOOKED))
            .unwrap();
        file.set_modified(SystemTime::now() - DAY * 2).unwrap();
    }

    #[test]
    fn it_is_fetched_once_and_renewed_when_there_is_another() {
        let folder = Folder::new();
        let makers = Arc::new(Mutex::new(Makers {
            program: b"one".into(),
            ..Makers::default()
        }));
        let kit = kit(&folder.0, &makers);
        let mut parts = Vec::new();
        let first = kit.programs(&mut |p| parts.push(p)).unwrap();
        assert_eq!(std::fs::read(&first.program).unwrap(), b"one");
        assert_eq!(parts, [8, 54]);
        assert_eq!(kit.programs(&mut |_| panic!()), Ok(first.clone()));
        assert_eq!(crate::lock(&makers).asked.len(), 2);
        // It was looked just now.
        crate::lock(&makers).program = b"two".into();
        assert!(!kit.is_renewed(false) && !kit.is_renewed(true));
        old(&folder.0);
        assert!(kit.is_renewed(false));
        let second = kit.programs(&mut |_| panic!()).unwrap();
        assert_eq!(std::fs::read(&second.program).unwrap(), b"two");
        assert!(!first.program.exists());
        old(&folder.0);
        assert!(!kit.is_renewed(true), "it is the same");
    }

    #[test]
    fn what_is_broken_is_fetched_once_more() {
        let folder = Folder::new();
        let makers = Arc::new(Mutex::new(Makers {
            program: b"one".into(),
            ..Makers::default()
        }));
        let kit = kit(&folder.0, &makers);
        let first = kit.programs(&mut |_| ()).unwrap();
        std::fs::write(&first.program, b"half").unwrap();
        assert_eq!(kit.programs(&mut |_| ()), Ok(first.clone()));
        assert_eq!(std::fs::read(&first.program).unwrap(), b"one");
        let runtime = first.runtime.clone().unwrap();
        std::fs::write(&runtime, b"half").unwrap();
        assert_eq!(kit.programs(&mut |_| ()), Ok(first));
        assert_eq!(std::fs::read(&runtime).unwrap(), b"js");
    }

    #[test]
    fn makers_that_do_not_answer_are_left_alone_for_a_while() {
        let folder = Folder::new();
        let makers = Arc::new(Mutex::new(Makers {
            program: b"one".into(),
            ..Makers::default()
        }));
        let kit = kit(&folder.0, &makers);
        let first = kit.programs(&mut |_| ()).unwrap();
        old(&folder.0);
        crate::lock(&makers).sum = Some("no hash".into());
        assert!(!kit.is_renewed(true));
        let asked = crate::lock(&makers).asked.len();
        assert!(!kit.is_renewed(true) && !kit.is_renewed(false));
        assert_eq!(crate::lock(&makers).asked.len(), asked);
        // The one that is here does until then.
        assert_eq!(kit.programs(&mut |_| panic!()), Ok(first));
    }

    #[test]
    fn what_is_not_what_its_makers_say_is_never_there() {
        let folder = Folder::new();
        let makers = Arc::new(Mutex::new(Makers {
            program: b"half".into(),
            sum: Some("a".repeat(64)),
            ..Makers::default()
        }));
        let kit = kit(&folder.0, &makers);
        assert_eq!(kit.programs(&mut |_| ()), Err(Why::NoProgram));
        assert_eq!(kit.newest(), None);
        crate::lock(&makers).sum = Some("no hash".into());
        assert_eq!(kit.programs(&mut |_| ()), Err(Why::NoProgram));
    }

    #[test]
    fn a_hash_is_read_from_its_own_line() {
        let hash = "0a".repeat(32);
        let sums = format!("{}  x.exe\n{hash} *y.exe\nshort  z.exe\n", "b".repeat(64));
        assert_eq!(hash_of(&sums, "y.exe"), Some(hash));
        assert_eq!(hash_of(&sums, "z.exe"), None);
        assert_eq!(hash_of(&sums, "exe"), None);
    }
}
