//! A TV as a voice: the YouTube on it plays, and is told what from here, as the site's own remote control on a phone does it.
//! The person links the two once with a code from the TV's settings. That goes by way of YouTube, which does not publish how, so
//! that it may be another one day. What is spoken was learned from the open-source ytcast by Marco Lucidi (MIT).

use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::api::{Ask, Fetch};
use super::deck::Track;
use super::{Heard, Sound, Voice, Why};
use crate::link::Input;
use crate::lyrics::written;
use crate::zones::clean;
use crate::{net, random};

const SITE: &str = "https://www.youtube.com/api/lounge/";
/// Whose page it is that asks.
const ORIGIN: (&str, &str) = ("Origin", "https://www.youtube.com");
/// What the TV calls this.
const NAME: &str = "FinalTools";
/// How often it is told where the song is, which the TV itself says only when something is another.
const TICK: Duration = Duration::from_millis(500);
/// The digits of a code.
pub const DIGITS: usize = 12;
/// A song is over this near to its end, and also when the TV did not say so this long after it, in seconds.
const NEAR: f64 = 3.0;
const MISSED: f64 = 10.0;
/// A connection that broke is made anew so often, and not at once.
const TRIES: u32 = 4;
const PAUSE: Duration = Duration::from_secs(2);
/// A song that is not heard of by then is asked for: the TV does not tell that it plays the one before once more.
const SILENT: Duration = Duration::from_secs(2);
/// No answer is longer while it is not whole.
const MOST: usize = 1 << 20;
/// Whoever lets go of the voice waits this long for the TV to be told.
const FAREWELL: Duration = Duration::from_millis(1500);

/// Follows an answer that goes on for minutes: its status, once it is over.
pub type Follow = Arc<dyn Fn(&str, &mut dyn FnMut(&[u8]) -> bool) -> Option<u32> + Send + Sync>;

/// How YouTube is asked. Another one in tests.
#[derive(Clone)]
pub struct Site {
    pub fetch: Fetch,
    pub follow: Follow,
}

impl Site {
    pub fn new(fetch: Fetch) -> Site {
        let headers = [(ORIGIN.0, ORIGIN.1.to_string())];
        let follow: Follow = Arc::new(move |url, on| net::follow(url, &headers, on));
        Site { fetch, follow }
    }
}

/// A TV that was linked. Whoever knows its key can play something on it.
#[derive(Clone, Deserialize, Serialize)]
pub struct Screen {
    /// A number of its own here.
    pub id: u64,
    pub key: String,
    pub name: String,
}

/// Why a code links no TV.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unlinked {
    /// YouTube knows no TV with this code, or not any more.
    Code,
    Silent,
}

/// Name and value of each, written for an address or as what is sent.
fn form(all: &[(&str, &str)]) -> String {
    let each = all.iter().map(|(n, v)| format!("{n}={}", written(v)));
    each.collect::<Vec<_>>().join("&")
}

fn post(site: &Site, path: &str, body: &[(&str, &str)]) -> Option<(u32, Vec<u8>)> {
    (site.fetch)(&Ask {
        url: format!("{SITE}{path}"),
        headers: vec![
            ("Content-Type", "application/x-www-form-urlencoded".into()),
            (ORIGIN.0, ORIGIN.1.into()),
        ],
        body: Some(form(body).into_bytes()),
    })
}

/// The TV that shows this code.
pub fn link(site: &Site, code: &str) -> Result<Screen, Unlinked> {
    let answer = post(site, "pairing/get_screen", &[("pairing_code", code)]);
    let (status, answer) = answer.ok_or(Unlinked::Silent)?;
    if status != 200 {
        return Err(match status {
            400..=499 if status != 429 => Unlinked::Code,
            _ => Unlinked::Silent,
        });
    }
    let answer: Value = serde_json::from_slice(&answer).unwrap_or_default();
    let own = &answer["screen"];
    let key = own["screenId"].as_str().filter(|k| !k.is_empty());
    let mut screen = Screen {
        id: random() as u64,
        key: key.ok_or(Unlinked::Code)?.into(),
        name: clean(own["name"].as_str().unwrap_or_default()),
    };
    // It is called 「YouTube on TV」 unless the person named it. Of which make it is says more.
    if screen.name.is_empty() || screen.name.starts_with("YouTube") {
        let found = Session::new(site, &screen.key, &name());
        let make = found.ok().and_then(|(session, first)| {
            session.leave(site);
            first.iter().find_map(make)
        });
        screen.name = make.unwrap_or("电视".into());
    }
    Ok(screen)
}

/// The TV among those that are connected.
fn tv(event: &Event) -> Option<Value> {
    if event.name != "loungeStatus" {
        return None;
    }
    let all: Value = serde_json::from_str(event.what["devices"].as_str()?).ok()?;
    let mut all = all.as_array()?.iter();
    all.find(|d| d["type"] == "LOUNGE_SCREEN").cloned()
}

