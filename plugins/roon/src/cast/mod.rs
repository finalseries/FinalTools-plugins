//! A TV that shows what plays: its cover, and its words as they are sung. It is heard there too, unless the person wants only
//! to see it: what this computer plays goes there as [`crate::air`] has it. The TV opens a page of FinalTools' own (`tv/` in this plug-in's folder), by Google Cast, and is told by this computer
//! what is on it ([`tell`]). It is found in the local network ([`find`]) and spoken with there ([`wire`]).
//!
//! One TV shows it at a time, the one the person chose, and only since then: it is not remembered. Who opens something else on
//! the TV is not interrupted.

pub mod find;
mod tell;
mod wire;

use std::cell::Cell;
use std::io;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::air::Far;
use crate::lock;
use crate::player::Player;
use crate::session::called;
use crate::smtc::Key;
use find::Tv;
use tell::Teller;
pub use wire::{dial, Dial};
use wire::{Message, Wire};

/// The page, as Google knows it.
pub const APP: &str = "432A1E0F";
/// What the page and this speak of.
const SPACE: &str = "urn:x-cast:com.finaltools.nowplaying";
const CONNECTION: &str = "urn:x-cast:com.google.cast.tp.connection";
const HEARTBEAT: &str = "urn:x-cast:com.google.cast.tp.heartbeat";
const RECEIVER: &str = "urn:x-cast:com.google.cast.receiver";
/// The TV itself, whatever is open on it.
const TV: &str = "receiver-0";

/// How long TVs have to answer.
const LOOKS: Duration = Duration::from_secs(4);

/// How long things take.
#[derive(Clone, Copy)]
pub struct Times {
    /// The TV is asked whether it is still there, and is not when nothing came for so long.
    pub asks: Duration,
    pub silent: Duration,
    /// The page has so long to open.
    pub opens: Duration,
    /// A connection that broke is made anew after this, and so often.
    pub again: Duration,
    pub tries: u32,
}

impl Default for Times {
    fn default() -> Times {
        Times {
            asks: Duration::from_secs(5),
            silent: Duration::from_secs(16),
            opens: Duration::from_secs(25),
            again: Duration::from_secs(2),
            tries: 5,
        }
    }
}

/// Why a TV does not show it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// It does not answer.
    Silent,
    /// It does not open the page.
    Refused,
    /// It opened the page, and that says nothing.
    Page,
    /// Something else was opened on it, or this was closed.
    Left,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum How {
    #[default]
    No,
    Opens,
    Shows,
    /// It was to, and does not.
    Not(Why),
}

/// The TVs, and what is wanted of them.
#[derive(Clone, Debug, Default)]
pub struct Screens {
    /// They are looked for just now.
    pub looks: bool,
    pub found: Vec<Tv>,
    /// Counts the times they were looked for.
    pub(crate) asks: u64,
    /// The one that is to show it.
    pub wanted: Option<Tv>,
    /// And how that is, or how it ended with the one that was `last`.
    pub how: How,
    pub last: Option<Tv>,
    /// What shows it can be heard as well, and is not although it should be.
    pub sounds: bool,
    pub mute: bool,
}

impl Screens {
    /// The person wants to see which there are.
    pub fn look(&mut self) {
        if !self.looks {
            (self.looks, self.asks) = (true, self.asks + 1);
        }
    }

    /// This one is to show it, or none any more.
    pub fn show(&mut self, tv: Option<Tv>) {
        self.how = match tv {
            Some(_) => How::Opens,
            None => How::No,
        };
        self.last = tv.clone();
        self.wanted = tv;
        (self.sounds, self.mute) = (false, false);
    }

    /// It could be heard there.
    pub fn is_heard(&self) -> bool {
        self.wanted.is_some() && self.how == How::Shows && self.sounds
    }

    /// This one shows it now. The person may have chosen another one meanwhile.
    fn shows(&mut self, tv: &Tv, sounds: bool) {
        if self.wanted.as_ref() == Some(tv) {
            (self.how, self.sounds) = (How::Shows, sounds);
        }
    }

    /// It does not show it, for this reason. The person may have chosen another one meanwhile.
    fn ended(&mut self, tv: &Tv, why: Why) {
        if self.wanted.as_ref() == Some(tv) {
            (self.wanted, self.how) = (None, How::Not(why));
            (self.sounds, self.mute) = (false, false);
        }
    }

    fn found(&mut self, tv: Tv) {
        match self.found.iter_mut().find(|f| f.id == tv.id) {
            Some(known) => *known = tv,
            None => self.found.push(tv),
        }
    }
}

