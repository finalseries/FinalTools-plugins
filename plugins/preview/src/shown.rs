//! The process the windows are in: what is said to it and what it says back, from both sides.

use std::ffi::{OsStr, OsString};
use std::io::{self, Read};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{sync_channel, SyncSender};
use std::time::{Duration, Instant};

use ft_plugin_guest::core::process::{read_frame, write_frame};
use ft_plugin_guest::core::wire;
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

/// An [`Order`] on its way. The path, the name and File Explorer's own name go along beside [`Told::Show`] as Windows has
/// them, which need not be text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Told {
    Rules {
        skip: Vec<String>,
        leave: bool,
        likings: Likings,
    },
    Show {
        folder: bool,
        /// How long the path and the name are; without a path it is on no disk.
        path: Option<usize>,
        name: usize,
        title: String,
        size: Option<u64>,
        modified: Option<u64>,
        total: u32,
        window: i64,
        spot: Option<(i32, i32)>,
        pressed: Option<u32>,
    },
    Total(u32),
    Close,
}

/// From it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Said {
    /// None follows the selection any more: the person closed it, or pinned it.
    Left,
    /// There is no window, after so many orders.
    Empty(u64),
    /// The person likes this of a format so from now on.
    Like(String, i64),
}

impl From<preview_window::Said> for Said {
    fn from(said: preview_window::Said) -> Said {
        match said {
            preview_window::Said::Left => Said::Left,
            preview_window::Said::Empty(orders) => Said::Empty(orders),
            preview_window::Said::Like(what, how) => Said::Like(what, how),
        }
    }
}

fn encode(order: &Order) -> Vec<u8> {
    let mut beside: Vec<u16> = Vec::new();
    let told = match order {
        Order::Rules(rules) => Told::Rules {
            skip: rules.skip.clone(),
            leave: rules.leave,
            likings: rules.likings.clone(),
        },
        Order::Show {
            subject,
            total,
            window,
            spot,
            pressed,
        } => {
            let mut add = |text: &OsStr| {
                let before = beside.len();
                beside.extend(text.encode_wide());
                beside.len() - before
            };
            let path = subject.path.as_deref();
            let path = path.filter(|_| subject.what != What::Other);
            let path = path.map(&mut add);
            let name = add(&subject.name);
            beside.extend(&subject.id);
            Told::Show {
                folder: subject.what == What::Folder,
                path,
                name,
                title: subject.title.clone(),
                size: subject.size,
                modified: subject.modified,
                total: *total,
                window: *window as i64,
                spot: *spot,
                pressed: *pressed,
            }
        }
        Order::Total(total) => Told::Total(*total),
        Order::Close => Told::Close,
    };
    let beside: Vec<u8> = beside.into_iter().flat_map(u16::to_le_bytes).collect();
    wire::encode(&told, &beside)
}

/// None if nobody of this program has said it.
fn decode(frame: &[u8]) -> Option<Order> {
    let (told, beside) = wire::decode::<Told>(frame).ok()?;
    Some(match told {
        Told::Rules {
            skip,
            leave,
            likings,
        } => Order::Rules(Rules {
            skip,
            leave,
            likings,
        }),
        Told::Show {
            folder,
            path,
            name,
            title,
            size,
            modified,
            total,
            window,
            spot,
            pressed,
        } => {
            let units = beside.as_chunks::<2>().0.iter();
            let units: Vec<u16> = units.map(|&unit| u16::from_le_bytes(unit)).collect();
            let (first, rest) = units.split_at_checked(path.unwrap_or(0))?;
            let (name, id) = rest.split_at_checked(name)?;
            let subject = Subject {
                what: match (path, folder) {
                    (None, _) => What::Other,
                    (_, true) => What::Folder,
                    (_, false) => What::File,
                },
                path: path.map(|_| OsString::from_wide(first)),
                name: OsString::from_wide(name),
                title,
                size,
                modified,
                id: id.to_vec(),
            };
            Order::Show {
                subject,
                total,
                window: window as isize,
                spot,
                pressed,
            }
        }
        Told::Total(total) => Order::Total(total),
        Told::Close => Order::Close,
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

/// The process, from the plug-in's side.
pub(crate) struct Running {
    process: Child,
    /// To the thread that writes to it: one that does not listen keeps that thread waiting, and nobody else. Its input ends
    /// when this is dropped.
    input: SyncSender<Vec<u8>>,
    /// How many orders it was given.
    orders: u64,
}

impl Running {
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
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW | ABOVE_NORMAL_PRIORITY_CLASS)
            .spawn()?;
        let pipes = process.stdin.take().zip(process.stdout.take());
        let (mut pipe, mut output) = pipes.ok_or(io::ErrorKind::BrokenPipe)?;
        let (input, orders) = sync_channel::<Vec<u8>>(WAITING);
        std::thread::spawn(move || {
            // One that is gone is heard of by the thread below.
            while let Ok(frame) = orders.recv() {
                if write_frame(&mut pipe, &frame).is_err() {
                    return;
                }
            }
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
        Ok(Running {
            process,
            input,
            orders: 0,
        })
    }

    /// False if the process does not listen.
    pub fn tell(&mut self, order: &Order) -> bool {
        if self.input.try_send(encode(order)).is_err() {
            return false;
        }
        self.orders += 1;
        true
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
        let (input, orders) = sync_channel::<Vec<u8>>(WAITING);
        std::thread::spawn(move || {
            let _pipe = pipe;
            while orders.recv().is_ok() {}
        });
        Ok(Running {
            process,
            input,
            orders: 0,
        })
    }

    #[cfg(test)]
    pub fn kill(&mut self) {
        self.process.kill().unwrap();
        self.process.wait().unwrap();
    }

    /// One that never listens, with room for one order.
    #[cfg(test)]
    pub fn deaf() -> (Running, Deaf) {
        let (input, orders) = sync_channel(1);
        // Any program will do: nobody hears from it here.
        let process = Command::new("cmd")
            .args(["/c", "exit"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let running = Running {
            process,
            input,
            orders: 0,
        };
        (running, Deaf(orders))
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
pub(crate) struct Deaf(std::sync::mpsc::Receiver<Vec<u8>>);

#[cfg(test)]
impl Deaf {
    pub fn next(&self) -> Option<Order> {
        decode(&self.0.try_recv().ok()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn there(order: &Order) -> Order {
        decode(&encode(order)).unwrap()
    }

    #[test]
    fn orders_cross_as_they_are() {
        let rules = Rules {
            skip: vec!["mp4".into(), "文".into()],
            leave: true,
            likings: [("text.wrap".to_string(), -1)].into(),
        };
        let Order::Rules(same) = there(&Order::Rules(rules.clone())) else {
            panic!("the rules");
        };
        assert_eq!(same, rules);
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
        }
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
    fn what_nobody_here_says_is_no_order() {
        let short = Told::Show {
            folder: false,
            path: Some(9),
            name: usize::MAX,
            title: String::new(),
            size: None,
            modified: None,
            total: 1,
            window: 0,
            spot: None,
            pressed: None,
        };
        assert!(decode(&wire::encode(&short, &[0; 20])).is_none());
        assert!(decode(b"").is_none());
    }
}