fn make(event: &Event) -> Option<String> {
    let about: Value = serde_json::from_str(tv(event)?["deviceInfo"].as_str()?).ok()?;
    let make = clean(about["brand"].as_str()?);
    (!make.is_empty() && make.chars().count() <= 20).then_some(make)
}

/// What this one is called for as long as it is connected.
fn name() -> String {
    format!("{:032x}", random())
}

#[derive(Clone, Debug, PartialEq)]
struct Event {
    number: i64,
    name: String,
    what: Value,
}

/// What comes in pieces: before each list of events there is its length, which is not needed to know where it ends.
#[derive(Default)]
struct Cut(Vec<u8>);

impl Cut {
    fn feed(&mut self, part: &[u8]) -> Vec<Event> {
        self.0.extend_from_slice(part);
        let mut events = Vec::new();
        while let Some(begins) = self.0.iter().position(|b| *b == b'[') {
            let mut all = serde_json::Deserializer::from_slice(&self.0[begins..]).into_iter();
            match all.next() {
                Some(Ok(Value::Array(list))) => {
                    let ends = begins + all.byte_offset();
                    self.0.drain(..ends);
                    events.extend(list.iter().filter_map(Event::read));
                }
                Some(Err(e)) if e.is_eof() && self.0.len() <= MOST => break,
                _ => {
                    self.0.clear();
                    break;
                }
            }
        }
        events
    }
}

impl Event {
    /// Of 「[7, ["onStateChange", {…}]]」.
    fn read(of: &Value) -> Option<Event> {
        Some(Event {
            number: of[0].as_i64()?,
            name: of[1][0].as_str()?.into(),
            what: of[1][1].clone(),
        })
    }

    /// Numbers come as texts.
    fn number(&self, name: &str) -> Option<f64> {
        let of = &self.what[name];
        let read = of.as_f64().or_else(|| of.as_str()?.parse().ok());
        read.filter(|n: &f64| n.is_finite())
    }

    fn is(&self, name: &str) -> bool {
        self.what[name] == "true" || self.what[name] == true
    }
}

/// One connection to the TV.
struct Session {
    token: String,
    own: String,
    number: String,
    other: String,
    /// The last event that came.
    last: Arc<AtomicI64>,
    /// Nobody wants to hear of it any more.
    over: Arc<AtomicBool>,
    asks: u32,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.over.store(true, Ordering::SeqCst);
    }
}

impl Session {
    /// With what the TV says first.
    fn new(site: &Site, screen: &str, own: &str) -> Result<(Session, Vec<Event>), Why> {
        let answer = post(
            site,
            "pairing/get_lounge_token_batch",
            &[("screen_ids", screen)],
        );
        let (status, answer) = answer.ok_or(Why::Silent)?;
        let answer: Value = serde_json::from_slice(&answer).unwrap_or_default();
        let token = answer["screens"][0]["loungeToken"].as_str();
        let token = match token.filter(|t| status == 200 && !t.is_empty()) {
            Some(token) => token.to_string(),
            None if status == 200 || status == 404 => return Err(Why::Unlinked),
            None => return Err(Why::Silent),
        };
        let query = [
            ("RID", "1"),
            ("VER", "8"),
            ("CVER", "1"),
            ("auth_failure_option", "send_error"),
            ("device", "REMOTE_CONTROL"),
            ("app", "youtube-desktop"),
            ("name", NAME),
            ("id", own),
            ("mdx-version", "3"),
            ("capabilities", "que,dsdtr,atp"),
            ("loungeIdToken", &token),
        ];
        let path = format!("bc/bind?{}", form(&query));
        let (status, answer) = post(site, &path, &[("count", "0")]).ok_or(Why::Silent)?;
        let first = Cut::default().feed(&answer);
        let said = |name: &str| {
            let event = first.iter().find(|e| e.name == name);
            event.and_then(|e| e.what.as_str()).map(String::from)
        };
        let (Some(number), Some(other), 200) = (said("c"), said("S"), status) else {
            return Err(Why::Silent);
        };
        let last = first.last().map_or(0, |e| e.number);
        let session = Session {
            token,
            own: own.into(),
            number,
            other,
            last: Arc::new(last.into()),
            over: Arc::default(),
            asks: 1,
        };
        Ok((session, first))
    }

    fn path(&self, rid: &str) -> String {
        let last = self.last.load(Ordering::SeqCst).to_string();
        let query = form(&[
            ("RID", rid),
            ("VER", "8"),
            ("CVER", "1"),
            ("SID", &self.number),
            ("gsessionid", &self.other),
            ("AID", &last),
            ("id", &self.own),
            ("loungeIdToken", &self.token),
        ]);
        format!("bc/bind?{query}")
    }

