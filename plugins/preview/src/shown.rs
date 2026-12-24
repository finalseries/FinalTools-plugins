//! The process the preview is in: what is said to it and what it says back, from both sides.

use std::ffi::{OsStr, OsString};
use std::io::{self, Read, Write};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{sync_channel, SyncSender, TrySendError};
use std::time::{Duration, Instant};

use ft_plugin_guest::core::process::{read_frame, write_frame};
use ft_plugin_guest::core::wire;
use safe_read::{Action, Config, Previewer, Selected, State, View};
use serde::{Deserialize, Serialize};

/// The argument the program is started with to be this process, before the folder for the problems; and to be a reader.
pub const SHOW: &str = "--show";
pub const READ: &str = "--read";

/// How long the process has to end by itself once it is told to.
const LAST: Duration = Duration::from_secs(1);

/// Orders the process may be behind with. One that is behind with more does not listen, and another takes its place.
const WAITING: usize = 16;

/// To the process. The path of a [`Order::File`] goes along beside it as Windows has it, which need not be text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Order {
    File,
    /// Something that is no file of a disk.
    Item {
        name: String,
        size: Option<u64>,
        modified: Option<u64>,
    },
    /// A file of a kind that is not to be shown, by its name.
    Skipped(String),
    /// What was seen of this choice, once more as it is now.
    Reload(u64),
    /// Have the file of this choice brought here.
    Fetch(u64),
}

/// From it: what is to be seen now.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Seen {
    pub choice: u64,
    pub name: String,
    pub notes: Vec<String>,
    /// How many bytes were read, when there is content.
    pub content: Option<String>,
    pub size: Option<u64>,
    /// The button there is: whether it fetches the file, and what it says.
    pub button: Option<(bool, String)>,
}

impl Seen {
    fn of(view: &View) -> Seen {
        let (content, size) = match &view.state {
            State::Content(content) => {
                let last = content.parts.last();
                (last.map(|p| String::from_utf8_lossy(p).into_owned()), None)
            }
            State::Card(card) => (None, card.size),
            State::Loading | State::Fetching => (None, None),
        };
        let button = view.action();
        Seen {
            choice: view.choice,
            name: view.name.clone(),
            notes: view.notes(),
            content,
            size,
            button: button.map(|(action, says)| (action == Action::Fetch, says.into())),
        }
    }
}

/// The whole of that process's `main`. It ends when it is not listened to any more, and all it started with it.
pub fn show(problems: Option<PathBuf>) -> ! {
    safe_read::quiet();
    let _ = serve(problems, &mut io::stdin(), io::stdout());
    std::process::exit(0)
}

fn serve(
    problems: Option<PathBuf>,
    from: &mut impl Read,
    mut to: impl Write + Send + 'static,
) -> io::Result<()> {
    let mut config = Config::new(std::env::current_exe()?);
    config.arguments = vec![READ.into()];
    config.problems = problems;
    let previewer = Previewer::start(config, move |view| {
        let _ = write_frame(&mut to, &wire::encode(&Seen::of(&view), &[]));
    })?;
    while let Some(frame) = read_frame(from)? {
        let Ok((order, path)) = wire::decode::<Order>(&frame) else {
            break;
        };
        match order {
            Order::File => {
                previewer.select(Selected::File(path_of(path).into()));
            }
            Order::Item {
                name,
                size,
                modified,
            } => {
                previewer.select(Selected::Item {
                    name,
                    size,
                    modified,
                });
            }
            Order::Skipped(name) => {
                previewer.select(Selected::Skipped(name));
            }
            Order::Reload(choice) => previewer.reload(choice),
            Order::Fetch(choice) => previewer.fetch(choice),
        }
    }
    Ok(())
}

/// The order to show the file of this path.
pub(crate) fn file(path: &OsStr) -> Vec<u8> {
    let path: Vec<u8> = path.encode_wide().flat_map(u16::to_le_bytes).collect();
    wire::encode(&Order::File, &path)
}

