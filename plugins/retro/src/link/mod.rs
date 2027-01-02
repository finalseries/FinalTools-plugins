//! Two people who play one game for two over the internet. Each computer runs both consoles with the cable between them, and only
//! the buttons travel, so the cable never waits for the network.
//!
//! One opens a room and gives the other its invitation by some other program. The two computers then speak to each other and to
//! nobody else. Most routers let them as soon as both have tried; for that the room may have to be told where the other one is.

pub mod code;
mod say;
mod stun;
#[cfg(test)]
pub mod tests;

use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, ToSocketAddrs, UdpSocket};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use ring::rand::{SecureRandom, SystemRandom};
use sha2::{Digest, Sha256};

use crate::edition::{Lack, Make};
use crate::picture::{pack, unpack};
use code::{Code, Secret};
use say::{Bye, Keys, Meet, Packet, Say, Seal, MANY, PART, VERSION};

/// Who tells under which address a computer is seen. They are told nothing else. The second is for when the first does not answer.
const SERVERS: [&str; 2] = ["stun.cloudflare.com:3478", "stun.l.google.com:19302"];
/// How often it is asked at first and for how long, and how often later: routers forget who was quiet.
const ASKS: Duration = Duration::from_millis(300);
const ASKED: Duration = Duration::from_millis(2400);
const AGAIN: Duration = Duration::from_secs(20);
/// Ways that are only looked at, for this computer's own address: out of the network, and to those in it when nothing leads out.
const WAYS: [SocketAddrV4; 2] = [
    SocketAddrV4::new(Ipv4Addr::new(1, 1, 1, 1), 53),
    SocketAddrV4::new(Ipv4Addr::new(224, 0, 0, 251), 5353),
];
/// How often what has to be done is done.
const TICK: Duration = Duration::from_millis(10);
const MEETS: Duration = Duration::from_millis(100);
/// The same with nothing new to say, so that the other knows that one is still there.
const QUIET: Duration = Duration::from_millis(100);
/// How long until buttons that were not heard of are said again.
const RESAYS: Duration = Duration::from_millis(20);
/// How long nothing may come until the other one is gone.
const GONE: Duration = Duration::from_secs(10);
/// How long the saves may get no further: some networks let small packets through and no large ones. And how long the game may not
/// when nobody stands: one that hangs there still has a link that speaks.
const STUCK: Duration = Duration::from_secs(20);
/// How many times the way there and back is measured before a game begins.
const MEASURES: usize = 8;
/// How many parts of a save are on their way at once.
const PARTS: usize = 32;
/// No save is as large, packed or not.
const LARGEST: usize = 200 << 10;
/// What a clock may say, in milliseconds: until the year 2200. And how many seconds one of a cartridge may be away from it.
const CLOCKS: std::ops::Range<i64> = 0..7_258_118_400_000;
const LATEST: u64 = mgba_core::LATEST as u64;
/// How many pictures later buttons are felt, at least and at most.
const DELAYS: (u32, u32) = (2, 12);
/// How many pictures further than where somebody is their buttons can be given, which is one more than they are felt later.
const AHEAD: u32 = DELAYS.1 + 1;
/// The pictures of a GBA in a millisecond.
const PICTURES: f64 = mgba_core::RATE / 1000.;

/// What one brings to play with.
pub struct Offer {
    /// The game's id, as [`crate::find::id`] makes it.
    pub game: String,
    pub save: Vec<u8>,
    /// Every game that could be the other's.
    pub files: BTreeMap<String, PathBuf>,
    /// What the person's own game says of itself, and what all of those do.
    pub make: Make,
    pub makes: Vec<Make>,
    /// What the clock on the wall says now, in milliseconds, and how many seconds that of the cartridge is behind it.
    pub clock: i64,
    pub late: i64,
}

/// What both have agreed on when a game begins.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Deal {
    /// Which of the two consoles is the person's own: the first is that of the room.
    pub seat: usize,
    /// The other's game, and what that had saved.
    pub id: String,
    pub path: PathBuf,
    pub save: Vec<u8>,
    pub late: i64,
    /// For both.
    pub clock: i64,
    pub delay: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// This computer has no network.
    Offline,
    /// The other one ended it.
    Left,
    /// Nothing came from the other one for a while.
    Gone,
    /// The other's game is not here, or this one's is not there.
    Lacks(Lack),
    Lacked(Lack),
    /// The two have another version of this plug-in.
    Version,
    /// The two did not stay the same.
    Apart,
    /// They hear each other, but the saves do not get through.
    Stuck,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Phase {
    /// It looks where this computer is to be reached.
    Opens,
    /// For the other one, who has not been heard of yet. `code` is what that one needs: the invitation or the answer. `near`: only
    /// whoever is in the same network gets here.
    Waits {
        code: String,
        near: bool,
    },
    /// The saves are on their way, so much of them in hundredths.
    Swaps(u8),
    Ready,
    Ends(End),
}