/// How it went with a TV.
#[derive(Debug)]
enum End {
    /// It is not wanted there any more.
    Done,
    Not(Why),
    /// The connection broke, after the page was there or before.
    Broke(bool),
}

impl From<io::Error> for End {
    fn from(_: io::Error) -> End {
        End::Broke(false)
    }
}

/// What a page is reached by, and closed by.
#[derive(Clone, PartialEq)]
struct Page {
    transport: String,
    session: String,
}

/// The page, if it is what is open on the TV.
fn page(status: &Value) -> Option<Page> {
    let all = status["status"]["applications"].as_array()?;
    let own = all.iter().find(|a| a["appId"] == APP)?;
    let text = |name: &str| own[name].as_str().map(str::to_owned);
    Some(Page {
        transport: text("transportId")?,
        session: text("sessionId")?,
    })
}

/// How loud the TV is, of one, and whether muted. None for one that is not made louder from here.
fn volume(status: &Value) -> Option<(f64, bool)> {
    let own = &status["status"]["volume"];
    let fixed = own["controlType"] == "fixed";
    let level = own["level"].as_f64().filter(|_| !fixed)?;
    Some((level, own["muted"].as_bool().unwrap_or_default()))
}

/// A key of the TV's remote, as the page tells it. It is for what the TV shows, which may have changed on the way here.
fn key(player: &Player, what: &Value) {
    let Some(zone) = player.live() else {
        return;
    };
    let key = match what["do"].as_str() {
        Some("play") => Key::Play,
        Some("pause") => Key::Pause,
        Some("prev") => Key::Previous,
        Some("next") => Key::Next,
        Some("seek") => {
            let length = zone.playing.as_ref().and_then(|p| p.length);
            let told = (what["song"].as_u64(), what["to"].as_f64(), length);
            if let (Some(song), Some(to), Some(length)) = told {
                let to = (to / 1000.).round().min(length).max(0.);
                player.seek(song, to as i32);
            }
            return;
        }
        _ => return,
    };
    if let Some(what) = called(zone, key) {
        player.control(what);
    }
}

struct Visit<'a> {
    player: &'a Arc<Mutex<Player>>,
    /// The sound for it, and whether the page said that it does not play that.
    far: &'a Far,
    mute: bool,
    /// How loud the TV was last.
    volume: Option<(f64, bool)>,
    /// What it was asked to be the last time.
    turned: Option<(f64, bool)>,
    tv: &'a Tv,
    times: Times,
    looked: &'a Cell<u64>,
    wire: Wire,
    asks: u64,
    page: Option<Page>,
    opened: bool,
    /// Which of the pages it is that said it listens, and what it was told.
    listens: Option<Value>,
    teller: Teller,
}

