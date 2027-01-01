//! What other devices ask of this one: who it is, and whether it takes their files.

use std::collections::BTreeMap;
use std::io::{BufReader, ErrorKind, Read, Result, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use lang::{trf, Text};
use ring::digest::{Context, SHA256};
use rustls::{ServerConnection, StreamOwned};

use crate::both::Both;
use crate::client::{keep_alive, Address, PIECE};
use crate::desk::{About, Question};
use crate::http::{address, Body, Conn, Head, Stop, Wire};
use crate::hub::{what, Hub, Listen, Stage, Transfer, CANCELLED};
use crate::names::{new_folder, parts, Coming};
use crate::proto::{clean, Accepted, FileInfo, Info, Offer, BASE, MAX_FILES, MAX_MESSAGE};
use crate::scene::{Answer, Look};
use crate::settings::{folder, Trusted};
use crate::tls::{fingerprint, hex, secret};
use crate::win::compose;

/// Connections at once. Each has a thread.
const MAX_CONNECTIONS: usize = 64;
/// For the next bytes of a request, and for the next request on a connection.
const PATIENCE: Duration = Duration::from_secs(60);
/// Bytes of a small question, and of one that names files.
const SMALL: usize = 64 << 10;
const LARGE: usize = 16 << 20;
/// How often one file may be sent anew after it came damaged.
const TRIES: u8 = 3;
/// How long an accepted transfer may be without any file coming.
const IDLE: Duration = Duration::from_secs(60);
const LOOK: Duration = Duration::from_millis(500);
/// How often the window hears of a file on its way.
const FRAME: Duration = Duration::from_millis(120);

/// There is room for one transfer to this device at a time, as with the other LocalSend programs.
#[derive(Default)]
pub enum Slot {
    #[default]
    Free,
    /// The person is asked, or reads a message.
    Asking {
        id: String,
        ip: IpAddr,
        gone: Arc<AtomicBool>,
    },
    Open(Session),
}

pub struct Session {
    id: String,
    ip: IpAddr,
    transfer: u64,
    /// Where the sender listens itself.
    back: (Address, Option<String>),
    files: BTreeMap<String, Part>,
    /// Pending or coming, including files that may be retried.
    remaining: usize,
    root: PathBuf,
    /// The new folders the sent ones became.
    folders: Arc<Mutex<BTreeMap<String, PathBuf>>>,
    stop: Arc<Stop>,
    touched: Instant,
}

struct Part {
    info: FileInfo,
    token: String,
    stage: PartStage,
    tries: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PartStage {
    Pending,
    Coming,
    Here,
    Lost,
}

impl Slot {
    /// The transfer that comes in now.
    pub fn transfer(&self) -> Option<u64> {
        match self {
            Slot::Open(session) => Some(session.transfer),
            _ => None,
        }
    }

    /// Ends what comes in; where to say so, to whom, and the session's name.
    pub fn take(&mut self) -> Option<(Address, Option<String>, String)> {
        match std::mem::take(self) {
            Slot::Open(session) => {
                session.stop.stop();
                let (at, only) = session.back;
                Some((at, only, session.id))
            }
            other => {
                *self = other;
                None
            }
        }
    }
}

pub struct Server {
    pub port: u16,
    at: SocketAddr,
    over: Arc<AtomicBool>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.over.store(true, Ordering::Relaxed);
        // It waits for a connection, so it gets one.
        let _ = TcpStream::connect_timeout(&self.at, Duration::from_secs(1));
    }
}

impl Server {
    pub fn start(hub: &Arc<Hub>, listen: Listen) -> Result<Server> {
        let identity = hub.identity().ok_or(ErrorKind::Other)?;
        let config = identity.server().ok_or(ErrorKind::Other)?;
        // LocalSend's own program may have the port. The others are told which one it is.
        let listener = TcpListener::bind((listen.ip, listen.port))
            .or_else(|_| TcpListener::bind((listen.ip, 0)))?;
        let port = listener.local_addr()?.port();
        let own = if listen.ip.is_unspecified() {
            std::net::Ipv4Addr::LOCALHOST
        } else {
            listen.ip
        };
        let over: Arc<AtomicBool> = Arc::default();
        let server = Server {
            port,
            at: (own, port).into(),
            over: over.clone(),
        };
        let (hub, count) = (hub.clone(), Arc::new(AtomicUsize::new(0)));
        std::thread::spawn(move || {
            for tcp in listener.incoming() {
                if over.load(Ordering::Relaxed) {
                    return;
                }
                let Ok(tcp) = tcp else {
                    std::thread::sleep(Duration::from_millis(50));
                    continue;
                };
                let one = One::new(&count);
                if one.0.load(Ordering::Relaxed) > MAX_CONNECTIONS {
                    continue;
                }
                let (hub, config) = (hub.clone(), config.clone());
                std::thread::spawn(move || {
                    let _one = one;
                    if let (Ok(tls), Ok(from)) = (ServerConnection::new(config), tcp.peer_addr()) {
                        let conn = Conn::Server(Box::new(StreamOwned::new(tls, tcp.into())));
                        let wire = BufReader::with_capacity(16 << 10, conn);
                        let _ = Visit {
                            hub,
                            wire,
                            ip: from.ip(),
                        }
                        .serve();
                    }
                });
            }
        });
        Ok(server)
    }
}

/// One of the connections that are counted.
struct One(Arc<AtomicUsize>);

impl One {
    fn new(count: &Arc<AtomicUsize>) -> One {
        count.fetch_add(1, Ordering::Relaxed);
        One(count.clone())
    }
}

impl Drop for One {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

/// A status, and what is said with it.
struct Reply(u16, Vec<u8>);

impl Reply {
    fn why(status: u16, why: &str) -> Reply {
        let body = serde_json::json!({ "message": why });
        Reply(status, body.to_string().into_bytes())
    }

    fn json(what: &impl serde::Serialize) -> Reply {
        Reply(200, serde_json::to_vec(what).unwrap_or_default())
    }
}

/// How one file came.
#[derive(Debug)]
enum Came {
    Whole(PathBuf),
    Damaged,
    Lost,
}

/// One connection.
struct Visit {
    hub: Arc<Hub>,
    wire: Wire,
    ip: IpAddr,
}

impl Visit {
    fn serve(&mut self) -> Result<()> {
        keep_alive(self.wire.get_ref().tcp());
        let tcp = self.wire.get_ref().tcp();
        tcp.set_read_timeout(Some(PATIENCE))?;
        tcp.set_write_timeout(Some(PATIENCE))?;
        while let Some(head) = Head::read(&mut self.wire)? {
            let mut read = false;
            let reply = self.answer(&head, &mut read)?;
            // What was not read is in the way of the next request.
            let last = head.last() || !read;
            self.reply(&reply, last)?;
            if last {
                return self.leave();
            }
        }
        Ok(())
    }

    fn reply(&mut self, Reply(status, body): &Reply, last: bool) -> Result<()> {
        let name = match status {
            200 => "OK",
            204 => "No Content",
            400 => "Bad Request",
            403 => "Forbidden",
            404 => "Not Found",
            409 => "Conflict",
            422 => "Unprocessable Content",
            _ => "Internal Server Error",
        };
        let mut head = format!("HTTP/1.1 {status} {name}\r\n");
        if *status != 204 {
            head += &format!("Content-Length: {}\r\n", body.len());
        }
        if !body.is_empty() {
            head += "Content-Type: application/json\r\n";
        }
        head += if last {
            "Connection: close\r\n\r\n"
        } else {
            "\r\n"
        };
        let to = self.wire.get_mut();
        to.write_all(head.as_bytes())?;
        to.write_all(body)?;
        to.flush()
    }

    /// Closes the connection so that the answer still arrives: Windows takes it back when there is something unread.
    fn leave(&mut self) -> Result<()> {
        let conn = self.wire.get_mut();
        if let Conn::Server(tls) = conn {
            tls.conn.send_close_notify();
            tls.flush()?;
        }
        let mut tcp = conn.tcp().clone();
        tcp.shutdown(std::net::Shutdown::Write)?;
        tcp.set_read_timeout(Some(Duration::from_secs(1)))?;
        let (by, mut waste) = (Instant::now() + Duration::from_secs(2), vec![0; PIECE]);
        while Instant::now() < by && tcp.read(&mut waste)? > 0 {}
        Ok(())
    }

    /// The fingerprint of the certificate that was shown.
    fn shown(&self) -> Option<String> {
        self.wire.get_ref().certificate().map(fingerprint)
    }

    /// `read` is set once the whole request was read.
    fn answer(&mut self, head: &Head, read: &mut bool) -> Result<Reply> {
        let (path, asked) = address(&head.first[1]);
        let Some(what) = path.strip_prefix(BASE) else {
            return Ok(Reply::why(404, "Not found"));
        };
        match (head.first[0].as_str(), what) {
            ("GET", "info") => {
                self.body(head)?.all(SMALL)?;
                *read = true;
                Ok(self.who())
            }
            ("POST", "register") => {
                let Some(info) = self.json::<Info>(head, SMALL)? else {
                    return Ok(Reply::why(400, "Invalid body"));
                };
                *read = true;
                self.registered(&info);
                Ok(self.who())
            }
            ("POST", "prepare-upload") => {
                let Some(offer) = self.json::<Offer>(head, LARGE)? else {
                    return Ok(Reply::why(400, "Invalid body"));
                };
                *read = true;
                Ok(self.offered(offer))
            }
            ("POST", "upload") => {
                let get = |name| asked.get(name).cloned();
                let (Some(session), Some(file), Some(token)) =
                    (get("sessionId"), get("fileId"), get("token"))
                else {
                    return Ok(Reply::why(400, "Missing parameters"));
                };
                self.upload(head, &session, &file, &token, read)
            }
            ("POST", "cancel") => {
                self.body(head)?.all(SMALL)?;
                *read = true;
                self.cancel(asked.get("sessionId").map(String::as_str));
                Ok(Reply(200, Vec::new()))
            }
            _ => Ok(Reply::why(404, "Not found")),
        }
    }

    fn body(&mut self, head: &Head) -> Result<Body<'_, Wire>> {
        let length = head.length()?;
        if head.waits() {
            let to = self.wire.get_mut();
            to.write_all(b"HTTP/1.1 100 Continue\r\n\r\n")?;
            to.flush()?;
        }
        Ok(Body::new(&mut self.wire, length))
    }

    fn json<T: serde::de::DeserializeOwned>(
        &mut self,
        head: &Head,
        max: usize,
    ) -> Result<Option<T>> {
        let body = match self.body(head)?.all(max) {
            Err(e) if e.kind() == ErrorKind::InvalidData => return Ok(None),
            body => body?,
        };
        Ok(serde_json::from_slice(&body).ok())
    }

    fn who(&self) -> Reply {
        match self.hub.info() {
            Some(info) => Reply::json(&info),
            None => Reply::why(500, "Not ready"),
        }
    }

    /// A device tells that it is there. One that shows the certificate it speaks of is believed; another is asked where it
    /// says it listens.
    fn registered(&self, info: &Info) {
        let at = Address {
            ip: self.ip,
            port: info.port,
            secure: info.protocol != "http",
        };
        if info.port == 0 {
            return;
        }
        match self.shown() {
            Some(shown) if at.secure && shown.eq_ignore_ascii_case(&info.fingerprint) => {
                let mut info = info.clone();
                info.fingerprint = shown;
                self.hub.seen(&info, at);
            }
            _ => self.hub.probe(at),
        }
    }

    fn offered(&mut self, mut offer: Offer) -> Reply {
        if !self.hub.state().settings.receive {
            return Reply::why(403, "Not receiving");
        }
        if offer.files.is_empty() || offer.files.len() > MAX_FILES {
            return Reply::why(400, "No files, or too many");
        }
        let shown = self.shown();
        if let Some(shown) = &shown {
            if !shown.eq_ignore_ascii_case(&offer.info.fingerprint) {
                return Reply::why(403, "Fingerprint does not match the certificate");
            }
        }
        for file in offer.files.values_mut() {
            compose(&mut file.file_name);
        }
        let (id, gone) = (secret(), Arc::new(AtomicBool::new(false)));
        {
            let mut state = self.hub.state();
            if !matches!(state.slot, Slot::Free) {
                return Reply::why(409, "Blocked by another session");
            }
            state.slot = Slot::Asking {
                id: id.clone(),
                ip: self.ip,
                gone: gone.clone(),
            };
        }
        // Whatever happens from here on, the slot is not left as it is.
        let free = Free(self.hub.clone(), id.clone());
        let alias = Some(clean(&offer.info.alias, 40)).filter(|a| !a.is_empty());
        let who = alias.unwrap_or_else(|| self.ip.to_string());
        let model = offer.info.device_model.as_deref().unwrap_or_default();
        let look = Look::of(offer.info.device_type.as_deref(), model);
        let secure = shown.is_some();
        let mut files = offer.files.values();
        if let (Some(message), None) = (files.next().and_then(FileInfo::message), files.next()) {
            if message.len() <= MAX_MESSAGE {
                let about = About::Text(message.into());
                return self.hub.change(|state| {
                    // Until the person has read some of them.
                    if state.crowded() {
                        state.show_again();
                        return Reply::why(409, "Too many messages");
                    }
                    state.put(&who, look, secure, about);
                    Reply(204, Vec::new())
                });
            }
        }
        let trusted = shown
            .as_ref()
            .is_some_and(|s| self.hub.state().settings.trusts(s));
        let (answer, card) = match trusted {
            true => (Answer::Yes, None),
            false => {
                let (answer, card) = self.ask(&who, look, &offer, secure, &gone);
                (answer, Some(card))
            }
        };
        let drop_card = || _ = card.map(|card| self.hub.drop_note(card));
        if answer == Answer::No {
            return Reply::why(403, "Rejected");
        }
        if gone.load(Ordering::Relaxed) {
            drop_card();
            return Reply::why(403, "Rejected");
        }
        let always = answer == Answer::Always;
        let accepted = self.accept(&id, (who, look, card), offer, shown, always);
        if accepted.is_none() {
            drop_card();
        }
        drop(free);
        accepted.map_or_else(|| Reply::why(403, "Rejected"), |a| Reply::json(&a))
    }

    fn ask(
        &mut self,
        who: &str,
        look: Look,
        offer: &Offer,
        secure: bool,
        gone: &AtomicBool,
    ) -> (Answer, u64) {
        let question = Question::new(offer);
        let conn = self.wire.get_mut();
        let mut left = || {
            if conn.gone() {
                gone.store(true, Ordering::Relaxed);
            }
            gone.load(Ordering::Relaxed)
        };
        self.hub.ask(who, look, secure, question, &mut left)
    }

    fn accept(
        &self,
        id: &str,
        (who, look, card): (String, Look, Option<u64>),
        offer: Offer,
        shown: Option<String>,
        always: bool,
    ) -> Option<Accepted> {
        let names = offer.files.values().map(|f| f.file_name.as_str());
        let what = what(offer.files.len(), names);
        let sizes = offer.files.values().map(|f| f.size);
        let mut transfer = Transfer::new(false, &who, what, sizes.fold(0, u64::saturating_add));
        transfer.stage = Stage::Moving;
        let stop = transfer.stop.clone();
        let part = |(name, info)| {
            let part = Part {
                info,
                token: secret(),
                stage: PartStage::Pending,
                tries: 0,
            };
            (name, part)
        };
        let files: BTreeMap<String, Part> = offer.files.into_iter().map(part).collect();
        let tokens = files
            .iter()
            .map(|(name, p)| (name.clone(), p.token.clone()));
        let accepted = Accepted {
            session_id: id.into(),
            files: tokens.collect(),
        };
        let back = Address {
            ip: self.ip,
            port: offer.info.port,
            secure: offer.info.protocol != "http",
        };
        self.hub.change(|state| {
            // It may have been cancelled just now.
            match &state.slot {
                Slot::Asking { id: of, gone, .. } if of == id && !gone.load(Ordering::Relaxed) => {}
                _ => return None,
            }
            if let (true, Some(fingerprint)) = (always, &shown) {
                state.settings.trusted.push(Trusted {
                    fingerprint: fingerprint.clone(),
                    alias: who.clone(),
                });
                self.hub.save_settings(state);
            }
            let transfer = state.add(transfer);
            state.follow(card, transfer, &who, look, shown.is_some());
            state.slot = Slot::Open(Session {
                id: id.into(),
                ip: self.ip,
                transfer,
                back: (back, shown),
                remaining: files.len(),
                files,
                root: folder(&state.settings),
                folders: Arc::default(),
                stop,
                touched: Instant::now(),
            });
            Some(())
        })?;
        let (hub, id) = (self.hub.clone(), id.to_string());
        std::thread::spawn(move || watch(&hub, &id));
        Some(accepted)
    }

    fn cancel(&self, session: Option<&str>) {
        let known = self.hub.change(|state| match &state.slot {
            // The sender does not know the session's name yet.
            Slot::Asking { id, ip, gone } if *ip == self.ip && session.is_none_or(|s| s == id) => {
                gone.store(true, Ordering::Relaxed);
                true
            }
            Slot::Open(open) if open.ip == self.ip && session == Some(&open.id) => {
                let id = open.transfer;
                state.slot.take();
                if let Some(transfer) = state.transfer(id) {
                    transfer.stage = Stage::Failed(CANCELLED.into());
                }
                true
            }
            _ => false,
        });
        if let (false, Some(session)) = (known, session) {
            self.hub.cancelled(self.ip, session);
        }
    }

    fn upload(
        &mut self,
        head: &Head,
        session: &str,
        file: &str,
        token: &str,
        read: &mut bool,
    ) -> Result<Reply> {
        let ip = self.ip;
        let begun = self.hub.change(|state| {
            let Slot::Open(open) = &mut state.slot else {
                return None;
            };
            if open.id != session || open.ip != ip {
                return None;
            }
            let part = open.files.get_mut(file)?;
            if part.token != token || part.stage != PartStage::Pending {
                return None;
            }
            part.stage = PartStage::Coming;
            part.tries += 1;
            let coming = Incoming {
                info: part.info.clone(),
                root: open.root.clone(),
                folders: open.folders.clone(),
                moved: Arc::default(),
            };
            let (stop, transfer) = (open.stop.clone(), open.transfer);
            let moved = state.transfer(transfer).map(|t| t.moved.clone());
            let moved = moved.unwrap_or_default();
            Some((Incoming { moved, ..coming }, stop))
        });
        let Some((coming, stop)) = begun else {
            return Ok(Reply::why(403, "Invalid token or IP address"));
        };
        // Told as lost when this ends by an error.
        let mut told = Told {
            hub: self.hub.clone(),
            session: session.into(),
            file: file.into(),
            came: Came::Lost,
        };
        let _held = stop.hold(self.wire.get_ref().tcp())?;
        let hub = self.hub.clone();
        told.came = coming.take(self.body(head)?, &hub, read);
        Ok(match told.came {
            Came::Whole(_) => Reply(200, Vec::new()),
            Came::Damaged => Reply::why(422, "Checksum mismatch"),
            Came::Lost => Reply::why(500, "Could not be stored"),
        })
    }
}

/// Frees the slot again, unless it became a session.
struct Free(Arc<Hub>, String);

impl Drop for Free {
    fn drop(&mut self) {
        self.0.change(|state| {
            if matches!(&state.slot, Slot::Asking { id, .. } if *id == self.1) {
                state.slot = Slot::Free;
            }
        });
    }
}

/// A file that comes in, and where it goes.
struct Incoming {
    info: FileInfo,
    root: PathBuf,
    folders: Arc<Mutex<BTreeMap<String, PathBuf>>>,
    moved: Arc<AtomicU64>,
}

impl Incoming {
    /// The file's folder, which is there then, and its name. A folder that was sent is a new one here.
    fn place(&self) -> Result<(PathBuf, String)> {
        let mut parts = parts(&self.info.file_name);
        let name = parts.pop().ok_or(ErrorKind::InvalidInput)?;
        std::fs::create_dir_all(&self.root)?;
        if parts.is_empty() {
            return Ok((self.root.clone(), name));
        }
        let top = parts.remove(0);
        let mut folders = self.folders.lock().unwrap_or_else(PoisonError::into_inner);
        let new = match folders.get(&top) {
            Some(new) => new.clone(),
            None => {
                let new = new_folder(&self.root, &top)?;
                folders.insert(top, new.clone());
                new
            }
        };
        drop(folders);
        let within = parts.iter().fold(new, |path, part| path.join(part));
        std::fs::create_dir_all(&within)?;
        Ok((within, name))
    }

    /// `read` is set once the whole of the body was read.
    fn take(&self, body: Body<'_, Wire>, hub: &Hub, read: &mut bool) -> Came {
        let mut here = 0;
        let came = self.store(body, hub, read, &mut here);
        let came = came.unwrap_or(Came::Lost);
        if !matches!(came, Came::Whole(_)) {
            // It may come again.
            self.moved.fetch_sub(here, Ordering::Relaxed);
        }
        came
    }

    fn store(
        &self,
        mut body: Body<'_, Wire>,
        hub: &Hub,
        read: &mut bool,
        here: &mut u64,
    ) -> Result<Came> {
        let (folder, name) = self.place()?;
        let mut coming = Coming::new(folder, &name)?;
        let wanted = self.info.sha256.as_deref().filter(|s| !s.is_empty());
        let mut sum = wanted.map(|_| Context::new(&SHA256));
        // Even for an empty file, read to the end of the body to catch extra bytes.
        let size = self.info.size.clamp(1, PIECE as u64) as usize;
        let (mut piece, mut drawn) = (vec![0; size], Instant::now());
        let mut first = true;
        loop {
            // TLS gives little at a time, and the disk wants more.
            let mut length = 0;
            let mut reported = 0;
            while length < piece.len() {
                match body.read(&mut piece[length..])? {
                    0 => break,
                    more => length += more,
                }
                // On a slow connection show the first bytes received before a disk write
                // is due. Count them in `here` too so even a read error rolls them back.
                if first
                    && length < piece.len()
                    && drawn.elapsed() >= FRAME
                    && (length as u64) < self.info.size - *here
                {
                    reported = length as u64;
                    *here += reported;
                    self.moved.fetch_add(reported, Ordering::Relaxed);
                    first = false;
                    drawn = Instant::now();
                    hub.change(|_| ());
                }
            }
            if length == 0 {
                break;
            }
            let rest = length as u64 - reported;
            // More than was said, and agreed to.
            if rest > self.info.size - *here {
                return Ok(Came::Lost);
            }
            coming.write(&piece[..length])?;
            *here += rest;
            self.moved.fetch_add(rest, Ordering::Relaxed);
            if let Some(sum) = &mut sum {
                sum.update(&piece[..length]);
            }
            if drawn.elapsed() >= FRAME {
                first = false;
                drawn = Instant::now();
                hub.change(|_| ());
            }
        }
        *read = true;
        if *here != self.info.size {
            return Ok(Came::Lost);
        }
        let sum = sum.map(|sum| hex(sum.finish().as_ref()));
        if let (Some(sum), Some(wanted)) = (sum, wanted) {
            if !sum.eq_ignore_ascii_case(wanted) {
                return Ok(Came::Damaged);
            }
        }
        Ok(Came::Whole(coming.finish(self.info.modified())?))
    }
}

/// Tells the session how a file came, also when nothing more is known than that it did not.
struct Told {
    hub: Arc<Hub>,
    session: String,
    file: String,
    came: Came,
}

impl Drop for Told {
    fn drop(&mut self) {
        self.hub.change(|state| {
            let Slot::Open(open) = &mut state.slot else {
                return;
            };
            if open.id != self.session {
                return;
            }
            open.touched = Instant::now();
            let Some(part) = open.files.get_mut(&self.file) else {
                return;
            };
            part.stage = match self.came {
                Came::Whole(_) => PartStage::Here,
                Came::Damaged if part.tries < TRIES => PartStage::Pending,
                _ => PartStage::Lost,
            };
            if matches!(part.stage, PartStage::Here | PartStage::Lost) {
                open.remaining -= 1;
            }
            let id = open.transfer;
            let mut at = None;
            if let Came::Whole(path) = &self.came {
                // For a folder that was sent, the folder.
                let within = path.strip_prefix(&open.root).ok();
                let top = within.and_then(|w| w.components().next());
                at = Some(top.map_or(path.clone(), |top| open.root.join(top)));
            }
            if let Some(transfer) = state.transfer(id) {
                transfer.at = transfer.at.take().or(at);
            }
            finish(state, false);
        });
    }
}

/// Ends the session when no file is to come any more, or with `anyway`.
fn finish(state: &mut crate::hub::State, anyway: bool) {
    let Slot::Open(open) = &state.slot else {
        return;
    };
    #[cfg(test)]
    {
        // Compare with the original scan before either returning or dropping the session.
        let count = |stage| open.files.values().filter(|p| p.stage == stage).count();
        assert_eq!(
            open.remaining,
            count(PartStage::Pending) + count(PartStage::Coming)
        );
    }
    if open.remaining > 0 && !anyway {
        return;
    }
    let (id, all) = (open.transfer, open.files.len());
    let here = open
        .files
        .values()
        .filter(|p| p.stage == PartStage::Here)
        .count();
    // Not by [`Slot::take`]: the answer to the last file is still to go out on its connection.
    state.slot = Slot::Free;
    let Some(transfer) = state.transfer(id) else {
        return;
    };
    transfer.stage = match (all, anyway) {
        _ if here == all => Stage::Done,
        (1, false) => Stage::Failed(Text::new("没有收到：连接断了，或者写不进保存的文件夹", "Couldn’t receive the file. The connection was lost, or the file couldn’t be saved in the folder").into()),
        (_, false) => Stage::Failed(Both::of(|| trf!(zh: ("{all} 个里有 {} 个没有收到", all - here), en: ("{} of {all} files {} received", all - here, if all - here == 1 { "wasn’t" } else { "weren’t" })))),
        (_, true) => Stage::Failed(Both::of(|| trf!(zh: ("对方没有再传，{all} 个里收到 {here} 个"), en: ("The other device stopped sending. {here} of {} received", lang::count(all, "file was", "files were"))))),
    };
}

/// Ends the session of a sender that went away.
fn watch(hub: &Hub, id: &str) {
    loop {
        std::thread::sleep(LOOK);
        let mut state = hub.state();
        let Slot::Open(open) = &state.slot else {
            return;
        };
        if open.id != id {
            return;
        }
        let coming = open.files.values().any(|p| p.stage == PartStage::Coming);
        if !coming && open.touched.elapsed() >= IDLE {
            finish(&mut state, true);
            drop(state);
            return hub.change(|_| ());
        }
    }
}
