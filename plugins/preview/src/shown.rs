//! The process the windows are in: what is said to it and what it says back, from both sides.

use std::collections::VecDeque;
use std::ffi::{OsStr, OsString};
use std::io::{self, Read};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use ft_plugin_guest::core::process::{read_frame, write_frame};
use ft_plugin_guest::core::{preview, wire};
use preview_image::copy::{finish, Copier};
use preview_window::desk::{Likings, Rules, Subject, What};
use preview_window::{Order, Remote, Setup, Windows};
use safe_read::Config;
use serde::{Deserialize, Serialize};

/// The argument the program is started with to be this process, before the folder for the problems; to be a reader; to open
/// a file with the program it belongs to; and to copy a picture.
pub const SHOW: &str = "--show";
pub const READ: &str = "--read";
pub const OPEN: &str = "--open";
pub const COPY: &str = "--copy";

/// How long the process has to end by itself once it is told to.
const LAST: Duration = Duration::from_secs(1);
/// As much of that is for what is being copied still.
const COPIED: Duration = Duration::from_millis(800);

/// Orders the process may be behind with. One that is behind with more does not listen, and another takes its place.
const WAITING: usize = 16;

/// A [`Subject`] on its way. The path, the name and File Explorer's own name go along after the rest as Windows has them, which
/// need not be text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct About {
    folder: bool,
    /// How long the path and the name are; without a path it is on no disk.
    path: Option<usize>,
    name: usize,
    title: String,
    size: Option<u64>,
    modified: Option<u64>,
}

impl About {
    /// What goes along is added to `units`.
    fn of(subject: &Subject, units: &mut Vec<u16>) -> About {
        let mut add = |text: &OsStr| {
            let before = units.len();
            units.extend(text.encode_wide());
            units.len() - before
        };
        let path = subject.path.as_deref();
        let path = path.filter(|_| subject.what != What::Other);
        let path = path.map(&mut add);
        let name = add(&subject.name);
        units.extend(&subject.id);
        About {
            folder: subject.what == What::Folder,
            path,
            name,
            title: subject.title.clone(),
            size: subject.size,
            modified: subject.modified,
        }
    }

    fn subject(self, units: &[u16]) -> Option<Subject> {
        let (first, rest) = units.split_at_checked(self.path.unwrap_or(0))?;
        let (name, id) = rest.split_at_checked(self.name)?;
        Some(Subject {
            what: match (self.path, self.folder) {
                (None, _) => What::Other,
                (_, true) => What::Folder,
                (_, false) => What::File,
            },
            path: self.path.map(|_| OsString::from_wide(first)),
            name: OsString::from_wide(name),
            title: self.title,
            size: self.size,
            modified: self.modified,
            id: id.to_vec(),
        })
    }
}

/// An [`Order`] on its way.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Told {
    Rules {
        skip: Vec<String>,
        leave: bool,
        likings: Likings,
        /// Its tag.
        language: Option<String>,
    },
    Ask(u64),
    Show {
        about: About,
        total: u32,
        window: i64,
        spot: Option<(i32, i32)>,
        pressed: Option<u32>,
    },
    Total(u32),
    Close,
    Beside {
        number: u32,
        dark: bool,
        about: About,
    },
    BesideOver,
}

/// From it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Said {
    /// It was asked with this number, and does not hang.
    Here(u64),
    /// None follows the selection any more: the person closed it, or pinned it.
    Left,
    /// There is no window, after so many orders.
    Empty(u64),
    /// The person likes this of a format so from now on.
    Like(String, i64),
    /// This window has something of the file with this number, for FinalTools to put beside its results.
    Beside(u32, i64),
    /// There is none, for this reason.
    NotBeside(u32, String),
}

impl From<preview_window::Said> for Said {
    fn from(said: preview_window::Said) -> Said {
        match said {
            preview_window::Said::Here(number) => Said::Here(number),
            preview_window::Said::Left => Said::Left,
            preview_window::Said::Empty(orders) => Said::Empty(orders),
            preview_window::Said::Like(what, how) => Said::Like(what, how),
            preview_window::Said::Beside { number, window } => Said::Beside(number, window as i64),
            preview_window::Said::NotBeside { number, trouble } => Said::NotBeside(number, trouble),
        }
    }
}