impl Visit<'_> {
    fn ask(&mut self, mut what: Value) -> io::Result<()> {
        self.asks += 1;
        what["requestId"] = json!(self.asks);
        self.wire.send(TV, RECEIVER, what.to_string())
    }

    fn connect(&mut self, to: &str) -> io::Result<()> {
        let hello = json!({"type": "CONNECT", "origin": {}});
        self.wire.send(to, CONNECTION, hello.to_string())
    }

    /// Whether it is still to be there.
    fn wanted(&self) -> bool {
        let player = lock(self.player);
        !player.is_closed() && player.screens().wanted.as_ref() == Some(self.tv)
    }

    /// `was` there before: then it is not opened anew, somebody may have closed it.
    fn work(&mut self, was: bool, rings: &Receiver<()>) -> Result<(), End> {
        self.connect(TV)?;
        self.ask(json!({"type": "GET_STATUS"}))?;
        let begun = Instant::now();
        let (mut heard, mut asked, mut greeted) = (begun, begun, begun);
        while self.wanted() {
            look(self.player, self.looked);
            self.air()?;
            if let Some(message) = self.wire.hear()? {
                heard = Instant::now();
                self.hear(&message, was)?;
                continue;
            }
            // Only that something changed is told, and it is looked at each time.
            while rings.try_recv().is_ok() {}
            let now = Instant::now();
            if now - heard > self.times.silent {
                return Err(End::Broke(false));
            }
            if now - asked > self.times.asks {
                asked = now;
                let ping = json!({"type": "PING"}).to_string();
                self.wire.send(TV, HEARTBEAT, ping)?;
                // The page goes when it has not heard this for a minute.
                if self.listens.is_some() {
                    self.greet()?;
                }
            }
            if self.listens.is_some() {
                self.tell(now)?;
            } else if self.page.is_some() && now - greeted > self.times.again {
                // It was not there yet when it was greeted first.
                greeted = now;
                self.greet()?;
            } else if now - begun > self.times.opens {
                return Err(End::Not(match self.page {
                    Some(_) => Why::Page,
                    None => Why::Refused,
                }));
            }
        }
        Ok(())
    }

    /// Hands over the sound there is for it, and has the TV be as loud as is wanted.
    fn air(&mut self) -> io::Result<()> {
        let Some(page) = &self.page else {
            return Ok(());
        };
        for one in self.far.take() {
            self.wire.send(&page.transport, SPACE, one.to_string())?;
        }
        if let Some((level, muted)) = self.far.turns() {
            // Each by itself: a TV takes only one of them at a time. What it was asked for last may not have been told yet, so
            // both have to be that already.
            let known = [self.volume, self.turned.replace((level, muted))];
            let is = |same: &dyn Fn((f64, bool)) -> bool| match known {
                [None, None] => false,
                known => known.into_iter().flatten().all(same),
            };
            if !is(&|(was, _)| (level - was).abs() <= 1e-3) {
                self.ask(json!({"type": "SET_VOLUME", "volume": {"level": level}}))?;
            }
            if !is(&|(_, mute)| muted == mute) {
                self.ask(json!({"type": "SET_VOLUME", "volume": {"muted": muted}}))?;
            }
        }
        Ok(())
    }

    /// The page answers that, and is told that the keys of the remote are heard here.
    fn greet(&mut self) -> io::Result<()> {
        let Some(page) = &self.page else {
            return Ok(());
        };
        // The page has a few texts of its own.
        let hello = json!({"t": "hello", "keys": 1, "lang": lang::tag()}).to_string();
        self.wire.send(&page.transport, SPACE, hello)
    }

    fn tell(&mut self, now: Instant) -> io::Result<()> {
        let Some(page) = &self.page else {
            return Ok(());
        };
        let all = self.teller.next(&lock(self.player), now);
        for one in all {
            self.wire.send(&page.transport, SPACE, one)?;
        }
        Ok(())
    }

    fn hear(&mut self, message: &Message, was: bool) -> Result<(), End> {
        let what: Value = serde_json::from_str(&message.text).unwrap_or_default();
        let kind = what["type"].as_str().unwrap_or_default();
        let from_page = self
            .page
            .as_ref()
            .is_some_and(|p| p.transport == message.from);
        if (message.space.as_str(), kind) == (RECEIVER, "RECEIVER_STATUS") {
            self.volume = volume(&what);
            self.far.is_loud(self.volume);
        }
        match (message.space.as_str(), kind) {
            (HEARTBEAT, "PING") => {
                let pong = json!({"type": "PONG"}).to_string();
                self.wire.send(&message.from, HEARTBEAT, pong)?;
            }
            (RECEIVER, "RECEIVER_STATUS") => match (page(&what), &self.page) {
                (Some(new), Some(old)) if new == *old => {}
                // Another computer opened it anew.
                (Some(_), Some(_)) => return Err(End::Not(Why::Left)),
                (Some(new), None) => {
                    self.connect(&new.transport)?;
                    self.page = Some(new);
                    self.greet()?;
                }
                (None, Some(_)) => return Err(End::Not(Why::Left)),
                (None, None) if was => return Err(End::Not(Why::Left)),
                (None, None) if !self.opened => {
                    self.opened = true;
                    self.ask(json!({"type": "LAUNCH", "appId": APP}))?;
                }
                // What was open before is still being closed.
                (None, None) => {}
            },
            (RECEIVER, "LAUNCH_ERROR" | "INVALID_REQUEST") => {
                return Err(End::Not(Why::Refused));
            }
            (CONNECTION, "CLOSE") if from_page => return Err(End::Not(Why::Left)),
            // It is there, or it began anew and knows nothing.
            (SPACE, _)
                if from_page
                    && what["t"] == "hello"
                    && self.listens.as_ref() != Some(&what["id"]) =>
            {
                self.listens = Some(what["id"].clone());
                self.teller = Teller::default();
                // One from before it could be heard says nothing of that.
                let sounds = what["sound"].as_u64().is_some_and(|s| s > 0);
                match sounds {
                    true => self.far.comes(),
                    false => self.far.goes(),
                }
                self.mute = false;
                lock(self.player).screen(|s| {
                    s.shows(self.tv, sounds);
                    s.mute = false;
                });
            }
            (SPACE, _) if from_page && what["t"] == "heard" => {
                let (id, at) = (what["id"].as_u64(), what["at"].as_f64());
                if let (Some(id), Some(at)) = (id, at) {
                    self.far.tells(id, at as u64);
                }
                let mute = what["mute"].as_bool().unwrap_or_default();
                if std::mem::replace(&mut self.mute, mute) != mute {
                    lock(self.player).screen(|s| s.mute = mute);
                }
            }
            (SPACE, _) if from_page && self.listens.is_some() && what["t"] == "key" => {
                key(&lock(self.player), &what);
            }
            _ => {}
        }
        Ok(())
    }

    /// The TV goes back to where it was.
    fn leave(&mut self) {
        if let Some(page) = self.page.take() {
            let _ = self.ask(json!({"type": "STOP", "sessionId": page.session}));
            // It is told once it did, or not at all.
            let by = Instant::now() + Duration::from_millis(400);
            while Instant::now() < by {
                match self.wire.hear() {
                    Ok(Some(m)) if m.space == RECEIVER => break,
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
        }
    }
}

/// Has `tv` show what plays, for as long as that is wanted.
fn show(
    player: &Arc<Mutex<Player>>,
    tv: &Tv,
    (dial, times): (&Dial, Times),
    looked: &Cell<u64>,
    rings: &Receiver<()>,
) -> End {
    let far = lock(player).far();
    let visit = |was: bool| -> Result<(), End> {
        let line = dial(tv.at)?;
        let mut visit = Visit {
            player,
            far: &far,
            mute: false,
            volume: None,
            turned: None,
            tv,
            times,
            looked,
            wire: Wire::new(line),
            asks: 0,
            page: None,
            opened: false,
            listens: None,
            teller: Teller::default(),
        };
        let end = visit.work(was, rings);
        // Whatever comes now, it hears nothing any more. What it did not is heard once it is back.
        far.goes();
        match end {
            Ok(()) => {
                visit.leave();
                Ok(())
            }
            Err(End::Broke(_)) => Err(End::Broke(visit.listens.is_some())),
            Err(end) => {
                // A page that says nothing does not stay.
                if matches!(end, End::Not(Why::Page)) {
                    visit.leave();
                }
                Err(end)
            }
        }
    };
    let (mut was, mut tries) = (false, 0);
    loop {
        match visit(was) {
            Ok(()) => return End::Done,
            Err(End::Broke(there)) => {
                if there {
                    (was, tries) = (true, 0);
                }
                tries += 1;
                // One that never answered is not there.
                if tries > if was { times.tries } else { 2 } {
                    return End::Not(Why::Silent);
                }
            }
            Err(end) => return end,
        }
        let by = Instant::now() + times.again;
        loop {
            let left = by.saturating_duration_since(Instant::now());
            let own = lock(player);
            if own.is_closed() || own.screens().wanted.as_ref() != Some(tv) {
                return End::Done;
            }
            drop(own);
            if left.is_zero() {
                break;
            }
            if rings.recv_timeout(left) == Err(RecvTimeoutError::Disconnected) {
                return End::Done;
            }
        }
    }
}

/// Looks for TVs beside whatever else goes on, if that is wanted since it was `looked`.
fn look(player: &Arc<Mutex<Player>>, looked: &Cell<u64>) {
    let asks = lock(player).screens().asks;
    if looked.replace(asks) == asks {
        return;
    }
    let player = player.clone();
    std::thread::spawn(move || {
        // One that is gone is not offered any more, but not before that is known.
        let mut found = Vec::new();
        find::look(LOOKS, |tv| {
            found.push(tv.id.clone());
            let mut player = lock(&player);
            player.screen(|s| s.found(tv));
            player.is_closed()
        });
        lock(&player).screen(|s| {
            s.looks = false;
            s.found.retain(|tv| found.contains(&tv.id));
        });
    });
}

/// Has the TV that is wanted show what `player` has, each time it `rings`, until it is closed. `alive` is dropped then.
pub fn follow(
    player: Arc<Mutex<Player>>,
    dial: Dial,
    times: Times,
    rings: Receiver<()>,
    alive: Sender<()>,
) {
    std::thread::spawn(move || {
        let _alive = alive;
        let looked = Cell::new(0);
        loop {
            let wanted = {
                let player = lock(&player);
                if player.is_closed() {
                    return;
                }
                player.screens().wanted.clone()
            };
            look(&player, &looked);
            match wanted {
                Some(tv) => {
                    if let End::Not(why) = show(&player, &tv, (&dial, times), &looked, &rings) {
                        lock(&player).screen(|s| s.ended(&tv, why));
                    }
                }
                None => {
                    if rings.recv().is_err() {
                        return;
                    }
                    while rings.try_recv().is_ok() {}
                }
            }
        }
    });
}

#[cfg(test)]
mod tests;
