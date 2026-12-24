//! The process the preview is in: what is said to it and what it says back, from both sides.

use std::io::{self, Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{sync_channel, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use ft_plugin_guest::core::process::{read_frame, write_frame};
use ft_plugin_guest::core::wire;
use ft_plugin_guest::Remote;
use safe_read::{Action, Config, Previewer, Selected, State, View};
use serde::{Deserialize, Serialize};

use crate::panel;

/// The argument the program is started with to be this process, before the folder for the problems; and to be a reader.
pub const SHOW: &str = "--show";
pub const READ: &str = "--read";

/// How long the process has to end by itself once it is told to.
const LAST: Duration = Duration::from_secs(1);

/// Orders the process may be behind with. One that is behind with more does not listen, and another takes its place.
const WAITING: usize = 16;

/// To the process.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Order {
    File(String),
    /// Something that is no file of a disk.
    Item {
        name: String,
        size: u64,
    },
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
        let Ok((order, _)) = wire::decode::<Order>(&frame) else {
            break;
        };
        match order {
            Order::File(path) => {
                previewer.select(Selected::File(path.into()));
            }
            Order::Item { name, size } => {
                let (size, modified) = (Some(size), None);
                previewer.select(Selected::Item {
                    name,
                    size,
                    modified,
                });
            }
            Order::Reload(choice) => previewer.reload(choice),
            Order::Fetch(choice) => previewer.fetch(choice),
        }
    }
    Ok(())
}

/// The plug-in's side: the process, while there is one, and the panel that shows what it says.
#[derive(Default)]
pub(crate) struct Preview {
    running: Option<Running>,
    panel: Arc<Mutex<Panel>>,
}

struct Running {
    process: Child,
    /// To the thread that writes to it: one that does not listen keeps that thread waiting, and nobody else. Its input ends
    /// when this is dropped.
    input: SyncSender<Vec<u8>>,
}

#[derive(Default)]
struct Panel {
    /// None while it is closed.
    remote: Option<Remote>,
    /// Counts the processes: only the last one is heard.
    process: u64,
    /// Whether that one is there still.
    alive: bool,
}

impl Preview {
    pub fn open(&mut self, remote: Remote) {
        remote.ui(panel::empty(None));
        lock(&self.panel).remote = Some(remote);
    }

    /// The button `id` was pressed. One of a process before this one says nothing about what this one shows.
    pub fn press(&mut self, id: &str, problems: &Path) {
        if let Some((process, order)) = panel::pressed(id) {
            if process == lock(&self.panel).process {
                self.tell(&order, problems);
            }
        }
    }

    /// Starts the process if there is none. One that broke is not started again before something is chosen.
    pub fn tell(&mut self, order: &Order, problems: &Path) {
        let chooses = matches!(order, Order::File(_) | Order::Item { .. });
        let mut frame = wire::encode(order, &[]);
        if lock(&self.panel).alive {
            if let Some(running) = &self.running {
                frame = match running.input.try_send(frame) {
                    Ok(()) => return,
                    Err(TrySendError::Full(frame) | TrySendError::Disconnected(frame)) => frame,
                };
                if !chooses {
                    // Another one would not know what the button is about.
                    self.close_process();
                    lock(&self.panel).say("预览没有响应，请重新选择文件");
                }
            }
        }
        if !chooses {
            return;
        }
        self.close_process();
        match self.start(problems) {
            Ok(running) => {
                let _ = running.input.try_send(frame);
                self.running = Some(running);
            }
            Err(_) => lock(&self.panel).say("预览没有启动，请再试一次"),
        }
    }

    fn start(&self, problems: &Path) -> io::Result<Running> {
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
        let number = {
            let mut panel = lock(&self.panel);
            panel.process += 1;
            panel.alive = true;
            panel.process
        };
        let panel = self.panel.clone();
        std::thread::spawn(move || {
            while let Ok(Some(frame)) = read_frame(&mut output) {
                let Ok((seen, _)) = wire::decode::<Seen>(&frame) else {
                    break;
                };
                let panel = lock(&panel);
                if panel.process != number {
                    return;
                }
                if let Some(remote) = &panel.remote {
                    remote.ui(panel::of(&seen, number));
                }
            }
            let mut panel = lock(&panel);
            if panel.process == number {
                panel.alive = false;
                panel.say("预览意外结束了，请重新选择文件");
            }
        });
        Ok(Running { process, input })
    }

    /// The panel closes, and the preview with it. Nobody waits for that.
    pub fn close(&mut self) {
        lock(&self.panel).remote = None;
        self.close_process();
    }

    fn close_process(&mut self) {
        if let Some(running) = self.forget() {
            std::thread::spawn(|| running.end());
        }
    }

    /// The same for the last time, when nobody is left to see to it later.
    pub fn end(&mut self) {
        if let Some(running) = self.forget() {
            running.end();
        }
    }

    fn forget(&mut self) -> Option<Running> {
        let mut panel = lock(&self.panel);
        panel.process += 1;
        panel.alive = false;
        self.running.take()
    }
}

impl Running {
    fn end(self) {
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
}

impl Panel {
    fn say(&self, what: &str) {
        if let Some(remote) = &self.remote {
            remote.ui(panel::empty(Some(what)));
        }
    }
}

fn lock(panel: &Mutex<Panel>) -> MutexGuard<'_, Panel> {
    panel.lock().unwrap_or_else(PoisonError::into_inner)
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
    fn one_that_does_not_listen_is_ended_when_a_button_does_not_reach_it() {
        let (input, _orders) = sync_channel(1);
        // Any program will do: nobody hears from it here.
        let process = Command::new("cmd")
            .args(["/c", "exit"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let mut preview = Preview {
            running: Some(Running { process, input }),
            ..Preview::default()
        };
        lock(&preview.panel).alive = true;
        let nowhere = Path::new("");
        preview.tell(&Order::Reload(1), nowhere);
        assert!(preview.running.is_some(), "it was told");
        preview.tell(&Order::Fetch(1), nowhere);
        assert!(preview.running.is_none());
        let panel = lock(&preview.panel);
        // What it still says is not heard, nor is a button of its.
        assert_eq!((panel.process, panel.alive), (1, false));
    }

    #[test]
    fn words_cross_as_they_are() {
        for order in [
            Order::File(r"C:\图片\a b.png".into()),
            Order::Item {
                name: "x".into(),
                size: 3,
            },
            Order::Reload(1),
            Order::Fetch(2),
        ] {
            let frame = wire::encode(&order, &[]);
            assert_eq!(wire::decode::<Order>(&frame).unwrap().0, order);
        }
    }
}