fn encode(order: &Order) -> Vec<u8> {
    let mut units: Vec<u16> = Vec::new();
    let told = match order {
        Order::Rules(rules) => Told::Rules {
            skip: rules.skip.clone(),
            leave: rules.leave,
            likings: rules.likings.clone(),
            language: rules.language.map(|language| language.tag().into()),
        },
        Order::Ask(number) => Told::Ask(*number),
        Order::Show {
            subject,
            total,
            window,
            spot,
            pressed,
        } => Told::Show {
            about: About::of(subject, &mut units),
            total: *total,
            window: *window as i64,
            spot: *spot,
            pressed: *pressed,
        },
        Order::Total(total) => Told::Total(*total),
        Order::Close => Told::Close,
        Order::Beside {
            number,
            dark,
            subject,
        } => Told::Beside {
            number: *number,
            dark: *dark,
            about: About::of(subject, &mut units),
        },
        Order::BesideOver => Told::BesideOver,
    };
    wire::encode(&told, &preview::payload(&units))
}

/// None if nobody of this program has said it.
fn decode(frame: &[u8]) -> Option<Order> {
    let (told, units) = wire::decode::<Told>(frame).ok()?;
    let units = preview::path(units);
    Some(match told {
        Told::Rules {
            skip,
            leave,
            likings,
            language,
        } => Order::Rules(Rules {
            skip,
            leave,
            likings,
            language: language.as_deref().and_then(lang::Lang::of),
        }),
        Told::Ask(number) => Order::Ask(number),
        Told::Show {
            about,
            total,
            window,
            spot,
            pressed,
        } => Order::Show {
            subject: about.subject(&units)?,
            total,
            window: window as isize,
            spot,
            pressed,
        },
        Told::Total(total) => Order::Total(total),
        Told::Close => Order::Close,
        Told::Beside {
            number,
            dark,
            about,
        } => Order::Beside {
            number,
            dark,
            subject: about.subject(&units)?,
        },
        Told::BesideOver => Order::BesideOver,
    })
}

/// The whole of that process's `main`. It ends when it is not listened to any more, and all it started with it.
pub fn show(problems: Option<PathBuf>) -> ! {
    safe_read::quiet();
    let shown = serve(problems);
    std::process::exit(shown.is_err().into())
}

/// The whole of the `main` of the process that opens a file.
pub fn open(arguments: &[OsString]) -> ! {
    safe_read::quiet();
    preview_window::open::run(arguments)
}

fn serve(problems: Option<PathBuf>) -> io::Result<()> {
    let program = std::env::current_exe()?;
    let mut config = Config::new(&program);
    config.arguments = vec![READ.into()];
    config.problems = problems;
    // Each file has readers of its own, so there is no next one to wait for.
    config.ahead = false;
    let mut to = io::stdout();
    let picture = preview_image::body::make(Copier::new(program.clone(), COPY));
    let (windows, remote) = Windows::new(Setup {
        config,
        make: Box::new(move |new| {
            // What begins like a picture and is shown is one: of a text no format is said.
            if preview_media::body::is_media(new.content) {
                preview_media::body::make(new)
            } else if preview_archive::body::is_archive(new.content) {
                preview_archive::body::make(new)
            } else if preview_pdf::body::is_pdf(new.content) {
                preview_pdf::body::make(new)
            } else if new.content.format.is_some() {
                picture(new.content)
            } else if preview_markdown::body::is_markdown(new) {
                preview_markdown::body::make(new)
            } else {
                preview_text::body::make(new)
            }
        }),
        opener: program,
        open: OPEN,
        said: Box::new(move |said| {
            let _ = write_frame(&mut to, &wire::encode(&Said::from(said), &[]));
        }),
    })?;
    std::thread::spawn(move || listen(&mut io::stdin(), &remote));
    let ended = windows.run();
    finish(COPIED);
    ended
}

fn listen(from: &mut impl Read, remote: &Remote) {
    while let Ok(Some(frame)) = read_frame(from) {
        let Some(order) = decode(&frame) else {
            break;
        };
        remote.tell(order);
    }
    remote.end();
}

/// The orders on their way to the process.
#[derive(Default)]
struct Line {
    /// Each with whether it is about what is beside the results. There is only one that is.
    orders: VecDeque<(bool, Vec<u8>)>,
    /// There will be no more.
    ended: bool,
    /// Nobody takes them any more.
    closed: bool,
}

#[derive(Default)]
struct Orders {
    line: Mutex<Line>,
    more: Condvar,
}