    /// Whether YouTube took it.
    fn tell(&mut self, site: &Site, what: &str, with: &[(&str, String)]) -> bool {
        let offset = (self.asks - 1).to_string();
        self.asks += 1;
        let names: Vec<String> = with.iter().map(|w| format!("req0_{}", w.0)).collect();
        let mut body = vec![("count", "1"), ("ofs", &offset), ("req0__sc", what)];
        body.extend(names.iter().zip(with).map(|(n, w)| (n.as_str(), &*w.1)));
        let answer = post(site, &self.path(&self.asks.to_string()), &body);
        answer.is_some_and(|(status, _)| status == 200)
    }

    fn leave(&self, site: &Site) {
        let why = "MDX_SESSION_DISCONNECT_REASON_DISCONNECTED_BY_USER";
        let body = [("TYPE", "terminate"), ("clientDisconnectReason", why)];
        let _ = post(site, &self.path(&(self.asks + 1).to_string()), &body);
    }

    /// Tells what the TV says, on a thread of its own, until it is not wanted any more or the connection is lost.
    fn hear(&self, site: &Site, of: u64, say: Sender<Say>) {
        let (site, last, over) = (site.clone(), self.last.clone(), self.over.clone());
        let query = |last: i64, path: &str| format!("{path}&CI=0&TYPE=xmlhttp&AID={last}");
        // The last event is another each time.
        let path = self.path("rpc");
        let path = path
            .split('&')
            .filter(|p| !p.starts_with("AID="))
            .collect::<Vec<_>>()
            .join("&");
        std::thread::spawn(move || {
            while !over.load(Ordering::SeqCst) {
                let (began, mut cut) = (Instant::now(), Cut::default());
                let url = format!("{SITE}{}", query(last.load(Ordering::SeqCst), &path));
                let status = (site.follow)(&url, &mut |part| {
                    for event in cut.feed(part) {
                        last.store(event.number, Ordering::SeqCst);
                        let _ = say.send(Say::Heard(of, event));
                    }
                    !over.load(Ordering::SeqCst)
                });
                if status != Some(200) {
                    let _ = say.send(Say::Lost(of));
                    return;
                }
                // It ends every few minutes and is asked for again, but not all the time.
                if began.elapsed() < Duration::from_secs(1) {
                    std::thread::sleep(Duration::from_secs(1));
                }
            }
        });
    }
}

enum Say {
    Start {
        run: u64,
        id: String,
        from: f64,
    },
    Pause(bool),
    Seek(f64),
    Volume(f64, bool),
    Skip,
    End(Sender<()>),
    /// Of the connection with this number.
    Heard(u64, Event),
    Lost(u64),
}

/// The song that the TV was given, as far as it told of it.
#[derive(Default)]
struct Song {
    id: String,
    /// The number the TV gave to what it played before, and to what it told of last.
    before: Option<String>,
    last: Option<String>,
    /// It came to it, and was heard of it.
    ours: bool,
    begun: bool,
    /// The person wants it to go on, and it does.
    wants: bool,
    goes: bool,
    /// Where it was, and when that was.
    at: f64,
    when: Option<Instant>,
    of: Option<f64>,
    /// Whether what comes before it can be skipped, while there is something.
    ad: Option<bool>,
    /// The person chose something else on the TV.
    left: bool,
    over: bool,
}

impl Song {
    fn start(&mut self, id: &str, from: f64) {
        // The TV goes on with a song it has, and keeps its number.
        let ours = self.ours && !self.left && self.id == id;
        let before = self.last.take().or(self.before.take());
        *self = Song {
            id: id.into(),
            before: before.filter(|_| !ours),
            ours,
            wants: true,
            at: from,
            ..Song::default()
        };
    }

    fn is_silent(&self) -> bool {
        !self.id.is_empty() && !self.begun && !self.over && self.ad.is_none()
    }

    fn place(&self, now: Instant) -> f64 {
        let gone = self.when.filter(|_| self.goes);
        let at = self.at + gone.map_or(0.0, |w| now.duration_since(w).as_secs_f64());
        at.min(self.of.unwrap_or(f64::MAX))
    }

    fn tell(&self, now: Instant) -> Sound {
        Sound::At {
            at: self.place(now),
            of: self.of,
            plays: self.wants && !self.left,
        }
    }

    /// What there is to tell without a word from the TV.
    fn tick(&mut self, now: Instant) -> Option<Sound> {
        if self.over || self.left {
            return None;
        }
        if let Some(skips) = self.ad {
            return Some(Sound::Ad { skips });
        }
        let (when, of) = (self.when.filter(|_| self.goes)?, self.of);
        let at = self.at + now.duration_since(when).as_secs_f64();
        if of.is_some_and(|of| at > of + MISSED) {
            self.over = true;
            return Some(Sound::Over);
        }
        Some(self.tell(now))
    }

