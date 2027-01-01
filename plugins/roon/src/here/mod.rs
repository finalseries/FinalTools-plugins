//! This computer as one of Roon's speakers, without Roon's own program or Roon Bridge: a Squeezebox player, which a Roon
//! Server plays to once the person switched that on there (「设置 → Setup → Enable Squeezebox Support」).

mod air;
mod decode;
mod desk;
#[allow(unsafe_code)]
mod sound;
mod tape;
#[cfg(test)]
mod tests;
mod wire;

use std::io::{BufReader, Error, ErrorKind, Read, Result, Write};
use std::net::{IpAddr, SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use lang::tr;

use crate::air::Far;
use desk::{Of, Puts, Shared};
use wire::{Said, Stream};

const CONNECT: Duration = Duration::from_secs(5);
/// The server asks how things are every few seconds. One that says nothing for so long is gone.
const SILENT: Duration = Duration::from_secs(35);
/// How often it is told how far the song is.
const TELL: Duration = Duration::from_secs(1);
const AGAIN: Duration = Duration::from_secs(3);
/// The most the server of a song may answer before the song.
const HEAD: usize = 16 * 1024;

/// What the one who speaks with the server hears.
pub enum Heard {
    Said(Said),
    /// By the word it has for the server.
    Event(&'static [u8; 4], Of),
    /// What the server of the song with this number answered.
    Head(u64, Vec<u8>),
    /// The connection with this number ended.
    Gone(u64),
    End,
}

/// How it is with the server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    /// It is not known yet.
    Asks,
    /// It does not answer: it is off, or takes no Squeezebox players.
    Silent,
    /// It knows this computer, and the person has not switched it on there, as far as can be told.
    Known,
    /// It plays here, or could.
    On,
}

/// What it is called in Roon, unless the person calls it something else there. It is found there by this name, which stays as
/// it was first told.
pub fn name() -> String {
    static NAME: OnceLock<String> = OnceLock::new();
    let own = || std::env::var("COMPUTERNAME").ok().filter(|n| !n.is_empty());
    let name = NAME.get_or_init(|| own().unwrap_or(tr!("这台电脑", "This PC").into()));
    name.clone()
}

/// Another one than any computer or real player has, and than another copy of this has.
pub fn new_id() -> [u8; 6] {
    let mut id = [0; 6];
    id.copy_from_slice(&crate::random().to_be_bytes()[..6]);
    // For one device, and given by its owner.
    id[0] = id[0] & 0xfc | 2;
    id
}

/// This computer is a speaker for as long as this is kept.
pub struct Here {
    says: Sender<Heard>,
    ends: Arc<AtomicBool>,
    desk: Arc<Shared>,
}

impl Here {
    /// What plays rests, before the server is told to have it rest.
    pub fn hush(&self) {
        self.desk.pause(0);
    }
}

impl Drop for Here {
    fn drop(&mut self) {
        self.ends.store(true, Ordering::Relaxed);
        let _ = self.says.send(Heard::End);
    }
}

/// `id` is to be the same each time, or the server takes it for another speaker. It is heard on the TV of `far` while that is to
/// be so.
pub fn start(
    server: IpAddr,
    id: [u8; 6],
    name: String,
    far: Arc<Far>,
    on: impl Fn(Standing) + Send + 'static,
) -> Here {
    let at = SocketAddr::new(server, wire::PORT);
    start_at(at, id, name, move |desk| sound::play(desk, &far), on)
}

/// `plays` hands what is on the desk to an output, on a thread of its own.
fn start_at(
    server: SocketAddr,
    id: [u8; 6],
    name: String,
    plays: impl FnOnce(&Shared) + Send + 'static,
    on: impl Fn(Standing) + Send + 'static,
) -> Here {
    let (says, heard) = channel();
    let ends = Arc::new(AtomicBool::new(false));
    let desk = Arc::new(Shared::new(says.clone()));
    let here = Here {
        says: says.clone(),
        ends: ends.clone(),
        desk: desk.clone(),
    };
    std::thread::spawn(move || {
        let own = desk.clone();
        std::thread::spawn(move || plays(&own));
        let mut work = Work {
            server,
            id,
            name,
            says,
            heard,
            desk: desk.clone(),
            on: Box::new(on),
            standing: None,
            number: 0,
        };
        while !ends.load(Ordering::Relaxed) {
            let good = work.connection().is_ok();
            desk.stop();
            if !good && !ends.load(Ordering::Relaxed) {
                work.tell(Standing::Silent);
                work.rest();
            }
        }
        desk.close();
    });
    here
}

struct Work {
    server: SocketAddr,
    id: [u8; 6],
    name: String,
    says: Sender<Heard>,
    heard: Receiver<Heard>,
    desk: Arc<Shared>,
    on: Box<dyn Fn(Standing) + Send>,
    standing: Option<Standing>,
    number: u64,
}

impl Work {
    fn tell(&mut self, standing: Standing) {
        if self.standing != Some(standing) {
            self.standing = Some(standing);
            (self.on)(standing);
        }
    }

    /// Waits before the next try.
    fn rest(&self) {
        let by = Instant::now() + AGAIN;
        while let Some(left) = by.checked_duration_since(Instant::now()) {
            if let Ok(Heard::End) | Err(_) = self.heard.recv_timeout(left) {
                return;
            }
        }
    }

    /// Speaks with the server until that ends, by itself or because it is over.
    fn connection(&mut self) -> Result<()> {
        let mut line = TcpStream::connect_timeout(&self.server, CONNECT)?;
        line.set_nodelay(true)?;
        line.set_read_timeout(Some(SILENT))?;
        line.set_write_timeout(Some(CONNECT))?;
        line.write_all(&wire::hello(self.id))?;
        self.number += 1;
        let (number, says) = (self.number, self.says.clone());
        let mut from = BufReader::new(line.try_clone()?);
        std::thread::spawn(move || {
            while let Ok(said) = wire::next(&mut from) {
                if says.send(Heard::Said(said)).is_err() {
                    return;
                }
            }
            let _ = says.send(Heard::Gone(number));
        });
        let result = self.speak(&mut line, number);
        let _ = line.shutdown(std::net::Shutdown::Both);
        result
    }

    fn speak(&mut self, line: &mut TcpStream, number: u64) -> Result<()> {
        let mut told = Instant::now();
        loop {
            let left = TELL.saturating_sub(told.elapsed());
            let heard = match self.heard.recv_timeout(left) {
                Ok(heard) => heard,
                Err(RecvTimeoutError::Timeout) => {
                    told = Instant::now();
                    line.write_all(&wire::status(b"STMt", &self.desk.state(), 0))?;
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
            };
            match heard {
                Heard::End => return Ok(()),
                Heard::Gone(n) if n == number => return Err(ErrorKind::ConnectionReset.into()),
                Heard::Gone(_) => {}
                // What came of a song that the server took back is not for it.
                Heard::Event(_, of) if !self.desk.counts(of) => {}
                Heard::Head(turn, _) if !self.desk.counts(Of::Song(turn)) => {}
                Heard::Event(event, _) => {
                    told = Instant::now();
                    line.write_all(&wire::status(event, &self.desk.state(), 0))?;
                }
                Heard::Head(_, head) => line.write_all(&wire::answered(&head))?,
                Heard::Said(said) => self.said(line, said)?,
            }
        }
    }

    fn said(&mut self, line: &mut TcpStream, said: Said) -> Result<()> {
        let mut tell = |event| line.write_all(&wire::status(event, &self.desk.state(), 0));
        match said {
            Said::Ask(number) => {
                line.write_all(&wire::status(b"STMt", &self.desk.state(), number))?;
                if self.standing != Some(Standing::On) {
                    self.tell(Standing::Known);
                }
            }
            Said::AskName => line.write_all(&wire::name(&self.name))?,
            Said::Name(name) => {
                line.write_all(&wire::name(&name))?;
                self.name = name;
            }
            Said::Play(stream) => {
                let turn = self.desk.begin(&stream);
                tell(b"STMf")?;
                tell(b"STMc")?;
                let server = self.server.ip();
                let desk = self.desk.clone();
                let says = self.says.clone();
                std::thread::spawn(move || {
                    let mut puts = Puts {
                        desk: &desk,
                        turn,
                        good: false,
                    };
                    let done = fetch(server, &stream, &says, &mut puts);
                    // Where the connection broke the song ends, if there was one. One that cannot be read is said to be so.
                    let read = done.map_or_else(|e| e.kind() != ErrorKind::InvalidData, |()| true);
                    let good = puts.good && read;
                    desk.whole(turn, good);
                });
                self.tell(Standing::On);
            }
            Said::Continue => self.desk.go_on(),
            Said::Stop | Said::Flush => {
                self.desk.stop();
                tell(b"STMf")?;
            }
            Said::Pause(long) => {
                self.desk.pause(long);
                if long == 0 {
                    tell(b"STMp")?;
                }
            }
            Said::Go(at) => {
                self.desk.go(at);
                tell(b"STMr")?;
            }
            Said::Skip(long) => self.desk.skip(long),
            Said::Loud(loud) => {
                self.desk.loud(loud);
                self.tell(Standing::On);
            }
            Said::Other => {}
        }
        Ok(())
    }
}

/// Fetches a song and puts it on the desk.
fn fetch(server: IpAddr, stream: &Stream, says: &Sender<Heard>, puts: &mut Puts) -> Result<()> {
    let (desk, turn) = (puts.desk, puts.turn);
    let over = || Error::from(ErrorKind::ConnectionAborted);
    // Roon has its songs itself. Nobody is asked but the server the person chose.
    if stream.host.is_some_and(|host| IpAddr::V4(host) != server) {
        return Err(ErrorKind::PermissionDenied.into());
    }
    let mut line = TcpStream::connect_timeout(&(server, stream.port).into(), CONNECT)?;
    line.write_all(&stream.request)?;
    if !desk.fetches(turn, Some(line.try_clone()?)) {
        return Err(over());
    }
    let _ = says.send(Heard::Event(b"STMe", Of::Song(turn)));
    let mut from = BufReader::with_capacity(64 * 1024, line);
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        let mut byte = [0];
        from.read_exact(&mut byte)?;
        head.push(byte[0]);
        if head.len() > HEAD {
            return Err(ErrorKind::InvalidData.into());
        }
    }
    let good = head
        .split(|b| *b == b' ')
        .nth(1)
        .is_some_and(|c| c.starts_with(b"2"));
    let length = length(&head);
    let _ = says.send(Heard::Head(turn, head));
    if !good {
        return Err(ErrorKind::NotFound.into());
    }
    if !desk.may_go_on(turn) {
        return Err(over());
    }
    let mut song = Counts { from, desk, turn }.take(length?);
    decode::decode(stream.form, &mut song, puts)
}

/// How long the song is by what its server answered: up to the end of the connection when that says nothing.
fn length(head: &[u8]) -> Result<u64> {
    let head = String::from_utf8_lossy(head).to_ascii_lowercase();
    let mut length = u64::MAX;
    for (name, value) in head.lines().filter_map(|l| l.split_once(':')) {
        match name.trim() {
            // In pieces, which nobody asked for: the question is of a version without that.
            "transfer-encoding" if value.trim() != "identity" => {
                return Err(ErrorKind::Unsupported.into());
            }
            "content-length" => {
                let value = value.trim().parse();
                length = value.map_err(|_| Error::from(ErrorKind::InvalidData))?;
            }
            _ => {}
        }
    }
    Ok(length)
}

/// Tells the desk what came.
struct Counts<'a> {
    from: BufReader<TcpStream>,
    desk: &'a Shared,
    turn: u64,
}

impl Read for Counts<'_> {
    fn read(&mut self, to: &mut [u8]) -> Result<usize> {
        let count = self.from.read(to)?;
        match self.desk.came(self.turn, count) {
            true => Ok(count),
            false => Err(ErrorKind::ConnectionAborted.into()),
        }
    }
}