impl Orders {
    fn line(&self) -> MutexGuard<'_, Line> {
        self.line.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The end of the line where they are taken.
struct Waiting(Arc<Orders>);

impl Waiting {
    /// Until there will be no more.
    fn each(self, mut to: impl FnMut(Vec<u8>) -> bool) {
        loop {
            let line = self.0.line();
            let wait = |line: &mut Line| line.orders.is_empty() && !line.ended;
            let waited = self.0.more.wait_while(line, wait);
            let next = waited
                .unwrap_or_else(PoisonError::into_inner)
                .orders
                .pop_front();
            let Some((_, frame)) = next else { return };
            if !to(frame) {
                return;
            }
        }
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        let mut line = self.0.line();
        line.closed = true;
        line.orders.clear();
    }
}

/// The end where they are given. The process has heard all of them when its input ends.
struct Input {
    orders: Arc<Orders>,
    room: usize,
}

impl Input {
    /// Whether it is on its way, and whether it is one more: of what is to be beside the results only the last counts, and one
    /// that was not written yet is not written any more. It comes after all that was said before it, as the others do.
    fn give(&self, is_beside: bool, frame: Vec<u8>) -> (bool, bool) {
        let mut line = self.orders.line();
        if line.closed {
            return (false, false);
        }
        let before = line.orders.iter().position(|(is, _)| is_beside && *is);
        if let Some(at) = before {
            line.orders.remove(at);
        } else if line.orders.len() >= self.room {
            return (false, false);
        }
        line.orders.push_back((is_beside, frame));
        self.orders.more.notify_one();
        (true, before.is_none())
    }
}

impl Drop for Input {
    fn drop(&mut self) {
        self.orders.line().ended = true;
        self.orders.more.notify_one();
    }
}

/// The process, from the plug-in's side.
pub(crate) struct Running {
    process: Child,
    /// To the thread that writes to it: one that does not listen keeps that thread waiting, and nobody else. Its input ends
    /// when this is dropped.
    input: Input,
    /// How many orders it was given.
    orders: u64,
}

impl Running {
    /// With room for so many orders.
    fn new(process: Child, room: usize) -> (Running, Waiting) {
        let orders = Arc::new(Orders::default());
        let running = Running {
            process,
            input: Input {
                orders: orders.clone(),
                room,
            },
            orders: 0,
        };
        (running, Waiting(orders))
    }

    /// `heard` is told what it says, on a thread of its own, and nothing when it is gone.
    #[cfg(not(test))]
    pub fn start(
        problems: &Path,
        mut heard: impl FnMut(Option<Said>) + Send + 'static,
    ) -> io::Result<Running> {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        // While the computer is busy a window would come after a second otherwise. It only draws: what reads the files is started
        // by it, and Windows has that be as any other program.
        const ABOVE_NORMAL_PRIORITY_CLASS: u32 = 0x8000;
        let mut process = Command::new(std::env::current_exe()?)
            .arg(SHOW)
            .arg(problems)
            .env(lang::VARIABLE, lang::tag())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW | ABOVE_NORMAL_PRIORITY_CLASS)
            .spawn()?;
        let pipes = process.stdin.take().zip(process.stdout.take());
        let (mut pipe, mut output) = pipes.ok_or(io::ErrorKind::BrokenPipe)?;
        let (running, waiting) = Running::new(process, WAITING);
        // One that is gone is heard of by the thread below.
        std::thread::spawn(move || {
            waiting.each(|frame| write_frame(&mut pipe, &frame).is_ok());
        });
        std::thread::spawn(move || {
            while let Ok(Some(frame)) = read_frame(&mut output) {
                let Ok((said, _)) = wire::decode::<Said>(&frame) else {
                    break;
                };
                heard(Some(said));
            }
            heard(None);
        });
        Ok(running)
    }

    /// False if the process does not listen.
    pub fn tell(&mut self, order: &Order) -> bool {
        let is_beside = matches!(order, Order::Beside { .. } | Order::BesideOver);
        let (told, is_more) = self.input.give(is_beside, encode(order));
        self.orders += u64::from(is_more);
        told
    }

    /// Whether it has not ended.
    pub fn is_there(&mut self) -> bool {
        matches!(self.process.try_wait(), Ok(None))
    }

    /// Whether there is nothing more to come from it, when it says that there is no window after so many orders.
    pub fn is_done(&self, orders: u64) -> bool {
        self.orders == orders
    }

    /// Has it end. That it is not spoken to any more is the word for that.
    pub fn dismiss(self) -> Leaving {
        Leaving(self.process, Instant::now())
    }