    fn hear(&mut self, event: &Event, now: Instant) -> Option<Sound> {
        match event.name.as_str() {
            "nowPlaying" => {
                let what = event.what["videoId"].as_str();
                if what == Some(&self.id) {
                    let number = event.what["cpn"].as_str();
                    if number.is_none() || number != self.before.as_deref() {
                        self.ours = true;
                        self.left = false;
                    }
                    return self.state(event, now);
                }
                // Until it comes to ours it tells of what was there before.
                if !self.ours || !self.begun || self.over || self.left {
                    return None;
                }
                self.at = self.place(now);
                (self.left, self.goes, self.wants, self.ad) = (true, false, false, None);
                Some(self.tell(now))
            }
            "onStateChange" => self.state(event, now),
            "onAdStateChange" | "adPlaying" if self.ours && self.ad.is_some() => {
                let skips = event.is("isSkipEnabled");
                self.ad = Some(skips);
                Some(Sound::Ad { skips })
            }
            "onVolumeChanged" => Some(Sound::Volume {
                part: (event.number("volume")? / 100.0).clamp(0.0, 1.0),
                muted: event.is("muted"),
            }),
            "loungeScreenDisconnected" => Some(Sound::Wrong(Why::NoScreen)),
            _ => None,
        }
    }

    fn state(&mut self, event: &Event, now: Instant) -> Option<Sound> {
        let number = event.what["cpn"].as_str();
        if let Some(number) = number {
            self.last = Some(number.into());
        }
        let old = number.is_some() && number == self.before.as_deref();
        if !self.ours || self.left || self.over || old {
            return None;
        }
        if (event.what["playabilityStatus"].as_str()).is_some_and(|s| s != "OK") {
            self.over = true;
            return Some(Sound::Wrong(Why::Gone));
        }
        let state = event.number("state")?;
        if state == 1081.0 {
            // The times are the ad's.
            let skips = self.ad.unwrap_or_default();
            (self.ad, self.goes) = (Some(skips), false);
            return Some(Sound::Ad { skips });
        }
        let at = event.number("currentTime").unwrap_or_default();
        let of = event.number("duration").filter(|of| *of > 0.0);
        match state {
            1.0 | 2.0 | 3.0 => {
                if state == 3.0 && !self.begun {
                    return None;
                }
                (self.at, self.when, self.of) = (at, Some(now), of.or(self.of));
                (self.goes, self.ad) = (state == 1.0, None);
                match state {
                    // It was told to rest before it could.
                    1.0 => self.wants |= self.begun,
                    2.0 => self.wants = false,
                    _ => {}
                }
                self.begun |= state != 3.0;
                Some(self.tell(now))
            }
            0.0 if self.begun && of.or(self.of).is_some_and(|of| at > of - NEAR) => {
                self.over = true;
                Some(Sound::Over)
            }
            _ => None,
        }
    }
}

pub struct Tv(Sender<Say>);

impl Tv {
    pub fn new(site: Site, screen: &Screen, back: Sender<Input>) -> Tv {
        let (say, said) = channel();
        let work = Work {
            site,
            screen: screen.key.clone(),
            own: name(),
            back,
            say: say.clone(),
            session: None,
            sessions: 0,
            run: 0,
            song: Song::default(),
            tries: 0,
            again: None,
            asked: Instant::now(),
        };
        std::thread::spawn(move || work.work(&said));
        Tv(say)
    }

    fn say(&self, say: Say) {
        let _ = self.0.send(say);
    }
}

impl Voice for Tv {
    fn start(&mut self, run: u64, track: &Track, from: f64) {
        let id = track.id.clone();
        self.say(Say::Start { run, id, from });
    }

    /// The TV is told of it once it is its turn.
    fn ahead(&mut self, _: Option<&Track>) {}

    fn pause(&mut self, on: bool) {
        self.say(Say::Pause(on));
    }

    fn seek(&mut self, to: f64) {
        self.say(Say::Seek(to));
    }

    fn volume(&mut self, part: f64, muted: bool) {
        self.say(Say::Volume(part, muted));
    }

    fn skip(&mut self) {
        self.say(Say::Skip);
    }
}

impl Drop for Tv {
    fn drop(&mut self) {
        let (done, over) = channel();
        self.say(Say::End(done));
        // The program may be about to end, and the TV would go on.
        let _ = over.recv_timeout(FAREWELL);
    }
}

struct Work {
    site: Site,
    screen: String,
    own: String,
    back: Sender<Input>,
    say: Sender<Say>,
    session: Option<Session>,
    sessions: u64,
    run: u64,
    song: Song,
    /// How often the connection was made anew in vain, and when it is tried again.
    tries: u32,
    again: Option<Instant>,
    /// When it was asked for a song or what became of it.
    asked: Instant,
}