/// What there is to know of the other one while the game goes on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Friend {
    pub stands: bool,
    /// How many pictures this computer is ahead. Below zero it is behind.
    pub ahead: f64,
}

/// What the other one said about itself.
struct Other {
    meet: Meet,
    path: PathBuf,
    parts: Vec<Option<Vec<u8>>>,
    /// All parts before this one are there.
    has: usize,
    save: Option<Vec<u8>>,
}

/// The buttons, in both directions. Each picture's are kept until the other has them, or until they are played.
struct Flow {
    mine: VecDeque<u16>,
    mine_first: u32,
    theirs: VecDeque<u16>,
    /// The picture that this computer is at.
    theirs_first: u32,
    /// How many times this one stopped or went on, so it stands when that is odd. The other's, and which of this one's it knows of.
    turn: u32,
    other_turn: u32,
    other_saw: u32,
    other_at: u32,
    other_when: Instant,
    /// The other one plays too.
    begun: bool,
    /// What this one's game was known by, the other's last one, and the last that both had.
    marks: VecDeque<(u32, u64)>,
    other_mark: Option<(u32, u64)>,
    compared: Option<u32>,
}

impl Flow {
    /// While one of the two stands nobody gets further than the one who is furthest, and the other one gets there too. So wherever
    /// it ends then, it is the same picture for both.
    fn goes(&self) -> bool {
        !self.stands() || self.theirs_first < self.other_at
    }

    /// Whether one of the two stands.
    fn stands(&self) -> bool {
        (self.turn | self.other_turn) % 2 == 1
    }

    /// Whether the last time that this one's game was to be compared is over.
    fn is_compared(&self) -> bool {
        self.compared >= self.marks.back().map(|(at, _)| *at)
    }

    /// Whether the two are not the same any more. Either may be the first to get to a picture.
    fn apart(&mut self) -> bool {
        let Some((at, other)) = self.other_mark else {
            return false;
        };
        let own = self.marks.iter().find(|(own, _)| *own == at);
        if own.is_some() {
            self.compared = Some(at);
        }
        own.is_some_and(|(_, own)| *own != other)
    }
}

struct State {
    phase: Phase,
    /// This run of the program, and the other's. It is sure as soon as it answered this one.
    own: u64,
    other: u64,
    sure: bool,
    /// Where the other may be, and where it was heard from last.
    places: Vec<SocketAddrV4>,
    place: Option<SocketAddrV4>,
    number: u32,
    heard_number: u32,
    last_meet: u32,
    last_keys: u32,
    heard: Option<(u32, Instant)>,
    /// How long it took there and back, in milliseconds.
    trips: VecDeque<f64>,
    met: Option<Other>,
    /// What was said of this one's save, and which part is next.
    other_has: usize,
    next: usize,
    /// When more of either save was there than before, and later when one of the two last got to another picture.
    moved: Instant,
    /// Both are the room's, from when all was there: it may have waited for long.
    delay: u8,
    clock: i64,
    flow: Flow,
    said: Instant,
    /// The servers, what they were asked, and where this computer is by them and by its own network.
    servers: Vec<SocketAddrV4>,
    asked: Option<stun::Id>,
    seen: Option<SocketAddrV4>,
    here: Vec<SocketAddrV4>,
}

struct Inside {
    socket: UdpSocket,
    seal: Seal,
    secret: Secret,
    room: bool,
    offer: Offer,
    /// The save, packed, and what it is known by.
    packed: Vec<u8>,
    sum: [u8; 8],
    game: [u8; 12],
    began: Instant,
    state: Mutex<State>,
    told: Condvar,
}

/// The way to the other one. Dropped, it ends, and the other is told.
pub struct Link(Arc<Inside>);

fn by_chance<const N: usize>() -> io::Result<[u8; N]> {
    let mut all = [0; N];
    SystemRandom::new()
        .fill(&mut all)
        .map_err(|_| io::Error::other("no chance"))?;
    Ok(all)
}

fn sum(save: &[u8]) -> [u8; 8] {
    *Sha256::digest(save)
        .first_chunk()
        .expect("more than 8 bytes")
}

