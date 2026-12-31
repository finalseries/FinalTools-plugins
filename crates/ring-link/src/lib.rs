//! Two plug-ins that are two processes: the one with the ring (`plugins/quick-ring`), and one that does something with files
//! (`plugins/convert`). The one with the ring asks what can be done with the files that are dragged, shows it, and hands them
//! over with what was chosen. All that comes of it is the other's to do and to say.
//!
//! Each works without the other. That one is there is told by a named event, which is gone when its process is, however that
//! ended. What is said goes through a named pipe of this session of Windows, which no other computer reaches: a question, an
//! answer, and it is closed.
//!
//! The two may be of different versions: what one does not know it passes over, and a question it does not know it answers
//! with nothing.

#![cfg(windows)]
#![deny(unsafe_code)]

#[allow(unsafe_code)]
mod win;

use std::fs::File;
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::SeqCst};
use std::sync::mpsc::{channel, sync_channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

/// By this name 格式转换 is found.
pub const CONVERT: &str = "convert";
/// The one with the ring.
const RING: &str = "ring";
/// The drag waits for the first, and the person for the second.
const OFFERS: Duration = Duration::from_millis(400);
const TAKES: Duration = Duration::from_millis(1_500);
/// An answer to the second may be on its way for as long after.
const COMES: Duration = Duration::from_millis(500);
/// Whoever asks says it, and reads the answer, in as long.
const TALKS: Duration = Duration::from_secs(2);
/// Many thousand files.
const MOST: u32 = 32 << 20;

/// One thing that can be done with the files.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offer {
    pub id: u8,
    pub name: String,
    #[serde(default)]
    pub note: String,
    /// Where on the ring: degrees from the top on, to the right.
    pub way: u16,
}