impl Work {
    fn work(mut self, said: &Receiver<Say>) {
        let mut waits = Vec::new();
        loop {
            let next = match waits.is_empty() {
                true => match said.recv_timeout(TICK) {
                    Ok(next) => next,
                    Err(RecvTimeoutError::Timeout) => {
                        self.tick();
                        continue;
                    }
                    Err(RecvTimeoutError::Disconnected) => return,
                },
                false => waits.remove(0),
            };
            // A bar that is dragged says a lot, and the TV takes its time for each.
            waits.extend(said.try_iter());
            let is_last = |same: fn(&Say) -> bool| !waits.iter().any(same);
            match next {
                Say::End(done) => {
                    if let Some(mut session) = self.session.take() {
                        if self.run != 0 && !self.song.left {
                            session.tell(&self.site, "stopVideo", &[]);
                        }
                        session.leave(&self.site);
                    }
                    let _ = done.send(());
                    return;
                }
                Say::Start { run, id, from } => {
                    self.run = run;
                    (self.tries, self.again) = (0, None);
                    self.start(&id, from);
                }
                Say::Pause(on) => {
                    let again = !on && self.song.left;
                    self.song.wants = !on;
                    if again {
                        let (id, at) = (self.song.id.clone(), self.song.at);
                        self.start(&id, at);
                    } else {
                        self.tell(if on { "pause" } else { "play" }, &[]);
                    }
                }
                Say::Seek(to) if is_last(|s| matches!(s, Say::Seek(_))) => {
                    if self.song.left {
                        self.song.at = to;
                    } else {
                        self.tell("seekTo", &[("newTime", to.to_string())]);
                    }
                }
                Say::Volume(part, muted) if is_last(|s| matches!(s, Say::Volume(..))) => {
                    let volume = (part * 100.0).round().to_string();
                    let muted = muted.to_string();
                    self.tell("setVolume", &[("volume", volume), ("muted", muted)]);
                }
                Say::Seek(_) | Say::Volume(..) => {}
                Say::Skip => self.tell("skipAd", &[]),
                Say::Heard(of, event) if of == self.sessions => self.hear(&event),
                Say::Lost(of) if of == self.sessions => self.lost(),
                Say::Heard(..) | Say::Lost(_) => {}
            }
        }
    }

    fn sound(&self, sound: Sound) {
        let _ = self.back.send(Input::Tube(Heard::Sound(self.run, sound)));
    }

    fn connect(&mut self) -> Result<(), Why> {
        if self.session.is_some() {
            return Ok(());
        }
        let (mut session, first) = Session::new(&self.site, &self.screen, &self.own)?;
        if !first.iter().any(|e| tv(e).is_some()) {
            session.leave(&self.site);
            return Err(Why::NoScreen);
        }
        self.sessions += 1;
        session.hear(&self.site, self.sessions, self.say.clone());
        // What comes next is chosen here.
        let off = [("autoplayMode", "DISABLED".into())];
        session.tell(&self.site, "setAutoplayMode", &off);
        self.session = Some(session);
        for event in &first {
            self.hear(event);
        }
        Ok(())
    }

    fn start(&mut self, id: &str, from: f64) {
        self.song.start(id, from);
        self.asked = Instant::now();
        let song = [
            ("videoId", id.to_string()),
            ("videoIds", id.to_string()),
            ("currentIndex", "0".into()),
            ("currentTime", from.floor().to_string()),
        ];
        // A connection that was good a while ago may be none any more.
        for _ in 0..2 {
            if let Err(why) = self.connect() {
                return self.sound(Sound::Wrong(why));
            }
            // It may have told of the same song from before.
            self.song.start(id, from);
            let session = self.session.as_mut();
            if session.is_some_and(|s| s.tell(&self.site, "setPlaylist", &song)) {
                if self.song.ours {
                    self.tell("seekTo", &[("newTime", from.to_string())]);
                    self.tell("play", &[]);
                }
                return;
            }
            self.session = None;
        }
        self.sound(Sound::Wrong(Why::Silent));
    }

    fn tell(&mut self, what: &str, with: &[(&str, String)]) {
        let Some(session) = &mut self.session else {
            return;
        };
        if !session.tell(&self.site, what, with) {
            self.lost();
        }
    }

    /// The TV goes on by itself meanwhile.
    fn lost(&mut self) {
        self.session = None;
        self.again = Some(Instant::now());
    }

    fn hear(&mut self, event: &Event) {
        let begun = self.song.begun;
        let Some(sound) = self.song.hear(event, Instant::now()) else {
            return;
        };
        let rests = !begun && self.song.goes && !self.song.wants;
        self.sound(sound);
        if rests {
            self.tell("pause", &[]);
        }
    }