    /// The program of the tests has no windows: this one takes the orders, says nothing, and is there until it is dismissed.
    #[cfg(test)]
    pub fn start(_: &Path, _: impl FnMut(Option<Said>) + Send + 'static) -> io::Result<Running> {
        // It waits for a line that never comes.
        let mut process = Command::new("cmd")
            .args(["/c", "set /p line="])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()?;
        let pipe = process.stdin.take();
        let (running, waiting) = Running::new(process, WAITING);
        std::thread::spawn(move || {
            let _pipe = pipe;
            waiting.each(|_| true);
        });
        Ok(running)
    }

    #[cfg(test)]
    pub fn kill(&mut self) {
        self.process.kill().unwrap();
        self.process.wait().unwrap();
    }

    /// One that never listens, with room for one order.
    #[cfg(test)]
    pub fn deaf() -> (Running, Deaf) {
        // Any program will do: nobody hears from it here.
        let process = Command::new("cmd")
            .args(["/c", "exit"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let (running, waiting) = Running::new(process, 1);
        (running, Deaf(waiting))
    }
}

/// A process that was told to end, and when.
pub(crate) struct Leaving(Child, Instant);

impl Leaving {
    /// Until it has, or has had its time.
    pub fn wait(self) {
        let Leaving(mut process, since) = self;
        while matches!(process.try_wait(), Ok(None)) {
            if since.elapsed() > LAST {
                let _ = process.kill();
                let _ = process.wait();
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

/// What was said to one that does not listen.
#[cfg(test)]
pub(crate) struct Deaf(Waiting);

#[cfg(test)]
impl Deaf {
    pub fn next(&self) -> Option<Order> {
        let (_, frame) = self.0 .0.line().orders.pop_front()?;
        decode(&frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    fn there(order: &Order) -> Order {
        decode(&encode(order)).unwrap()
    }

    #[test]
    fn orders_cross_as_they_are() {
        let rules = Rules {
            skip: vec!["mp4".into(), "文".into()],
            leave: true,
            likings: [("text.wrap".to_string(), -1)].into(),
            language: Some(lang::Lang::En),
        };
        let Order::Rules(same) = there(&Order::Rules(rules.clone())) else {
            panic!("the rules");
        };
        assert_eq!(same, rules);
        assert!(matches!(there(&Order::Ask(3)), Order::Ask(3)));
        assert!(matches!(there(&Order::Total(7)), Order::Total(7)));
        assert!(matches!(there(&Order::Close), Order::Close));

        // Half of a character stands there alone: Windows takes that for a name.
        let odd = OsString::from_wide(&[0x43, 0x3A, 0x5C, 0xD83D, 0x61]);
        for (what, path) in [
            (What::File, Some(OsString::from(r"C:\图片\a b.png"))),
            (What::File, Some(odd.clone())),
            (What::Folder, Some(r"D:\".into())),
            (What::Other, None),
        ] {
            let subject = Subject {
                what,
                path,
                name: odd.clone(),
                title: "标题".into(),
                size: Some(3),
                modified: None,
                id: vec![0x3A, 0xD83D],
            };
            let order = Order::Show {
                subject: subject.clone(),
                total: 2,
                window: -5,
                spot: Some((-3, 4)),
                pressed: Some(u32::MAX),
            };
            let Order::Show {
                subject: same,
                total: 2,
                window: -5,
                spot: Some((-3, 4)),
                pressed: Some(u32::MAX),
            } = there(&order)
            else {
                panic!("{order:?}");
            };
            assert_eq!(same, subject);
            let order = Order::Beside {
                number: u32::MAX,
                dark: true,
                subject: subject.clone(),
            };
            let Order::Beside {
                number: u32::MAX,
                dark: true,
                subject: same,
            } = there(&order)
            else {
                panic!("{order:?}");
            };
            assert_eq!(same, subject);
        }
        assert!(matches!(there(&Order::BesideOver), Order::BesideOver));
        // What is on no disk has no path, whatever is said.
        let subject = Subject {
            what: What::Other,
            path: Some(r"C:\a".into()),
            name: "名称".into(),
            title: "标题".into(),
            size: None,
            modified: None,
            id: vec![0x3A, 0x3B],
        };
        let order = Order::Show {
            subject: subject.clone(),
            total: 1,
            window: 0,
            spot: None,
            pressed: None,
        };
        let Order::Show { subject: same, .. } = there(&order) else {
            panic!("{order:?}");
        };
        assert_eq!(
            same,
            Subject {
                path: None,
                ..subject
            }
        );
    }

    #[test]
    fn what_the_windows_say_crosses_as_it_is() {
        // As a number of 64 bits a window may be less than 0.
        for window in [0x1_0A2C, -2] {
            let said = Said::from(preview_window::Said::Beside { number: 7, window });
            let frame = wire::encode(&said, &[]);
            let (same, _) = wire::decode::<Said>(&frame).unwrap();
            assert_eq!(same, Said::Beside(7, window as i64));
        }
        let said = Said::from(preview_window::Said::NotBeside {
            number: 8,
            trouble: "不行".into(),
        });
        let frame = wire::encode(&said, &[]);
        let (same, _) = wire::decode::<Said>(&frame).unwrap();
        assert_eq!(same, Said::NotBeside(8, "不行".into()));
    }

    /// No window is seen for that.
    #[test]
    fn the_thread_with_the_windows_answers_when_it_is_asked() {
        let (says, said) = channel();
        let (gives, remote) = channel();
        let shown = std::thread::spawn(move || {
            let (windows, remote) = Windows::new(Setup {
                config: Config::new(Path::new("none")),
                make: Box::new(|_| panic!("there is no file")),
                opener: PathBuf::new(),
                open: OPEN,
                said: Box::new(move |s| says.send(s).unwrap()),
            })
            .unwrap();
            gives.send(remote).unwrap();
            windows.run()
        });
        let remote = remote.recv().unwrap();
        remote.tell(Order::Ask(3));
        let next = || said.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(next(), preview_window::Said::Here(3));
        assert_eq!(next(), preview_window::Said::Empty(1), "it counts");
        remote.end();
        shown.join().unwrap().unwrap();
    }

    #[test]
    fn of_what_is_beside_the_results_only_the_last_is_written() {
        let beside = |number| Order::Beside {
            number,
            dark: false,
            subject: Subject {
                what: What::File,
                path: Some(r"C:\a".into()),
                name: "a".into(),
                title: "a".into(),
                size: None,
                modified: None,
                id: Vec::new(),
            },
        };
        let (mut running, orders) = Running::deaf();
        // There is room for one, and all these are one.
        for number in 1..100 {
            assert!(running.tell(&beside(number)));
        }
        assert!(running.is_done(1));
        assert!(!running.tell(&Order::Close), "the others have to wait");
        let next = orders.next();
        assert!(matches!(next, Some(Order::Beside { number: 99, .. })));
        assert!(orders.next().is_none());

        assert!(running.tell(&beside(100)) && running.tell(&Order::BesideOver));
        assert!(matches!(orders.next(), Some(Order::BesideOver)));
        assert!(running.is_done(2));

        // Where there is no room it is not told, and nothing of it is left for later.
        assert!(running.tell(&Order::Close) && !running.tell(&beside(101)));
        assert!(matches!(orders.next(), Some(Order::Close)));
        assert!(running.tell(&Order::BesideOver) && running.is_done(4));
        assert!(matches!(orders.next(), Some(Order::BesideOver)));

        // Nobody takes them any more: no order gets there, not even in the place of one that waits.
        assert!(running.tell(&beside(102)));
        drop(orders);
        assert!(!running.tell(&beside(103)) && !running.tell(&Order::Close));
        assert!(running.is_done(5));
        running.dismiss().wait();
    }

    #[test]
    fn the_last_that_is_beside_the_results_comes_after_all_that_was_said_before_it() {
        let process = Command::new("cmd").args(["/c", "exit"]).spawn().unwrap();
        let (mut running, waiting) = Running::new(process, WAITING);
        let rules = Order::Rules(Rules::default());
        for order in [Order::BesideOver, rules, Order::BesideOver, Order::Ask(1)] {
            assert!(running.tell(&order));
        }
        assert!(running.is_done(3));
        running.dismiss().wait();
        // What was said before the end is still written.
        let mut all = Vec::new();
        waiting.each(|frame| {
            all.push(decode(&frame).unwrap());
            true
        });
        assert!(matches!(
            all[..],
            [Order::Rules(_), Order::BesideOver, Order::Ask(1)]
        ));
    }

    #[test]
    fn what_nobody_here_says_is_no_order() {
        let about = About {
            folder: false,
            path: Some(9),
            name: usize::MAX,
            title: String::new(),
            size: None,
            modified: None,
        };
        let beside = Told::Beside {
            number: 1,
            dark: false,
            about: about.clone(),
        };
        let short = Told::Show {
            about,
            total: 1,
            window: 0,
            spot: None,
            pressed: None,
        };
        assert!(decode(&wire::encode(&short, &[0; 20])).is_none());
        assert!(decode(&wire::encode(&beside, &[0; 20])).is_none());
        assert!(decode(b"").is_none());
    }
}