/// Asked on a thread that does nothing else, and waited for: neither may take long.
pub trait Provides: Send + 'static {
    fn offers(&self, files: &[PathBuf]) -> Vec<Offer>;
    /// They were dropped on that part of a ring with its middle here, in dots of the screen. Whether it is seen to, and said
    /// there how it goes.
    fn takes(&self, files: Vec<PathBuf>, id: u8, at: (i32, i32)) -> bool;
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "ask", rename_all = "snake_case")]
enum Ask {
    Offers {
        files: Vec<String>,
    },
    Take {
        files: Vec<String>,
        id: u8,
        at: (i32, i32),
        /// It is not waited for any more from then on, by [`win::now`], and is not to be done.
        until: u64,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Answer {
    offers: Vec<Offer>,
    taken: bool,
}

/// What became of files that were handed over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Taken {
    Yes,
    /// Nothing is done with them.
    No,
    /// They were handed over, and nothing was heard since: it may be done, or not.
    Unknown,
}

/// As long as there is this, the ring of the process is there, and no other is to open for what is dragged.
pub struct Here {
    _event: win::Event,
}

/// Says that the ring is there.
pub fn here() -> io::Result<Here> {
    win::Event::new(RING).map(|_event| Here { _event })
}

pub fn is_here() -> bool {
    win::is_there(RING)
}

/// As long as there is this, it is asked.
pub struct Served {
    ends: Arc<AtomicBool>,
    pipe: Arc<win::Pipe>,
    /// The one that answers, and the one that watches it, which ends after.
    threads: Option<[JoinHandle<()>; 2]>,
    _event: win::Event,
}

/// Answers whoever asks for `name`. There can be one at a time.
pub fn serve(name: &str, provides: impl Provides) -> io::Result<Served> {
    let pipe = Arc::new(win::Pipe::new(name)?);
    let _event = win::Event::new(name)?;
    let ends = Arc::new(AtomicBool::new(false));
    let (limits, limited) = channel();
    let watched = pipe.clone();
    let watches = std::thread::spawn(move || watch(&watched, &limited));
    let (is_over, asked) = (ends.clone(), pipe.clone());
    let thread = std::thread::spawn(move || {
        let pipe = asked;
        while !is_over.load(SeqCst) {
            match pipe.wait() {
                Ok(()) if is_over.load(SeqCst) => return,
                // Someone who went away in the middle, or says nothing, is not answered.
                Ok(()) => drop(answer(&mut &*pipe, &provides, &limits)),
                Err(_) => std::thread::sleep(Duration::from_millis(50)),
            }
            let _ = limits.send(None);
            pipe.leave();
        }
    });
    Ok(Served {
        ends,
        pipe,
        threads: Some([thread, watches]),
        _event,
    })
}

/// No one who asks keeps the pipe from others: what is waited for beyond the limit fails. None is no limit.
fn watch(pipe: &win::Pipe, limited: &Receiver<Option<Instant>>) {
    const AGAIN: Duration = Duration::from_millis(20);
    let mut limit: Option<Instant> = None;
    loop {
        let next = match limit {
            None => limited.recv().map_err(|_| RecvTimeoutError::Disconnected),
            Some(until) => {
                // It may have been between two waits.
                let left = until.saturating_duration_since(Instant::now()).max(AGAIN);
                limited.recv_timeout(left)
            }
        };
        match next {
            Ok(next) => limit = next,
            Err(RecvTimeoutError::Timeout) => pipe.cancel(),
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

impl Drop for Served {
    fn drop(&mut self) {
        self.ends.store(true, SeqCst);
        let Some(threads) = self.threads.take() else {
            return;
        };
        let until = Instant::now() + Duration::from_secs(1);
        while !threads.iter().all(JoinHandle::is_finished) && Instant::now() < until {
            self.pipe.cancel();
            std::thread::sleep(Duration::from_millis(2));
        }
        // The pipe is gone with them, and another may have its name.
        for thread in threads.into_iter().filter(JoinHandle::is_finished) {
            let _ = thread.join();
        }
    }
}

pub fn is_served(name: &str) -> bool {
    win::is_there(name)
}

/// What `name` can do with these files. Nothing if it is not there, or takes too long.
pub fn offers(name: &str, files: &[PathBuf]) -> Vec<Offer> {
    let ask = texts(files).map(|files| Ask::Offers { files });
    let answer = ask.and_then(|ask| asked(name, &ask, OFFERS).ok());
    answer.unwrap_or_default().offers
}

/// Hands them over.
pub fn take(name: &str, files: &[PathBuf], id: u8, at: (i32, i32)) -> Taken {
    let Some(files) = texts(files) else {
        return Taken::No;
    };
    let until = win::now() + TAKES.as_millis() as u64;
    let ask = Ask::Take {
        files,
        id,
        at,
        until,
    };
    match asked(name, &ask, TAKES + COMES) {
        Ok(answer) if answer.taken => Taken::Yes,
        Ok(_) | Err(Unheard::NotAsked) => Taken::No,
        Err(Unheard::NoAnswer) => Taken::Unknown,
    }
}

/// None if one is not text: it could not be named to the other.
fn texts(files: &[PathBuf]) -> Option<Vec<String>> {
    files
        .iter()
        .map(|f| f.to_str().map(str::to_owned))
        .collect()
}

enum Unheard {
    /// And will not be.
    NotAsked,
    NoAnswer,
}

/// The thread may still wait when nobody waits for it any more, and then ends with the other's process at the latest.
fn asked(name: &str, ask: &Ask, limit: Duration) -> Result<Answer, Unheard> {
    // Whoever is first: the thread that asks, or the end of the time for it.
    const WAITS: u8 = 0;
    const ASKED: u8 = 1;
    const GIVEN_UP: u8 = 2;
    let until = Instant::now() + limit;
    let ask = serde_json::to_vec(ask).map_err(|_| Unheard::NotAsked)?;
    let name = name.to_owned();
    let state = Arc::new(AtomicU8::new(WAITS));
    let goes_first = |state: &AtomicU8, to| state.compare_exchange(WAITS, to, SeqCst, SeqCst);
    let (say, said) = sync_channel(1);
    let asks = state.clone();
    std::thread::spawn(move || {
        let ask = || -> io::Result<Answer> {
            let mut pipe = reach(&name, until)?;
            if goes_first(&asks, ASKED).is_err() {
                return Err(io::ErrorKind::TimedOut.into());
            }
            write(&mut pipe, &ask)?;
            Ok(serde_json::from_slice(&read(&mut pipe)?)?)
        };
        let _ = say.send(ask().ok());
    });
    let answer = said.recv_timeout(limit).ok().flatten();
    answer.ok_or_else(|| match goes_first(&state, GIVEN_UP) {
        Ok(_) => Unheard::NotAsked,
        Err(_) => Unheard::NoAnswer,
    })
}

/// It may be busy with another for a moment.
fn reach(name: &str, until: Instant) -> io::Result<File> {
    loop {
        match win::open(name) {
            Err(_) if Instant::now() < until => std::thread::sleep(Duration::from_millis(4)),
            done => return done,
        }
    }
}

fn answer(
    pipe: &mut (impl Read + Write),
    provides: &impl Provides,
    limits: &Sender<Option<Instant>>,
) -> io::Result<()> {
    let limited = |is: bool| {
        let _ = limits.send(is.then(|| Instant::now() + TALKS));
    };
    let paths = |files: Vec<String>| files.into_iter().map(PathBuf::from).collect::<Vec<_>>();
    limited(true);
    let ask = read(pipe)?;
    limited(false);
    let answer = match serde_json::from_slice(&ask)? {
        Ask::Offers { files } => Answer {
            offers: provides.offers(&paths(files)),
            ..Answer::default()
        },
        // Whoever asked said by now that nothing came of it.
        Ask::Take { until, .. } if until < win::now() => Answer::default(),
        Ask::Take { files, id, at, .. } => Answer {
            taken: provides.takes(paths(files), id, at),
            ..Answer::default()
        },
        Ask::Unknown => Answer::default(),
    };
    limited(true);
    write(pipe, &serde_json::to_vec(&answer)?)?;
    // They close it once they have read it, and say nothing more.
    let _ = pipe.read(&mut [0]);
    Ok(())
}

/// Its length first.
fn write(pipe: &mut impl Write, what: &[u8]) -> io::Result<()> {
    let length = u32::try_from(what.len()).ok().filter(|n| *n <= MOST);
    let length = length.ok_or(io::ErrorKind::InvalidInput)?;
    pipe.write_all(&length.to_le_bytes())?;
    pipe.write_all(what)?;
    pipe.flush()
}

fn read(pipe: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut length = [0; 4];
    pipe.read_exact(&mut length)?;
    let length = u32::from_le_bytes(length);
    if length > MOST {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut all = Vec::new();
    // No more is set aside than comes.
    pipe.take(length.into()).read_to_end(&mut all)?;
    match all.len() == length as usize {
        true => Ok(all),
        false => Err(io::ErrorKind::UnexpectedEof.into()),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    type Got = Arc<Mutex<Vec<(Vec<PathBuf>, u8, (i32, i32))>>>;

    #[derive(Default)]
    struct One {
        taken: Got,
        slow: Duration,
    }

    impl Provides for One {
        fn offers(&self, files: &[PathBuf]) -> Vec<Offer> {
            std::thread::sleep(self.slow);
            let note = files.len().to_string();
            let name = files[0].display().to_string();
            vec![Offer {
                id: 7,
                name,
                note,
                way: 90,
            }]
        }

        fn takes(&self, files: Vec<PathBuf>, id: u8, at: (i32, i32)) -> bool {
            self.taken.lock().unwrap().push((files, id, at));
            id == 7
        }
    }

    /// No two tests, and no two runs at once, have the same.
    fn name(of: &str) -> String {
        format!("test-{of}-{}", std::process::id())
    }

    #[test]
    fn files_are_offered_something_and_handed_over() {
        let name = name("both");
        assert!(!is_served(&name));
        assert_eq!(take(&name, &["C:\\a".into()], 7, (0, 0)), Taken::No);
        let one = One::default();
        let taken = one.taken.clone();
        let served = serve(&name, one).unwrap();
        assert!(is_served(&name));
        assert!(serve(&name, One::default()).is_err());
        let files: Vec<PathBuf> = (0..20_000)
            .map(|n| format!("C:\\照片\\一个文件夹\\{n}.jpg").into())
            .collect();
        let start = Instant::now();
        let all = offers(&name, &files);
        println!("20,000 files: {:?}", start.elapsed());
        assert_eq!((all[0].note.as_str(), all[0].way), ("20000", 90));
        let start = Instant::now();
        for _ in 0..50 {
            assert_eq!(
                offers(&name, &files[..1])[0].name,
                "C:\\照片\\一个文件夹\\0.jpg"
            );
        }
        println!("one file: {:?}", start.elapsed() / 50);
        assert_eq!(take(&name, &files[..2], 7, (-5, 9)), Taken::Yes);
        assert_eq!(take(&name, &files[..2], 8, (0, 0)), Taken::No);
        assert_eq!(taken.lock().unwrap()[0], (files[..2].to_vec(), 7, (-5, 9)));
        drop(served);
        assert!(!is_served(&name) && offers(&name, &files[..1]).is_empty());
        // Another may take its place.
        serve(&name, One::default()).unwrap();
    }

    #[test]
    fn one_that_goes_away_or_talks_nonsense_disturbs_nobody() {
        let name = name("nonsense");
        let _served = serve(&name, One::default()).unwrap();
        let until = Instant::now() + Duration::from_secs(5);
        drop(reach(&name, until).unwrap());
        reach(&name, until)
            .unwrap()
            .write_all(b"\x05\0\0\0{")
            .unwrap();
        reach(&name, until).unwrap().write_all(&[255; 9]).unwrap();
        let mut later = reach(&name, until).unwrap();
        write(&mut later, br#"{"ask":"sing","song":1}"#).unwrap();
        assert_eq!(read(&mut later).unwrap(), br#"{"offers":[],"taken":false}"#);
        drop(later);
        assert_eq!(offers(&name, &["C:\\a".into()]).len(), 1);
    }

    #[test]
    fn one_that_says_nothing_does_not_keep_others_out() {
        let name = name("silent");
        let served = serve(&name, One::default()).unwrap();
        let until = Instant::now() + Duration::from_secs(5);
        let start = Instant::now();
        // One says a part of it and stays, another does not read its answer.
        let mut half = reach(&name, until).unwrap();
        half.write_all(b"\x05\0\0\0{").unwrap();
        let mut deaf = reach(&name, until).unwrap();
        write(&mut deaf, br#"{"ask":"sing"}"#).unwrap();
        drop(reach(&name, until).unwrap());
        assert!(start.elapsed() < 3 * TALKS, "{:?}", start.elapsed());
        assert_eq!(offers(&name, &["C:\\a".into()]).len(), 1);
        // Nor does one keep it from ending.
        let _stays = reach(&name, until).unwrap();
        let start = Instant::now();
        drop(served);
        assert!(start.elapsed() < Duration::from_millis(500));
        serve(&name, One::default()).unwrap();
    }

    #[test]
    fn what_was_given_up_is_not_done_later() {
        let name = name("late");
        let one = One::default();
        let taken = one.taken.clone();
        let _served = serve(&name, one).unwrap();
        let ask = |until| Ask::Take {
            files: vec!["C:\\a".into()],
            id: 7,
            at: (0, 0),
            until,
        };
        let late = asked(&name, &ask(win::now() - 100), TAKES);
        assert!(late.is_ok_and(|a| !a.taken) && taken.lock().unwrap().is_empty());
        let in_time = asked(&name, &ask(win::now() + 5_000), TAKES);
        assert!(in_time.is_ok_and(|a| a.taken));
        // Someone is there and does not answer.
        drop(_served);
        let pipe = win::Pipe::new(&name).unwrap();
        let hears = std::thread::spawn(move || {
            pipe.wait().unwrap();
            std::thread::sleep(TAKES + 2 * COMES);
        });
        let start = Instant::now();
        assert_eq!(take(&name, &["C:\\a".into()], 7, (0, 0)), Taken::Unknown);
        assert!(start.elapsed() < TAKES + 2 * COMES);
        hears.join().unwrap();
    }

    #[test]
    fn a_drag_does_not_wait_for_good() {
        let name = name("slow");
        let slow = Duration::from_secs(2);
        let one = One {
            slow,
            ..One::default()
        };
        let _served = serve(&name, one).unwrap();
        let start = Instant::now();
        assert!(offers(&name, &["C:\\a".into()]).is_empty());
        assert!(start.elapsed() < slow);
    }

    #[test]
    fn the_ring_is_there_as_long_as_it_says_so() {
        // There may be a real one on this computer.
        let was = is_here();
        let here = here().unwrap();
        assert!(is_here());
        drop(here);
        assert_eq!(is_here(), was);
    }
}
