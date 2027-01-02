//! The process with the window: this program once more. It ends with FinalTools like this one, and never without this one's
//! knowing.

use std::io::BufReader;
use std::os::windows::io::AsHandle;
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, Sender};

use super::life::Event;
use super::Way;
use crate::between::{read, write, Hello, ToWindow, WINDOW};
use crate::system;

pub struct Child {
    process: std::process::Child,
    to: Sender<ToWindow>,
}

impl Child {
    pub fn start(number: u64, hello: Hello, way: Way) -> std::io::Result<Child> {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut process = Command::new(std::env::current_exe()?)
            .arg(WINDOW)
            .env(lang::VARIABLE, lang::tag())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()?;
        let handle = process.as_handle().try_clone_to_owned()?;
        let (Some(mut input), Some(output)) = (process.stdin.take(), process.stdout.take()) else {
            return Err(std::io::ErrorKind::BrokenPipe.into());
        };
        // A thread of its own for each way: a window that hangs does not hold this process up.
        let (to, said) = channel();
        let _ = to.send(ToWindow::Hello(hello));
        std::thread::spawn(move || {
            for what in said {
                if write(&mut input, &what).is_err() {
                    return;
                }
            }
        });
        std::thread::spawn(move || {
            let mut output = BufReader::new(output);
            while let Some(what) = read(&mut output) {
                way.send(Event::Window(number, what));
            }
            system::wait_for(&handle);
            way.send(Event::Gone(number));
        });
        Ok(Child { process, to })
    }

    pub fn id(&self) -> u32 {
        self.process.id()
    }

    pub fn say(&self, what: ToWindow) {
        let _ = self.to.send(what);
    }

    pub fn kill(&mut self) {
        let _ = self.process.kill();
    }
}
