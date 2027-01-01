//! What is seen, from the side of the hub. FinalTools' panel is a window of this process ([`crate::app`]). The cards at the
//! corner of the screen, and the window where FinalTools has no place for it in its panel, are a process of their own: it is
//! started when there is something to be seen, told what, and ends when it is told no more. What the person does there comes
//! back line by line.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use crate::app::{self, Ask};
use crate::desktop::{Desktop, Picks};
use crate::hub::Hub;
use crate::scene::{Scene, Show};
use crate::win;

/// What starts the program as the one with the windows.
pub const WINDOW: &str = "--window";

#[derive(Default)]
pub struct Front {
    running: Arc<Mutex<Option<Running>>>,
    started: AtomicU64,
}

struct Running {
    number: u64,
    to: ChildStdin,
    /// Which choice it was told of, and which window it brought to the front.
    picks: u64,
    raised: u64,
}

fn tell(to: &mut ChildStdin, show: &Show) -> std::io::Result<()> {
    let mut line = serde_json::to_vec(show)?;
    line.push(b'\n');
    to.write_all(&line)
}

impl Front {
    fn start(&self, hub: &Arc<Hub>) -> std::io::Result<Running> {
        let mut command = Command::new(std::env::current_exe()?);
        // Its working folder is held open for as long as it runs: not one that the store or a removal wants to move.
        command.arg(WINDOW).current_dir(std::env::temp_dir());
        command.env(lang::VARIABLE, lang::tag());
        command.stdin(Stdio::piped()).stdout(Stdio::piped());
        // FinalTools ends it with this one, however that ends.
        let mut child = command.stderr(Stdio::null()).spawn()?;
        let to = child.stdin.take().ok_or(std::io::ErrorKind::BrokenPipe)?;
        let from = child.stdout.take().ok_or(std::io::ErrorKind::BrokenPipe)?;
        let number = self.started.fetch_add(1, Ordering::Relaxed) + 1;
        let (hub, running) = (hub.clone(), self.running.clone());
        std::thread::spawn(move || listen(child, from, number, &hub, &running));
        Ok(Running {
            number,
            to,
            picks: 0,
            raised: 0,
        })
    }
}

/// Hears what the person does until the process is over.
fn listen(
    mut child: Child,
    from: std::process::ChildStdout,
    number: u64,
    hub: &Arc<Hub>,
    running: &Mutex<Option<Running>>,
) {
    for line in BufReader::new(from).lines() {
        let Ok(line) = line else { break };
        if let Ok(act) = serde_json::from_str(&line) {
            hub.act(act);
        }
    }
    let _ = child.wait();
    let mut running = running.lock().unwrap_or_else(PoisonError::into_inner);
    // Unless it was told to end, it did so by itself.
    if running.as_ref().is_some_and(|r| r.number == number) {
        *running = None;
        drop(running);
        hub.front_gone();
    }
}

impl Desktop for Front {
    fn show(&self, scene: &Scene, picks: &Picks, hub: &Arc<Hub>) {
        if scene.board.as_ref().is_some_and(|b| b.hosted) {
            app::ask(Ask::Show(Box::new(scene.clone()), picks.clone()));
            let cards = Scene {
                dark: scene.dark,
                language: scene.language.clone(),
                board: None,
                cards: scene.cards.clone(),
            };
            return self.windows(&cards, &Picks::default(), hub);
        }
        self.windows(scene, picks, hub);
    }

    fn over(&self) {
        *self.running.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
}

impl Front {
    /// Shows this in the other process.
    fn windows(&self, scene: &Scene, picks: &Picks, hub: &Arc<Hub>) {
        let running = self.running.lock();
        let mut running = running.unwrap_or_else(PoisonError::into_inner);
        if scene.is_empty() {
            // Its input ends, and with that it does.
            *running = None;
            return;
        }
        if running.is_none() {
            *running = self.start(hub).ok();
        }
        let Some(front) = &mut *running else {
            drop(running);
            return hub.front_gone();
        };
        if let Some(board) = &scene.board {
            if board.raised != front.raised {
                front.raised = board.raised;
                // FinalTools let this process come to the front, and it passes that on.
                win::let_front();
            }
        }
        let mut told = Ok(());
        if picks.count != front.picks {
            front.picks = picks.count;
            told = tell(&mut front.to, &Show::Picks(picks.all.to_vec()));
        }
        // One that is gone is heard of by `listen`.
        let _ = told.and_then(|()| tell(&mut front.to, &Show::Scene(Box::new(scene.clone()))));
    }
}