fn to_bytes(id: &str) -> Option<[u8; 12]> {
    let mut all = [0; 12];
    (id.len() == 24 && id.is_ascii()).then_some(())?;
    for (n, byte) in all.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&id[n * 2..][..2], 16).ok()?;
    }
    Some(all)
}

fn to_id(bytes: &[u8; 12]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Where the network starts to lead to `place`: this computer's own address there. Nothing is sent.
fn here(place: SocketAddr) -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect(place).ok()?;
    match socket.local_addr().ok()? {
        SocketAddr::V4(own) if !own.ip().is_unspecified() && !own.ip().is_loopback() => {
            Some(*own.ip())
        }
        _ => None,
    }
}

/// This computer's own addresses, the likeliest first. It may have more than one network, and the one that leads out may be one
/// where nobody else is reached.
fn all_here(servers: &[SocketAddrV4]) -> Vec<Ipv4Addr> {
    let ways = servers.iter().take(1).chain(&WAYS);
    let mut all: Vec<_> = ways.filter_map(|way| here((*way).into())).collect();
    // Windows knows its own name without asking anybody.
    let name = std::env::var("COMPUTERNAME").unwrap_or_default();
    let named = (name.as_str(), 0).to_socket_addrs().ok();
    for place in named.into_iter().flatten() {
        if let SocketAddr::V4(place) = place {
            all.push(*place.ip());
        }
    }
    let mut once = Vec::new();
    for ip in all {
        if !ip.is_loopback() && !ip.is_unspecified() && !once.contains(&ip) {
            once.push(ip);
        }
    }
    // What a network has when nobody gives out addresses in it, or when it is not plugged in.
    once.sort_by_key(Ipv4Addr::is_link_local);
    once
}

impl Link {
    /// Opens a room.
    pub fn open(offer: Offer) -> io::Result<Link> {
        Link::new(offer, by_chance()?, true, Vec::new(), Servers::ours())
    }

    /// Goes to a room. None when `code` is no invitation.
    pub fn join(offer: Offer, code: &Code) -> Option<io::Result<Link>> {
        let Code::Invitation { secret, places } = code else {
            return None;
        };
        let places = places.clone();
        Some(Link::new(offer, *secret, false, places, Servers::ours()))
    }

    fn new(
        offer: Offer,
        secret: Secret,
        room: bool,
        places: Vec<SocketAddrV4>,
        servers: Servers,
    ) -> io::Result<Link> {
        let bad = || io::Error::from(io::ErrorKind::InvalidInput);
        let game = to_bytes(&offer.game).ok_or_else(bad)?;
        let packed = match offer.save.is_empty() {
            true => Vec::new(),
            false => pack(&offer.save),
        };
        // As the other one looks at it.
        if offer.save.len().max(packed.len()) > LARGEST {
            return Err(bad());
        }
        let socket = UdpSocket::bind((servers.bind(), 0))?;
        // Only so that the end is noticed.
        socket.set_read_timeout(Some(Duration::from_millis(500)))?;
        let now = Instant::now();
        let state = State {
            phase: Phase::Opens,
            own: u64::from_le_bytes(by_chance()?).max(1),
            other: 0,
            sure: false,
            places,
            place: None,
            number: 0,
            heard_number: 0,
            last_meet: 0,
            last_keys: 0,
            heard: None,
            trips: VecDeque::new(),
            met: None,
            other_has: 0,
            next: 0,
            moved: now,
            delay: 0,
            clock: offer.clock,
            flow: Flow {
                mine: VecDeque::new(),
                mine_first: 0,
                theirs: VecDeque::new(),
                theirs_first: 0,
                turn: 0,
                other_turn: 0,
                other_saw: 0,
                other_at: 0,
                other_when: now,
                begun: false,
                marks: VecDeque::new(),
                other_mark: None,
                compared: None,
            },
            said: now,
            servers: Vec::new(),
            asked: None,
            seen: None,
            here: Vec::new(),
        };
        let inside = Arc::new(Inside {
            socket,
            seal: Seal::new(&secret, room),
            secret,
            room,
            sum: sum(&offer.save),
            offer,
            packed,
            game,
            began: now,
            state: Mutex::new(state),
            told: Condvar::new(),
        });
        let (hears, ticks) = (inside.clone(), inside.clone());
        std::thread::spawn(move || hears.hears());
        std::thread::spawn(move || ticks.goes(servers));
        Ok(Link(inside))
    }

    pub fn phase(&self) -> Phase {
        self.0.lock().phase.clone()
    }

    pub fn ends(&self) -> Option<End> {
        match self.0.lock().phase {
            Phase::Ends(end) => Some(end),
            _ => None,
        }
    }

