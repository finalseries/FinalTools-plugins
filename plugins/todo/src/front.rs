//! The cards at the corner of the screen, from the side of the plug-in: a process of their own, started when there is one to be seen,
//! told what, and over when there is none. So what draws them takes no memory while nothing is due. What the person does there
//! comes back line by line.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::scene::{Act, Scene};

/// What starts the program as the one with the cards.
pub const WINDOW: &str = "--window";
/// After one that did not come up, or went by itself, the next is tried this much later.
const REST: Duration = Duration::from_secs(60);

#[derive(Default)]
pub struct Front {
    running: Option<Running>,
    seen: Scene,
    failed: Option<Instant>,
}

struct Running {
    to: ChildStdin,
    gone: Arc<AtomicBool>,
}

fn start(hear: impl Fn(Option<Act>) + Send + 'static) -> std::io::Result<Running> {
    let mut command = Command::new(std::env::current_exe()?);
    // Its working folder is held open for as long as it runs: not one that the store or a removal wants to move.
    command.arg(WINDOW).current_dir(std::env::temp_dir());
    command.stdin(Stdio::piped()).stdout(Stdio::piped());
    // FinalTools ends it with this one, however that ends.
    let mut child = command.stderr(Stdio::null()).spawn()?;
    let to = child.stdin.take().ok_or(std::io::ErrorKind::BrokenPipe)?;
    let from = child.stdout.take().ok_or(std::io::ErrorKind::BrokenPipe)?;
    let gone = Arc::new(AtomicBool::new(false));
    let over = gone.clone();
    std::thread::spawn(move || listen(child, from, &over, hear));
    Ok(Running { to, gone })
}

/// Hears what the person does until the process is over.
fn listen(mut child: Child, from: ChildStdout, over: &AtomicBool, hear: impl Fn(Option<Act>)) {
    for line in BufReader::new(from).lines() {
        let Ok(line) = line else { break };
        if let Ok(act) = serde_json::from_str(&line) {
            hear(Some(act));
        }
    }
    let _ = child.wait();
    over.store(true, Ordering::Release);
    hear(None);
}

impl Front {
    /// Shows this. `hear` is told what the person does there, and with none that the process is over. False when it cannot be seen,
    /// the first time of several in a row; [`Front::waits`] says when to ask again.
    pub fn show(&mut self, scene: Scene, hear: impl Fn(Option<Act>) + Send + 'static) -> bool {
        if scene.cards.is_empty() {
            // Its input ends, and with that it does.
            *self = Front::default();
            return true;
        }
        if self
            .running
            .as_ref()
            .is_some_and(|r| r.gone.load(Ordering::Acquire))
        {
            // It was not told to end.
            return self.fails();
        }
        if self.running.is_some() && self.seen == scene {
            return true;
        }
        if self.failed.is_some_and(|at| at.elapsed() < REST) {
            return true;
        }
        if self.running.is_none() {
            self.running = start(hear).ok();
        }
        let told = self.running.as_mut().is_some_and(|running| {
            let line = serde_json::to_vec(&scene).unwrap_or_default();
            running.to.write_all(&[&line[..], b"\n"].concat()).is_ok()
        });
        if !told {
            return self.fails();
        }
        self.seen = scene;
        true
    }

    fn fails(&mut self) -> bool {
        self.running = None;
        self.failed.replace(Instant::now()).is_some()
    }
}