    fn tick(&mut self) {
        if self.again.is_some_and(|at| at <= Instant::now()) {
            self.again = None;
            match self.connect() {
                Ok(()) => {
                    self.tries = 0;
                    self.tell("getNowPlaying", &[]);
                }
                Err(_) if self.tries < TRIES => {
                    self.tries += 1;
                    self.again = Some(Instant::now() + PAUSE);
                }
                Err(why) => return self.sound(Sound::Wrong(why)),
            }
        }
        if self.song.is_silent() && self.asked.elapsed() > SILENT {
            self.asked = Instant::now();
            self.tell("getNowPlaying", &[]);
        }
        if let Some(sound) = self.song.tick(Instant::now()) {
            self.sound(sound);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lock;
    use serde_json::json;
    use std::sync::Mutex;

    const SOON: Duration = Duration::from_secs(10);

    fn event(name: &str, what: Value) -> Event {
        let (number, name) = (1, name.into());
        Event { number, name, what }
    }

    /// The TV tells numbers as texts.
    fn state(state: i32, at: f64, number: &str) -> Event {
        let what = json!({
            "state": state.to_string(), "currentTime": at.to_string(), "duration": "200", "cpn": number,
            "playabilityStatus": "OK",
        });
        event("onStateChange", what)
    }

    fn shows(id: &str) -> Event {
        let what = json!({"videoId": id, "state": "3", "currentTime": "0", "duration": "0"});
        event("nowPlaying", what)
    }

    fn at(at: f64, plays: bool) -> Option<Sound> {
        let of = Some(200.0);
        Some(Sound::At { at, of, plays })
    }

    /// The TV plays 「a」 with the number 「1」.
    fn played(now: Instant) -> Song {
        let mut song = Song::default();
        song.start("a", 0.0);
        song.hear(&shows("a"), now);
        assert_eq!(song.hear(&state(1, 0.0, "1"), now), at(0.0, true));
        song
    }

    #[test]
    fn what_comes_in_pieces_is_read_once_it_is_whole() {
        let all = "31\n[[1,[\"c\",\"电视\",8]],[2,[\"noop\"]]]\n12\n[[3,[\"S\",\"x\"]]]\n";
        for size in 1..all.len() {
            let mut cut = Cut::default();
            let parts = all.as_bytes().chunks(size);
            let events: Vec<Event> = parts.flat_map(|p| cut.feed(p)).collect();
            let read: Vec<_> = events.iter().map(|e| (e.number, e.name.as_str())).collect();
            assert_eq!(read, [(1, "c"), (2, "noop"), (3, "S")], "{size}");
            assert_eq!(events[0].what, "电视");
        }
        let mut cut = Cut::default();
        assert!(cut.feed(b"<html>[no] list</html>").is_empty());
        assert_eq!(cut.feed(b"9\n[[4,[\"a\"]]]").len(), 1);
    }

    #[test]
    fn a_song_is_followed_from_what_the_tv_tells() {
        let now = Instant::now();
        let later = |s: u64| now + Duration::from_secs(s);
        let mut song = played(now);
        assert_eq!(song.tick(later(5)), at(5.0, true), "it says nothing itself");
        assert_eq!(song.hear(&state(2, 6.0, "1"), later(6)), at(6.0, false));
        assert_eq!(song.tick(later(60)), None);
        // Somebody plays on with the TV's own remote control.
        assert_eq!(song.hear(&state(1, 6.0, "1"), later(60)), at(6.0, true));
        assert_eq!(song.hear(&state(3, 190.0, "1"), later(61)), at(190.0, true));
        assert_eq!(song.tick(later(65)), None, "it waits for more of it");
        song.hear(&state(1, 190.0, "1"), later(66));
        assert_eq!(
            song.hear(&state(0, 200.0, "1"), later(76)),
            Some(Sound::Over)
        );
        assert_eq!(song.tick(later(99)), None);
        // Of the end of one nothing may be heard.
        let mut song = played(now);
        assert_eq!(song.tick(later(205)), at(200.0, true));
        assert_eq!(song.tick(later(211)), Some(Sound::Over));
        assert_eq!(song.tick(later(212)), None);
    }

    #[test]
    fn what_is_told_of_the_song_before_is_not_of_this_one() {
        let now = Instant::now();
        let mut song = played(now);
        song.start("b", 30.0);
        assert_eq!(song.hear(&state(0, 200.0, "1"), now), None);
        assert_eq!(song.hear(&shows("a"), now), None);
        assert_eq!(song.hear(&shows("b"), now), None);
        assert_eq!(song.hear(&state(0, 200.0, "1"), now), None);
        assert_eq!(song.hear(&state(-1, 30.0, "2"), now), None);
        assert_eq!(song.hear(&state(1, 30.0, "2"), now), at(30.0, true));
        // The same once more keeps its number, and is not told of anew.
        song.hear(&state(0, 200.0, "2"), now);
        song.start("b", 0.0);
        assert!(song.is_silent());
        assert_eq!(song.hear(&state(1, 1.0, "2"), now), at(1.0, true));
        assert!(!song.is_silent());
    }

    #[test]
    fn something_else_that_is_chosen_on_the_tv_is_left_alone() {
        let now = Instant::now();
        let mut song = played(now);
        let then = now + Duration::from_secs(9);
        assert_eq!(song.hear(&shows("other"), then), at(9.0, false));
        assert_eq!(song.hear(&state(1, 50.0, "7"), then), None);
        assert_eq!(song.hear(&shows("third"), then), None);
        assert_eq!(song.tick(then), None);
        assert!(song.left);
        // It is given to the TV anew, not told to go on.
        song.start("a", 9.0);
        assert!(!song.ours && !song.left);
    }

    #[test]
    fn an_ad_is_no_part_of_the_song_and_a_song_may_not_be_there() {
        let now = Instant::now();
        let mut song = Song::default();
        song.start("a", 0.0);
        song.hear(&shows("a"), now);
        let ad = |skips| Some(Sound::Ad { skips });
        assert_eq!(song.hear(&state(1081, 3.0, "1"), now), ad(false));
        let skips = json!({"adState": "1", "isSkipEnabled": "true"});
        assert_eq!(song.hear(&event("onAdStateChange", skips), now), ad(true));
        assert_eq!(song.tick(now), ad(true), "it is still there");
        assert_eq!(song.hear(&state(1, 0.0, "2"), now), at(0.0, true));
        song.start("b", 0.0);
        song.hear(&shows("b"), now);
        let gone = json!({"state": "5", "cpn": "3", "playabilityStatus": "ERROR"});
        let gone = song.hear(&event("onStateChange", gone), now);
        assert_eq!(gone, Some(Sound::Wrong(Why::Gone)));
        let off = event("loungeScreenDisconnected", json!({}));
        assert_eq!(song.hear(&off, now), Some(Sound::Wrong(Why::NoScreen)));
    }

    /// YouTube with one TV, which does what it is told only as far as it is written down.
    struct Fake {
        site: Site,
        /// The commands, with what each is told: 「seekTo newTime=3」.
        told: Receiver<String>,
        /// What the TV says next. Dropped, the connection is lost.
        says: Mutex<Option<Sender<Event>>>,
        on: Arc<AtomicBool>,
        lists: Receiver<Sender<Event>>,
    }

    fn fake() -> Fake {
        let (tell, told) = channel::<String>();
        let (list, lists) = channel::<Sender<Event>>();
        let (tell, list) = (Mutex::new(tell), Mutex::new(list));
        let on = Arc::new(AtomicBool::new(true));
        let is_on = on.clone();
        let fetch: Fetch = Arc::new(move |ask| {
            let body = String::from_utf8(ask.body.clone().unwrap()).unwrap();
            let path = ask.url.strip_prefix(SITE).unwrap();
            let answer = match path.split('?').next().unwrap() {
                "pairing/get_screen" => match body.as_str() {
                    "pairing_code=123456789012" => {
                        json!({"screen": {"screenId": "key", "name": "YouTube on TV"}}).to_string()
                    }
                    "pairing_code=2" => {
                        json!({"screen": {"screenId": "key", "name": "客厅"}}).to_string()
                    }
                    _ => return Some((404, vec![])),
                },
                "pairing/get_lounge_token_batch" if body == "screen_ids=key" => {
                    json!({"screens": [{"loungeToken": "token"}]}).to_string()
                }
                "pairing/get_lounge_token_batch" => json!({"screens": []}).to_string(),
                "bc/bind" if body == "count=0" => {
                    assert!(path.contains("?RID=1&") && path.ends_with("&loungeIdToken=token"));
                    let about = json!({"brand": "Xiaomi", "model": "MiTV"}).to_string();
                    let own = json!({"type": "REMOTE_CONTROL"});
                    let tv = json!({"type": "LOUNGE_SCREEN", "deviceInfo": about});
                    let devices = if is_on.load(Ordering::SeqCst) {
                        json!([own, tv])
                    } else {
                        json!([own])
                    };
                    let all = json!([
                        [0, ["c", "number", "", 8]], [1, ["S", "other"]],
                        [2, ["loungeStatus", {"devices": devices.to_string()}]],
                    ]);
                    format!("99\n{all}")
                }
                "bc/bind" => {
                    assert!(path.contains("SID=number&gsessionid=other"), "{path}");
                    let what = match body.split_once("&req0__sc=") {
                        Some((_, what)) => what.replace("&req0_", " "),
                        None => "bye".into(),
                    };
                    let _ = lock(&tell).send(what);
                    "1\n[]".into()
                }
                path => panic!("{path}"),
            };
            Some((200, answer.into_bytes()))
        });
        let follow: Follow = Arc::new(move |url, on| {
            assert!(url.contains("RID=rpc") && url.contains("&AID=2"), "{url}");
            let (say, said) = channel::<Event>();
            lock(&list).send(say).ok()?;
            for event in said {
                let text = json!([[2, [event.name, event.what]]]).to_string();
                if !on(text.as_bytes()) {
                    return Some(200);
                }
            }
            None
        });
        let site = Site { fetch, follow };
        let says = Mutex::default();
        Fake {
            site,
            told,
            says,
            on,
            lists,
        }
    }

    impl Fake {
        fn tv(&self) -> (Tv, Receiver<Input>) {
            let (back, heard) = channel();
            let screen = Screen {
                id: 1,
                key: "key".into(),
                name: "电视".into(),
            };
            (Tv::new(self.site.clone(), &screen, back), heard)
        }

        fn is_told(&self, what: &str) {
            assert_eq!(self.told.recv_timeout(SOON).unwrap(), what);
        }

        fn says(&self, event: Event) {
            let mut says = lock(&self.says);
            let to = says.get_or_insert_with(|| self.lists.recv_timeout(SOON).unwrap());
            to.send(event).unwrap();
        }
    }

    fn track(id: &str) -> Track {
        Track {
            id: id.into(),
            ..Track::default()
        }
    }

    fn sound(heard: &Receiver<Input>, is: impl Fn(Sound) -> bool) -> u64 {
        loop {
            if let Input::Tube(Heard::Sound(run, sound)) = heard.recv_timeout(SOON).unwrap() {
                if is(sound) {
                    return run;
                }
            }
        }
    }

    const FIRST: &str = "setPlaylist videoId=a videoIds=a currentIndex=0 currentTime=12";

    #[test]
    fn a_tv_is_found_by_its_code_and_named_by_its_make() {
        let fake = fake();
        let own = link(&fake.site, "123456789012").ok().unwrap();
        assert_eq!((own.key.as_str(), own.name.as_str()), ("key", "Xiaomi"));
        fake.is_told("bye");
        assert_eq!(link(&fake.site, "2").ok().unwrap().name, "客厅");
        assert_eq!(link(&fake.site, "3").err(), Some(Unlinked::Code));
        let site = Site {
            fetch: Arc::new(|_| None),
            ..fake.site.clone()
        };
        assert_eq!(link(&site, "2").err(), Some(Unlinked::Silent));
    }

    #[test]
    fn the_tv_does_what_it_is_told_and_is_silent_in_the_end() {
        let fake = fake();
        let (mut tv, heard) = fake.tv();
        tv.start(7, &track("a"), 12.7);
        fake.is_told("setAutoplayMode autoplayMode=DISABLED");
        fake.is_told(FIRST);
        // Told to rest before it could.
        tv.pause(true);
        fake.is_told("pause");
        fake.says(shows("a"));
        fake.says(state(1, 12.0, "1"));
        assert_eq!(sound(&heard, |s| Some(s) == at(12.0, false)), 7);
        fake.is_told("pause");
        fake.says(state(2, 12.0, "1"));
        tv.pause(false);
        fake.is_told("play");
        tv.seek(40.5);
        fake.is_told("seekTo newTime=40.5");
        tv.volume(0.305, false);
        fake.is_told("setVolume volume=31 muted=false");
        fake.says(event(
            "onVolumeChanged",
            json!({"volume": "31", "muted": "false"}),
        ));
        sound(&heard, |s| {
            s == Sound::Volume {
                part: 0.31,
                muted: false,
            }
        });
        // Somebody chose something else there.
        fake.says(shows("other"));
        sound(&heard, |s| matches!(s, Sound::At { plays: false, .. }));
        tv.pause(false);
        let again = fake.told.recv_timeout(SOON).unwrap();
        assert!(again.starts_with("setPlaylist videoId=a "), "{again}");
        drop(tv);
        fake.is_told("stopVideo");
        fake.is_told("bye");
    }

    #[test]
    fn a_lost_connection_is_made_anew_and_a_tv_that_is_off_is_told() {
        let fake = fake();
        let (mut tv, heard) = fake.tv();
        tv.start(1, &track("a"), 12.0);
        fake.is_told("setAutoplayMode autoplayMode=DISABLED");
        fake.is_told(FIRST);
        fake.says(shows("a"));
        fake.says(state(1, 12.0, "1"));
        sound(&heard, |s| matches!(s, Sound::At { .. }));
        *lock(&fake.says) = None;
        fake.is_told("setAutoplayMode autoplayMode=DISABLED");
        fake.is_told("getNowPlaying");
        fake.says(state(2, 14.0, "1"));
        sound(&heard, |s| Some(s) == at(14.0, false));
        drop(tv);
        fake.on.store(false, Ordering::SeqCst);
        let (mut tv, heard) = fake.tv();
        tv.start(2, &track("a"), 0.0);
        assert_eq!(sound(&heard, |s| s == Sound::Wrong(Why::NoScreen)), 2);
        // Another account took it, or YouTube threw it away.
        let screen = Screen {
            id: 2,
            key: "old".into(),
            name: "电视".into(),
        };
        let (back, heard) = channel();
        let mut tv = Tv::new(fake.site.clone(), &screen, back);
        tv.start(3, &track("a"), 0.0);
        sound(&heard, |s| s == Sound::Wrong(Why::Unlinked));
    }
}