    /// Tells the room where the other one is. False when the answer is for another room.
    #[must_use]
    pub fn answer(&self, code: &Code) -> bool {
        match code {
            Code::Answer { room, places } if self.0.room && *room == code::tag(&self.0.secret) => {
                self.0.lock().places = places.clone();
                true
            }
            _ => false,
        }
    }

    /// Whether this is what the other one was given of this person.
    pub fn brought(&self, save: &[u8], late: i64) -> bool {
        self.0.offer.save == save && self.0.offer.late == late
    }

    /// None before it is [`Phase::Ready`].
    pub fn deal(&self) -> Option<Deal> {
        let state = self.0.lock();
        let met = state.met.as_ref().filter(|_| state.phase == Phase::Ready)?;
        Some(Deal {
            seat: usize::from(!self.0.room),
            id: to_id(&met.meet.game),
            path: met.path.clone(),
            save: met.save.clone()?,
            late: met.meet.late,
            clock: state.clock,
            delay: state.delay.into(),
        })
    }

    /// The person's buttons of the next picture that none were given for.
    pub fn put(&self, down: u16) {
        let mut state = self.0.lock();
        state.flow.mine.push_back(down & 0x3ff);
        self.0.say_keys(&mut state);
    }

    /// The other's buttons of the picture `at`, which is the one after the last. None when they did not come in time, or when it is
    /// not to be played now because somebody stands.
    pub fn take(&self, at: u32, wait: Duration) -> Option<u16> {
        let mut state = self.0.lock();
        let until = Instant::now() + wait;
        loop {
            // After the end only what the other one had played when it stood. Nothing when the two are not the same.
            let ends = match state.phase {
                Phase::Ends(End::Left | End::Gone) => state.flow.other_turn.is_multiple_of(2),
                Phase::Ends(_) => true,
                _ => false,
            };
            if state.flow.theirs_first == at && state.flow.goes() && !ends {
                if let Some(down) = state.flow.theirs.pop_front() {
                    state.flow.theirs_first += 1;
                    state.moved = Instant::now();
                    return Some(down);
                }
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() || state.is_over() {
                return None;
            }
            let waited = self.0.told.wait_timeout(state, left);
            state = waited.unwrap_or_else(PoisonError::into_inner).0;
        }
    }

    /// The two games are not the same any more, by what this computer sees: it ends for both.
    pub fn parts(&self) {
        let mut state = self.0.lock();
        self.0.end(&mut state, End::Apart, Some(Bye::Apart));
    }

    /// The person stopped for now, or goes on. Who stands still asks for the other's buttons: see [`Link::take`].
    pub fn stand(&self, stands: bool) {
        let mut state = self.0.lock();
        if stands != (state.flow.turn % 2 == 1) {
            state.flow.turn += 1;
        }
        self.0.say_keys(&mut state);
    }

    /// Whether this one, who stands, may leave: it is at the last picture that there is, and the other one knows that, and has
    /// all that it needs to get there. And the last time that the two are compared is over. Also when it has ended: then there is
    /// nobody to wait for.
    pub fn settled(&self) -> bool {
        let state = self.0.lock();
        let flow = &state.flow;
        let there = flow.other_at <= flow.theirs_first && flow.mine_first >= flow.theirs_first;
        state.is_over() || flow.other_saw == flow.turn && there && flow.is_compared()
    }

    pub fn friend(&self) -> Friend {
        let state = self.0.lock();
        let flow = &state.flow;
        let since = flow.other_when.elapsed().as_secs_f64() * 1000. + state.trip() / 2.;
        let other = f64::from(flow.other_at) + since * PICTURES;
        Friend {
            stands: flow.other_turn % 2 == 1,
            ahead: match flow.begun && flow.other_turn.is_multiple_of(2) {
                true => f64::from(flow.theirs_first) - other,
                false => 0.,
            },
        }
    }

    /// What everything is known by after the picture `at`. The other one says the same of its own, or the two went apart.
    pub fn mark(&self, at: u32, mark: u64) {
        let mut state = self.0.lock();
        if state.flow.marks.len() == 8 {
            state.flow.marks.pop_front();
        }
        state.flow.marks.push_back((at, mark));
        if state.flow.apart() {
            if state.is_over() {
                // The other one left before this one got there.
                state.phase = Phase::Ends(End::Apart);
            }
            return self.0.end(&mut state, End::Apart, Some(Bye::Apart));
        }
        self.0.say_keys(&mut state);
    }
}

impl Link {
    fn leaves(&self) {
        let mut state = self.0.lock();
        self.0.end(&mut state, End::Left, Some(Bye::Ends));
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.leaves();
    }
}

/// Who is asked where this computer is.
enum Servers {
    #[cfg_attr(test, allow(dead_code))]
    Public,
    /// These, by a computer that is all there is of a network.
    #[cfg(test)]
    Test(Vec<SocketAddrV4>),
}

impl Servers {
    fn ours() -> Servers {
        // A test asks nobody.
        #[cfg(test)]
        return Servers::Test(Vec::new());
        #[cfg(not(test))]
        Servers::Public
    }