fn path_of(bytes: &[u8]) -> OsString {
    let units = bytes.as_chunks::<2>().0.iter();
    let units: Vec<u16> = units.map(|&unit| u16::from_le_bytes(unit)).collect();
    OsString::from_wide(&units)
}

/// The process, from the plug-in's side.
pub(crate) struct Running {
    process: Child,
    /// To the thread that writes to it: one that does not listen keeps that thread waiting, and nobody else. Its input ends
    /// when this is dropped.
    input: SyncSender<Vec<u8>>,
}

impl Running {
    /// `heard` is told what it says, on a thread of its own, and nothing when it is gone.
    pub fn start(
        problems: &Path,
        mut heard: impl FnMut(Option<Seen>) + Send + 'static,
    ) -> io::Result<Running> {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut process = Command::new(std::env::current_exe()?)
            .arg(SHOW)
            .arg(problems)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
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
                let Ok((seen, _)) = wire::decode::<Seen>(&frame) else {
                    break;
                };
                heard(Some(seen));
            }
            heard(None);
        });
        Ok(Running { process, input })
    }

    /// Gives it back if the process does not listen.
    pub fn tell(&self, frame: Vec<u8>) -> Result<(), Vec<u8>> {
        self.input.try_send(frame).map_err(|e| match e {
            TrySendError::Full(frame) | TrySendError::Disconnected(frame) => frame,
        })
    }

    pub fn end(self) {
        let Running { mut process, input } = self;
        // That it is not spoken to any more is the word to end.
        drop(input);
        let since = Instant::now();
        while matches!(process.try_wait(), Ok(None)) {
            if since.elapsed() > LAST {
                let _ = process.kill();
                let _ = process.wait();
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// One that never listens, with room for one order.
    #[cfg(test)]
    pub fn deaf() -> (Running, std::sync::mpsc::Receiver<Vec<u8>>) {
        let (input, orders) = sync_channel(1);
        // Any program will do: nobody hears from it here.
        let process = Command::new("cmd")
            .args(["/c", "exit"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        (Running { process, input }, orders)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn view(state: State) -> View {
        View {
            choice: 3,
            name: "a.png".into(),
            state,
            actual: None,
            changed: false,
            gone: false,
        }
    }

    #[test]
    fn what_is_seen_says_what_the_view_does() {
        let content = safe_read::Content {
            parts: vec![Arc::from(&b"5"[..]), Arc::from(&b"9"[..])],
            coming: false,
            partial: None,
        };
        let seen = Seen::of(&view(State::Content(content)));
        assert_eq!((seen.choice, seen.content.as_deref()), (3, Some("9")));
        assert_eq!((seen.button, seen.notes.len()), (None, 0));

        let card = |why| {
            State::Card(safe_read::Card {
                why,
                size: Some(7),
                modified: None,
            })
        };
        let seen = Seen::of(&view(card(safe_read::Why::Online)));
        assert_eq!(seen.button, Some((true, "下载并预览".into())));
        assert_eq!((seen.size, seen.content), (Some(7), None));
        let seen = Seen::of(&view(card(safe_read::Why::Failed(
            safe_read::Reason::InUse,
        ))));
        assert_eq!(seen.button, Some((false, "重试".into())));
    }

    #[test]
    fn words_cross_as_they_are() {
        let item = Order::Item {
            name: "x".into(),
            size: Some(3),
            modified: None,
        };
        let skipped = Order::Skipped("a.mp4".into());
        for order in [item, skipped, Order::Reload(1), Order::Fetch(2)] {
            let frame = wire::encode(&order, &[]);
            assert_eq!(wire::decode::<Order>(&frame).unwrap().0, order);
        }
        // Half of a character stands there alone: Windows takes that for a name.
        let odd = OsString::from_wide(&[0x43, 0x3A, 0x5C, 0xD83D, 0x61]);
        for path in [OsString::from(r"C:\图片\a b.png"), odd] {
            let frame = file(&path);
            let (order, payload) = wire::decode::<Order>(&frame).unwrap();
            assert_eq!((order, path_of(payload)), (Order::File, path));
        }
    }
}
