//! One test: how long an answer takes, then as much down as goes, then as much up.
//!
//! **Speed** is what several connections move together ([`Times::lines`]), counted from the time they are up to speed
//! ([`Times::warm`]) to the end. One connection alone does not fill a fast line.
//!
//! **Latency** is the time of a TCP handshake: a request would count the server's own work too, which is several times
//! that. Where a handshake does not go to the server, with a proxy or a VPN that answers in its place, it is a request's
//! time without what the server says it worked. Which it is, the connection of the first request tells.

use std::net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed, Ordering::SeqCst};
use std::sync::{mpsc, Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use crate::http::Site;
use crate::server::{self, Server};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fail {
    /// No name, no connection, or it broke.
    Unreachable,
    /// The server answered with this status.
    Refused(u32),
    /// The server has had enough of this computer for so many seconds; 0 when it does not say how many.
    Later(u32),
    /// The person did not want it any more.
    Stopped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Down,
    Up,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stage {
    #[default]
    Latency,
    Down,
    Up,
    Over,
}

/// In milliseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Latency {
    pub ms: f64,
    /// How much one differs from the next.
    pub jitter: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Speed {
    /// Megabits in a second.
    pub mbps: f64,
    /// The latency meanwhile, in milliseconds.
    pub loaded: Option<f64>,
}

/// What is known so far.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub stage: Stage,
    /// The server's name, and its data centre.
    pub server: String,
    pub place: Option<String>,
    /// Its address, when this computer reaches it itself.
    pub at: Option<IpAddr>,
    pub latency: Option<Latency>,
    pub down: Option<Speed>,
    pub up: Option<Speed>,
    /// There is no speed up because of [`Fail::Later`], with its seconds.
    pub later: Option<u32>,
    /// The speed right now, in the stages that have one.
    pub live: f64,
    /// How much of this stage is done, from 0 to 1.
    pub part: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Times {
    /// Connections at once.
    pub lines: usize,
    /// How long each way takes.
    pub flow: Duration,
    /// What of it does not count.
    pub warm: Duration,
    /// A way ends sooner, at half its time, when it has moved this many bytes: a very fast line is known by then.
    pub plenty: u64,
    /// How often the report is told.
    pub tick: Duration,
}

impl Default for Times {
    fn default() -> Times {
        Times {
            lines: 4,
            flow: Duration::from_secs(6),
            warm: Duration::from_millis(1500),
            plenty: 400_000_000,
            tick: Duration::from_millis(200),
        }
    }
}

/// Handshakes, or requests, for the latency.
const KNOCKS: usize = 10;
const BETWEEN_KNOCKS: Duration = Duration::from_millis(50);
/// The same while bytes move, where each one is in their way.
const BETWEEN_LOADED: Duration = Duration::from_millis(300);
const KNOCK_WAIT: Duration = Duration::from_secs(1);
/// No server on the internet is this near, in milliseconds: something on this computer answers in its place.
const TOO_NEAR: f64 = 1.0;
/// Bytes asked for at once. Cloudflare refuses 100 MB.
const DOWN: u32 = 50_000_000;
/// Bytes sent in one request: from the first to the last, twice as many each time one was over soon.
const UP: (u32, u32) = (1 << 20, 16 << 20);
const SOON: Duration = Duration::from_millis(500);
const CHUNK: usize = 64 * 1024;
/// How often in a row a connection may fail before it is given up.
const TRIES: u32 = 3;
const BEFORE_AGAIN: Duration = Duration::from_millis(300);
/// How long the connections of one way have to end before the next begins.
const TO_END: Duration = Duration::from_secs(2);
/// The same for an upload that went whole and has no answer yet: a little longer than `http` waits for one.
const TO_ANSWER: Duration = Duration::from_secs(11);
/// The speed shown right now is that of this long.
const LIVE: Duration = Duration::from_secs(1);

/// Tests with the first of `servers` that does it. `tell` hears what is known, several times a second.
pub fn run(
    servers: &[Server],
    times: Times,
    stop: &AtomicBool,
    mut tell: impl FnMut(&Report),
) -> Result<Report, Fail> {
    let mut failed = Fail::Unreachable;
    for server in servers {
        match with(server, times, stop, &mut tell) {
            Err(Fail::Stopped) => return Err(Fail::Stopped),
            // One that answers says more than one that does not.
            Err(fail @ (Fail::Refused(_) | Fail::Later(_))) => failed = fail,
            Err(_) => {}
            Ok(report) => return Ok(report),
        }
    }
    Err(failed)
}

/// Asked before anything goes out: a test that waited for the one before may be stopped by its turn.
fn wanted(stop: &AtomicBool) -> Result<(), Fail> {
    if stop.load(Relaxed) {
        return Err(Fail::Stopped);
    }
    Ok(())
}

fn with(
    server: &Server,
    times: Times,
    stop: &AtomicBool,
    tell: &mut impl FnMut(&Report),
) -> Result<Report, Fail> {
    let mut report = Report {
        server: server.name.clone(),
        ..Report::default()
    };
    wanted(stop)?;
    tell(&report);
    let site = Site::new(server)?;
    // Whether it answers at all, and the connection the next requests use.
    let mut answer = site.get(&server::down(0))?;
    report.place = answer
        .headers("CF-RAY")
        .first()
        .and_then(|ray| server::place(ray));
    let from = answer.from();
    let _ = answer.read(&mut [0; 256]);
    drop(answer);
    let (probe, latency) = Probe::find(server, &site, from, stop)?;
    report.latency = Some(latency);
    if let Probe::Handshake(at) = &probe {
        report.at = Some(at.ip());
    }
    let flow = |way, report: &mut Report, tell: &mut dyn FnMut(&Report)| {
        flow(&site, way, times, &probe, stop, |live, part| {
            report.live = live;
            report.part = part;
            tell(report);
        })
    };
    report.stage = Stage::Down;
    tell(&report);
    report.down = Some(flow(Way::Down, &mut report, tell)?);
    report.part = 0.0;
    report.live = 0.0;
    report.stage = Stage::Up;
    tell(&report);
    // The speed down is a result without the one up.
    report.up = match flow(Way::Up, &mut report, tell) {
        Err(Fail::Stopped) => return Err(Fail::Stopped),
        Err(Fail::Later(seconds)) => {
            report.later = Some(seconds);
            None
        }
        up => up.ok(),
    };
    report.live = 0.0;
    report.part = 1.0;
    report.stage = Stage::Over;
    Ok(report)
}

/// The server's addresses. A computer that has just reached it itself knows them at once; behind a proxy, which finds the
/// server for it, it may ask for them in vain and for long. Then there are none.
fn known(server: &Server) -> Vec<SocketAddr> {
    let host = (server.host.clone(), server.port);
    let find = move || host.to_socket_addrs().map(Vec::from_iter);
    within(KNOCK_WAIT, find)
        .and_then(Result::ok)
        .unwrap_or_default()
}

/// What `find` finds, unless it takes longer than `wait`. It then ends by itself, and nobody hears of it.
pub(crate) fn within<T: Send + 'static>(
    wait: Duration,
    find: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let (found, hear) = mpsc::channel();
    thread::spawn(move || found.send(find()));
    hear.recv_timeout(wait).ok()
}

/// How the latency is measured on this line.
#[derive(Clone)]
enum Probe {
    Handshake(SocketAddr),
    Request(Site),
}

impl Probe {
    /// The way that fits this line, and what it finds. `from` is where the server's first answer came from.
    fn find(
        server: &Server,
        site: &Site,
        from: Option<SocketAddr>,
        stop: &AtomicBool,
    ) -> Result<(Probe, Latency), Fail> {
        wanted(stop)?;
        // From an address that is none of the server's, it came by a proxy.
        let direct = from.filter(|from| {
            from.port() == server.port && known(server).iter().any(|at| at.ip() == from.ip())
        });
        if let Some(at) = direct {
            let probe = Probe::Handshake(at);
            let latency = probe.latency(stop)?;
            if let Some(latency) = latency.filter(|l| l.ms >= TOO_NEAR) {
                return Ok((probe, latency));
            }
        }
        let probe = Probe::Request(site.clone());
        let latency = probe.latency(stop)?.ok_or(Fail::Unreachable)?;
        Ok((probe, latency))
    }

    fn latency(&self, stop: &AtomicBool) -> Result<Option<Latency>, Fail> {
        let mut took = Vec::new();
        for _ in 0..KNOCKS {
            wanted(stop)?;
            match self.knock() {
                Ok(ms) => took.push(ms),
                // Asking on would only make it longer.
                Err(fail @ Fail::Later(_)) => return Err(fail),
                Err(_) => {}
            }
            thread::sleep(BETWEEN_KNOCKS);
        }
        Ok(latency(&took))
    }

    /// In milliseconds.
    fn knock(&self) -> Result<f64, Fail> {
        let ms = |since: Instant| since.elapsed().as_secs_f64() * 1000.0;
        match self {
            Probe::Handshake(at) => {
                let began = Instant::now();
                let stream = TcpStream::connect_timeout(at, KNOCK_WAIT);
                let took = ms(began);
                stream.map(|_| took).map_err(|_| Fail::Unreachable)
            }
            Probe::Request(site) => {
                let began = Instant::now();
                let mut answer = site.get(&server::down(0))?;
                let took = ms(began);
                let worked = server::worked(&answer.headers("Server-Timing"));
                // To its end, or the connection is not used again.
                while answer.read(&mut [0; 256])? > 0 {}
                // Its clock is not this one, and it rounds.
                Ok(if worked < took { took - worked } else { took })
            }
        }
    }
}

/// The middle one of `took`, and the mean difference from one to the next.
fn latency(took: &[f64]) -> Option<Latency> {
    let steps = took.windows(2).map(|two| (two[1] - two[0]).abs());
    Some(Latency {
        ms: middle(took)?,
        jitter: steps.sum::<f64>() / (took.len().max(2) - 1) as f64,
    })
}

/// Of an even number, halfway between the two in the middle.
pub(crate) fn middle(of: &[f64]) -> Option<f64> {
    let mut sorted = of.to_vec();
    sorted.sort_by(f64::total_cmp);
    let upper = *sorted.get(sorted.len() / 2)?;
    let lower = sorted[(sorted.len() - 1) / 2];
    Some((lower + upper) / 2.0)
}

/// What the threads of one way share.
#[derive(Default)]
struct Shared {
    moved: AtomicU64,
    over: AtomicBool,
    fail: Mutex<Option<Fail>>,
    /// Why nothing more is asked of the server. It did not take an upload: what went by then is counted already, and was for
    /// nothing. Or it has had enough, whatever it was asked.
    refused: Mutex<Option<Fail>>,
    /// Uploads that went whole and that the server has not answered. Nobody knows whether it took them.
    unanswered: AtomicUsize,
    loaded: Mutex<Vec<f64>>,
}

impl Shared {
    /// Of several, the one that says for how long stays.
    fn refuse(&self, fail: Fail) {
        let refused = self.refused.lock();
        let mut refused = refused.unwrap_or_else(PoisonError::into_inner);
        if !matches!(*refused, Some(Fail::Later(_))) {
            *refused = Some(fail);
        }
    }
}

/// Moves bytes one way. `tick` hears the speed right now and how much of the time is over.
fn flow(
    site: &Site,
    way: Way,
    times: Times,
    probe: &Probe,
    stop: &AtomicBool,
    mut tick: impl FnMut(f64, f32),
) -> Result<Speed, Fail> {
    wanted(stop)?;
    let shared = Arc::new(Shared::default());
    let refused = || {
        let refused = shared.refused.lock();
        *refused.unwrap_or_else(PoisonError::into_inner)
    };
    let began = Instant::now();
    let mut threads: Vec<_> = (0..times.lines)
        .map(|_| {
            let (site, shared) = (site.clone(), shared.clone());
            thread::spawn(move || line(&site, way, &shared))
        })
        .collect();
    let mut samples = Samples::default();
    let ended = loop {
        thread::sleep(times.tick);
        let (at, moved) = (began.elapsed(), shared.moved.load(SeqCst));
        samples.0.push((at, moved));
        if stop.load(Relaxed) {
            break Err(Fail::Stopped);
        }
        if let Some(fail) = refused() {
            break Err(fail);
        }
        if threads[..times.lines].iter().all(|t| t.is_finished()) {
            let fail = shared.fail.lock().unwrap_or_else(PoisonError::into_inner);
            break Err(fail.unwrap_or(Fail::Unreachable));
        }
        if at >= times.flow || (at >= times.flow / 2 && moved >= times.plenty) {
            break Ok(());
        }
        if at >= times.warm && threads.len() == times.lines {
            let (probe, shared) = (probe.clone(), shared.clone());
            threads.push(thread::spawn(move || {
                while !shared.over.load(SeqCst) {
                    let took = probe.knock();
                    if let Err(fail @ Fail::Later(_)) = took {
                        return shared.refuse(fail);
                    }
                    let mut loaded = shared.loaded.lock().unwrap_or_else(PoisonError::into_inner);
                    loaded.extend(took);
                    drop(loaded);
                    thread::sleep(BETWEEN_LOADED);
                }
            }));
        }
        let part = at.as_secs_f32() / times.flow.as_secs_f32();
        tick(samples.live(), part.min(1.0));
    };
    shared.over.store(true, SeqCst);
    let since = Instant::now();
    while threads.iter().any(|t| !t.is_finished()) {
        // Only a result is worth waiting for an answer.
        let answer = ended.is_ok() && shared.unanswered.load(SeqCst) > 0;
        if since.elapsed() >= if answer { TO_ANSWER } else { TO_END } {
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    ended?;
    // One of the last may have been refused since. It is unanswered until that is known, so this is asked first.
    let unanswered = shared.unanswered.load(SeqCst) > 0;
    if let Some(fail) = refused() {
        return Err(fail);
    }
    if unanswered {
        return Err(Fail::Unreachable);
    }
    let mbps = samples.steady(times.warm).filter(|mbps| *mbps > 0.0);
    let Some(mbps) = mbps else {
        let fail = shared.fail.lock().unwrap_or_else(PoisonError::into_inner);
        return Err(fail.unwrap_or(Fail::Unreachable));
    };
    let loaded = shared.loaded.lock().unwrap_or_else(PoisonError::into_inner);
    let loaded = middle(&loaded);
    Ok(Speed { mbps, loaded })
}

/// One connection: request after request until it is over.
fn line(site: &Site, way: Way, shared: &Shared) {
    let mut chunk = vec![0; CHUNK];
    let (mut size, mut failed) = (UP.0, 0);
    if way == Way::Up {
        noise(&mut chunk);
    }
    let count = |bytes: u64| {
        shared.moved.fetch_add(bytes, SeqCst);
        !shared.over.load(SeqCst)
    };
    while !shared.over.load(SeqCst) {
        let began = Instant::now();
        let mut whole = false;
        let done = match way {
            Way::Down => take(site, &mut chunk, count),
            Way::Up => {
                let mut left = size;
                let sent = |bytes: u32| {
                    left -= bytes.min(left);
                    whole = left == 0;
                    if whole {
                        // Before its bytes count, so that they never do without it. Its answer is waited for even when the
                        // time is over. One that is left in the middle gets none.
                        shared.unanswered.fetch_add(1, SeqCst);
                    }
                    count(u64::from(bytes)) || whole
                };
                site.post(&server::up(size), size, &chunk, sent).map(drop)
            }
        };
        let refused = match done {
            // Asking on would only make it longer.
            Err(Fail::Later(_)) => done.err(),
            // Its bytes are no speed, so there is no result with them. A connection that breaks is another matter.
            Err(Fail::Refused(_)) if way == Way::Up => done.err(),
            _ => None,
        };
        if let Some(fail) = refused {
            shared.refuse(fail);
        }
        // After the refusal is known. A connection that broke instead of an answer leaves it unanswered.
        if whole && done != Err(Fail::Unreachable) {
            shared.unanswered.fetch_sub(1, SeqCst);
        }
        match done {
            _ if refused.is_some() => return,
            Ok(()) => {
                failed = 0;
                if began.elapsed() < SOON {
                    size = (size * 2).min(UP.1);
                }
            }
            Err(fail) => {
                let mut last = shared.fail.lock().unwrap_or_else(PoisonError::into_inner);
                *last = Some(fail);
                drop(last);
                failed += 1;
                if failed == TRIES {
                    return;
                }
                thread::sleep(BEFORE_AGAIN);
            }
        }
    }
}

fn take(site: &Site, into: &mut [u8], count: impl Fn(u64) -> bool) -> Result<(), Fail> {
    let mut answer = site.get(&server::down(DOWN))?;
    loop {
        let came = answer.read(into)?;
        if came == 0 || !count(came as u64) {
            return Ok(());
        }
    }
}

/// Bytes that nothing on the way makes smaller.
fn noise(bytes: &mut [u8]) {
    let mut x = 0x2545_f491_4f6c_dd1d_u64;
    for eight in bytes.chunks_mut(8) {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        eight.copy_from_slice(&x.to_le_bytes()[..eight.len()]);
    }
}

/// How many bytes had moved by when.
#[derive(Default)]
struct Samples(Vec<(Duration, u64)>);

impl Samples {
    /// From the first sample at `warm` or later to the last. A line so slow that only one is that late has none.
    fn steady(&self, warm: Duration) -> Option<f64> {
        self.since(self.0.iter().find(|(at, _)| *at >= warm)?)
    }

    fn live(&self) -> f64 {
        let last = self.0.last().map_or(Duration::ZERO, |(at, _)| *at);
        let start = &(Duration::ZERO, 0);
        let mut before = self.0.iter().rev();
        let from = before.find(|(at, _)| *at + LIVE <= last);
        self.since(from.unwrap_or(start)).unwrap_or(0.0)
    }

    fn since(&self, (from, before): &(Duration, u64)) -> Option<f64> {
        let (to, after) = self.0.last()?;
        let seconds = to.saturating_sub(*from).as_secs_f64();
        (seconds > 0.0).then(|| (after - before) as f64 * 8.0 / 1e6 / seconds)
    }
}

#[cfg(test)]
mod tests;