    fn bind(&self) -> Ipv4Addr {
        match self {
            Servers::Public => Ipv4Addr::UNSPECIFIED,
            #[cfg(test)]
            Servers::Test(_) => Ipv4Addr::LOCALHOST,
        }
    }

    /// Their addresses. It may take a while.
    fn find(self) -> Vec<SocketAddrV4> {
        let of = |name: &str| {
            let all = name.to_socket_addrs().ok();
            all.into_iter().flatten().find_map(|a| match a {
                SocketAddr::V4(a) => Some(a),
                SocketAddr::V6(_) => None,
            })
        };
        match self {
            Servers::Public => SERVERS.into_iter().filter_map(of).collect(),
            #[cfg(test)]
            Servers::Test(all) => all,
        }
    }
}

impl State {
    /// How long it takes there and back, mostly.
    fn trip(&self) -> f64 {
        let mut all: Vec<f64> = self.trips.iter().copied().collect();
        all.sort_by(f64::total_cmp);
        all.get(all.len() / 2).copied().unwrap_or(0.)
    }

    /// How many pictures later buttons are to be felt: as many as take them there, with some room for when the way is longer.
    fn delay(&self) -> u8 {
        let trip = self.trip();
        let longest = self.trips.iter().copied().fold(trip, f64::max);
        let way = trip / 2. + (longest - trip).min(40.) / 2. + 8.;
        let pictures = (way * PICTURES).ceil() as u32;
        pictures.clamp(DELAYS.0, DELAYS.1) as u8
    }

    fn is_over(&self) -> bool {
        matches!(self.phase, Phase::Ends(_))
    }
}

impl Inside {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn now(&self) -> u32 {
        self.began.elapsed().as_millis() as u32
    }

    fn end(&self, state: &mut State, end: End, bye: Option<Bye>) {
        if state.is_over() {
            return;
        }
        state.phase = Phase::Ends(end);
        if let Some(bye) = bye.filter(|_| state.place.is_some()) {
            // One may be lost.
            (0..3).for_each(|_| self.say(state, Say::Bye(bye)));
        }
        self.told.notify_all();
    }

    fn say(&self, state: &mut State, say: Say) {
        let mut to: Vec<_> = state.place.map(|p| (p, state.other)).into_iter().collect();
        // Until it answered, the one that was heard may have gone, and another may be at any of the places, also at the same one: for
        // whoever it is.
        if !state.sure {
            to.extend(state.places.iter().map(|p| (*p, 0)));
        }
        state.said = Instant::now();
        for (place, other) in to {
            state.number += 1;
            let heard = state.heard.map(|(sent, at)| {
                let ago = at.elapsed().as_millis().min(u128::from(u16::MAX));
                (sent, ago as u16)
            });
            let packet = Packet {
                from: state.own,
                to: other,
                number: state.number,
                sent: self.now(),
                heard: heard.filter(|_| other != 0),
                say: say.clone(),
            };
            // What does not get out is as what is lost on the way.
            if let Some(sealed) = self.seal.close(&packet) {
                let _ = self.socket.send_to(&sealed, place);
            }
        }
    }

    fn say_meet(&self, state: &mut State) {
        let meet = Meet {
            version: VERSION,
            game: self.game,
            size: self.packed.len() as u32,
            sum: self.sum,
            has: state.met.as_ref().map_or(0, |m| m.has as u16),
            clock: state.clock,
            late: self.offer.late,
            delay: state.delay,
            make: self.offer.make,
        };
        self.say(state, Say::Meet(meet));
    }

    fn say_keys(&self, state: &mut State) {
        // The room takes them for a sign that the other one has all that it was told.
        if state.phase != Phase::Ready {
            return;
        }
        let flow = &state.flow;
        let keys = Keys {
            turn: flow.turn,
            saw: flow.other_turn,
            at: flow.theirs_first,
            needs: flow.theirs_first + flow.theirs.len() as u32,
            first: flow.mine_first,
            down: flow.mine.iter().take(MANY).copied().collect(),
            mark: flow.marks.back().copied(),
        };
        self.say(state, Say::Keys(keys));
    }

    // ---- what is heard

    fn hears(&self) {
        let mut all = [0; 2048];
        loop {
            let came = self.socket.recv_from(&mut all);
            let mut state = self.lock();
            if state.is_over() {
                return;
            }
            match came {
                Ok((long, SocketAddr::V4(from))) => self.hear(&mut state, &all[..long], from),
                Ok(_) => {}
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                    ) => {}
                // Windows says so when something that was sent came to nobody. It is no reason to stop.
                Err(_) => {
                    drop(state);
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
        }
    }

    fn hear(&self, state: &mut State, bytes: &[u8], from: SocketAddrV4) {
        let asked = state.asked.filter(|_| state.servers.contains(&from));
        if let Some(seen) = asked.and_then(|id| stun::answer(bytes, &id)) {
            // Each question has one answer. What comes to an older one may be out of date.
            state.asked = None;
            if state.seen.replace(seen) != Some(seen) {
                self.show_code(state);
            }
            return;
        }
        let Some(packet) = self.seal.open(bytes) else {
            return;
        };
        if state.sure {
            if packet.from != state.other || packet.to != state.own {
                return;
            }
        } else if packet.to != state.own && packet.to != 0 {
            return;
        } else if packet.from != state.other {
            (state.other, state.heard_number) = (packet.from, 0);
        }
        // It answers this run: it is no old packet that somebody kept.
        if !state.sure && packet.to == state.own {
            (state.sure, state.moved) = (true, Instant::now());
        }
        // An older one, or the same again, says nothing new of where the other is and how far away.
        if packet.number > state.heard_number {
            let now = Instant::now();
            (state.heard_number, state.place) = (packet.number, Some(from));
            state.heard = Some((packet.sent, now));
            if let Some((sent, ago)) = packet.heard {
                let trip = f64::from(self.now().wrapping_sub(sent)) - f64::from(ago);
                if (0. ..10_000.).contains(&trip) {
                    if state.trips.len() == 64 {
                        state.trips.pop_front();
                    }
                    state.trips.push_back(trip);
                }
            }
        }
        if !state.sure {
            return;
        }
        // What they say is only out of date by a later one of the same kind. Parts are each another, and an end is one.
        let last = match packet.say {
            Say::Meet(_) => Some(&mut state.last_meet),
            Say::Keys(_) => Some(&mut state.last_keys),
            Say::Part(..) | Say::Bye(_) => None,
        };
        if last
            .is_some_and(|last| packet.number <= std::mem::replace(last, packet.number.max(*last)))
        {
            return;
        }
        match packet.say {
            Say::Meet(meet) => self.meet(state, meet),
            Say::Part(at, bytes) => self.take_part(state, at.into(), bytes),
            Say::Keys(keys) => self.take_keys(state, keys),
            Say::Bye(why) => {
                let end = match why {
                    Bye::Ends => End::Left,
                    Bye::Lacks(near) => End::Lacked(Lack {
                        game: self.offer.make,
                        near,
                    }),
                    Bye::Version => End::Version,
                    Bye::Apart => End::Apart,
                    Bye::Stuck => End::Stuck,
                    Bye::Gone => End::Gone,
                };
                self.end(state, end, None);
            }
        }
    }

    fn meet(&self, state: &mut State, meet: Meet) {
        if meet.version != VERSION {
            return self.end(state, End::Version, Some(Bye::Version));
        }
        // It is sealed, so it was made so.
        let (delay, has) = (u32::from(meet.delay), usize::from(meet.has));
        if !CLOCKS.contains(&meet.clock)
            || meet.late.unsigned_abs() > LATEST
            || delay != 0 && !(DELAYS.0..=DELAYS.1).contains(&delay)
            || has > self.packed.len().div_ceil(PART)
        {
            return self.end(state, End::Version, Some(Bye::Version));
        }
        // None that it has is lost again.
        if has > state.other_has {
            (state.other_has, state.moved) = (has, Instant::now());
        }
        // Once: what was agreed on stays.
        if !self.room && meet.delay != 0 && state.delay == 0 {
            (state.delay, state.clock) = (meet.delay, meet.clock);
        }
        if state.met.is_none() {
            let Some(path) = self.offer.files.get(&to_id(&meet.game)) else {
                let (game, near) = (meet.make, self.nearest(&meet.make));
                let why = End::Lacks(Lack { game, near });
                return self.end(state, why, Some(Bye::Lacks(near)));
            };
            let size = meet.size as usize;
            if size > LARGEST || size == 0 && meet.sum != sum(&[]) {
                return self.end(state, End::Version, Some(Bye::Version));
            }
            state.met = Some(Other {
                path: path.clone(),
                parts: vec![None; size.div_ceil(PART)],
                has: 0,
                save: (size == 0).then(Vec::new),
                meet,
            });
            self.say_meet(state);
        }
        self.look(state);
    }

    /// The edition of a game that is here instead: the person's own before all others.
    fn nearest(&self, game: &Make) -> Option<Make> {
        let own = std::slice::from_ref(&self.offer.make);
        game.nearest(own)
            .or_else(|| game.nearest(&self.offer.makes))
    }

    fn take_part(&self, state: &mut State, at: usize, bytes: Vec<u8>) {
        let Some(met) = &mut state.met else { return };
        let count = met.parts.len();
        let Some(part) = met.parts.get_mut(at) else {
            return;
        };
        let size = met.meet.size as usize;
        if bytes.len()
            != if at + 1 == count {
                size - at * PART
            } else {
                PART
            }
        {
            return;
        }
        if part.is_none() {
            *part = Some(bytes);
            state.moved = Instant::now();
        }
        met.has += met.parts[met.has..]
            .iter()
            .take_while(|p| p.is_some())
            .count();
        if met.has == count && met.save.is_none() {
            let save = unpack(
                &met.parts
                    .iter()
                    .flatten()
                    .flatten()
                    .copied()
                    .collect::<Vec<_>>(),
            );
            match save.filter(|s| s.len() <= LARGEST && sum(s) == met.meet.sum) {
                Some(save) => met.save = Some(save),
                // It is sealed, so it was made so.
                None => return self.end(state, End::Version, Some(Bye::Version)),
            }
            self.say_meet(state);
        }
        self.look(state);
    }

    /// Whether all is there now for a game to begin.
    fn look(&self, state: &mut State) {
        let Some(met) = &state.met else { return };
        if state.phase == Phase::Ready || state.is_over() {
            return;
        }
        let parts = self.packed.len().div_ceil(PART);
        let (own, others) = (state.other_has.min(parts), met.has);
        let all = met.save.is_some() && own == parts;
        if self.room && all && state.trips.len() >= MEASURES {
            state.delay = state.delay();
            state.clock = self.offer.clock + self.began.elapsed().as_millis() as i64;
        }
        if all && state.delay != 0 {
            (state.phase, state.moved) = (Phase::Ready, Instant::now());
            match self.room {
                true => self.say_meet(state),
                false => self.say_keys(state),
            }
        } else {
            let part = (own + others) * 100 / (parts + met.parts.len()).max(1);
            state.phase = Phase::Swaps(part.min(100) as u8);
        }
        self.told.notify_all();
    }

    fn take_keys(&self, state: &mut State, keys: Keys) {
        let flow = &mut state.flow;
        // It cannot have played, or have, what this one never gave, nor give what is not its turn yet, and nothing of it goes back.
        // So no more than a few are ever kept here either.
        let given = flow.mine_first + flow.mine.len() as u32;
        let more = keys.at > keys.needs || keys.needs > given || keys.saw > flow.turn;
        let less = keys.at < flow.other_at
            || keys.needs < flow.mine_first
            || keys.saw < flow.other_saw
            || keys.turn < flow.other_turn;
        // What is not here yet is given again and again, so none is left out.
        let gap = keys.first > flow.theirs_first + flow.theirs.len() as u32;
        let ends = keys.first.checked_add(keys.down.len() as u32);
        if more || less || gap || ends.is_none_or(|ends| ends > keys.at.saturating_add(AHEAD)) {
            return self.end(state, End::Version, Some(Bye::Version));
        }
        flow.begun = true;
        if keys.at > flow.other_at {
            state.moved = Instant::now();
        }
        (flow.other_at, flow.other_when) = (keys.at, Instant::now());
        flow.other_saw = keys.saw;
        let turns = std::mem::replace(&mut flow.other_turn, keys.turn) != keys.turn;
        while flow.mine_first < keys.needs && flow.mine.pop_front().is_some() {
            flow.mine_first += 1;
        }
        for (n, down) in (0..).zip(keys.down) {
            let next = flow.theirs_first + flow.theirs.len() as u32;
            if keys.first.checked_add(n) == Some(next) && flow.theirs.len() < 4 * MANY {
                flow.theirs.push_back(down & 0x3ff);
            }
        }
        flow.other_mark = keys.mark.or(flow.other_mark);
        if flow.apart() {
            return self.end(state, End::Apart, Some(Bye::Apart));
        }
        if turns {
            // It waits for that.
            self.say_keys(state);
        }
        self.told.notify_all();
    }

    // ---- what is said by itself

    fn goes(&self, servers: Servers) {
        let servers = servers.find();
        if let Ok(own) = self.socket.local_addr() {
            let all = match own {
                SocketAddr::V4(own) if !own.ip().is_unspecified() => vec![*own.ip()],
                _ => all_here(&servers),
            };
            let all = all.iter().map(|ip| SocketAddrV4::new(*ip, own.port()));
            self.lock().here = all.collect();
        }
        let began = Instant::now();
        let mut asks = began;
        let mut told = Instant::now();
        loop {
            let now = Instant::now();
            {
                let mut state = self.lock();
                if state.is_over() {
                    return;
                }
                let waited = servers.is_empty() || now - began > ASKED;
                if now >= asks && !servers.is_empty() && state.met.is_none() {
                    let first = state.seen.is_none() && !waited;
                    self.ask(&mut state, &servers, first);
                    asks = now + if first { ASKS } else { AGAIN };
                }
                if state.phase == Phase::Opens && (state.seen.is_some() || waited) {
                    self.show_code(&mut state);
                }
                self.tick(&mut state, now, &mut told);
            }
            std::thread::sleep(TICK);
        }
    }

    /// `again`: the same question as before, if there was one that has no answer yet.
    fn ask(&self, state: &mut State, servers: &[SocketAddrV4], again: bool) {
        // The same for both: whichever answers first is heard.
        let before = state.asked.filter(|_| again);
        let Some(id) = before.or_else(|| by_chance().ok()) else {
            return;
        };
        state.asked = Some(id);
        state.servers = servers.to_vec();
        for server in servers {
            let _ = self.socket.send_to(&stun::ask(&id), server);
        }
    }

    /// Where this computer is to be reached is known now, or is somewhere else.
    fn show_code(&self, state: &mut State) {
        if !matches!(state.phase, Phase::Opens | Phase::Waits { .. }) {
            return;
        }
        let mut places = state.here.clone();
        if let Some(seen) = state.seen {
            places.retain(|place| *place != seen);
            places.insert(0, seen);
        }
        places.truncate(code::PLACES);
        if places.is_empty() {
            return self.end(state, End::Offline, None);
        }
        let code = match self.room {
            true => Code::Invitation {
                secret: self.secret,
                places,
            },
            false => Code::Answer {
                room: code::tag(&self.secret),
                places,
            },
        };
        state.phase = Phase::Waits {
            code: code.write(),
            near: state.seen.is_none(),
        };
    }

    fn tick(&self, state: &mut State, now: Instant, told: &mut Instant) {
        if state.sure && state.heard.is_some_and(|(_, at)| now - at > GONE) {
            return self.end(state, End::Gone, Some(Bye::Gone));
        }
        let quiet = now.saturating_duration_since(state.said);
        let plays = state.phase == Phase::Ready;
        if state.sure && !plays && now.saturating_duration_since(state.moved) > STUCK {
            return self.end(state, End::Stuck, Some(Bye::Stuck));
        }
        // To stand may take as long as it likes, once both are there.
        let flow = &state.flow;
        let there = flow.theirs_first == flow.other_at && flow.is_compared();
        if plays && flow.stands() && there {
            state.moved = now;
        }
        if plays && now.saturating_duration_since(state.moved) > STUCK {
            return self.end(state, End::Gone, Some(Bye::Gone));
        }
        if !plays || self.room && !state.flow.begun {
            // Once it is there the rest is quick, and it is measured how far it is.
            let pause = if state.sure { MEETS / 2 } else { MEETS };
            if now.saturating_duration_since(*told) >= pause {
                *told = now;
                self.say_meet(state);
            }
            if state.met.is_some() && !plays {
                self.say_parts(state);
            }
            return;
        }
        let waits = !state.flow.mine.is_empty() || state.flow.other_saw != state.flow.turn;
        if quiet >= if waits { RESAYS } else { QUIET } {
            self.say_keys(state);
        }
    }

    /// A few at a time, over and over from the first that is not there yet.
    fn say_parts(&self, state: &mut State) {
        let count = self.packed.len().div_ceil(PART);
        let first = state.other_has;
        if first >= count {
            return;
        }
        let end = count.min(first + PARTS);
        for _ in 0..3.min(end - first) {
            if !(first..end).contains(&state.next) {
                state.next = first;
            }
            let at = state.next;
            let part = self.packed.chunks(PART).nth(at).unwrap_or_default();
            self.say(state, Say::Part(at as u16, part.into()));
            state.next += 1;
        }
    }
}
