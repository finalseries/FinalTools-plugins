//! YouTube as a source. It is spoken with as with a Roon Server: the same orders come in, and the same news of one zone, its
//! queue and its covers go out, so that the window, the strip and the hotkeys need not know the difference. What is played
//! is kept here ([`deck`]), found on the site ([`api`], [`shelf`]), and heard through one of two voices: yt-dlp and Windows'
//! own player ([`native`]), or the site's own page in a browser that is not seen ([`web`]).

pub mod api;
pub mod deck;
#[allow(unsafe_code)]
mod native;
pub mod shelf;
#[allow(unsafe_code)]
mod web;

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::browse::Act;
use crate::link::{Desk, Input, News, Order, Side, Way};
use crate::queue::{self, Queued};
use crate::zones::{Again, Lines, Output, Playing, Settings, State, Volume, Zone, Zones};
use crate::{lock, net, random, win};
use api::{Account, Client, Fetch, Wrong};
use deck::{Deck, Track};
use shelf::Shelf;

/// The one output there is, and its zone.
pub const OUTPUT: &str = "youtube";
/// Threads that fetch covers.
const PAINTERS: usize = 4;
/// Pressed later than this, the button for the one before starts the song anew.
const ANEW: f64 = 5.0;
/// With fewer songs to come than this, more like them are asked for.
const FEW: usize = 3;
/// So many songs in a row that cannot be played are passed over. After that it is not the songs.
const PASSED: usize = 3;
/// What the voice tells for this long after an order may be from before it.
const OBEYS: Duration = Duration::from_secs(2);
/// The volume is moved in many small steps, and only the last is worth a file.
const SETTLED: Duration = Duration::from_secs(2);
/// Without a word from the voice for so long, there comes none. yt-dlp first waits as long as YouTube wants it to.
const NATIVE: Duration = Duration::from_secs(180);
const WEB: Duration = Duration::from_secs(45);
/// One search is refused for each kind there is, and that is said once.
const ONCE: Duration = Duration::from_secs(10);

/// Why nothing is to be heard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// No yt-dlp.
    NoProgram,
    /// yt-dlp has nothing to run the page's JavaScript with.
    NoRuntime,
    /// YouTube does not want to be asked this way.
    Refused,
    /// Not this song, which others may be: a private one, one for other countries or for those who signed in.
    Gone,
    TooLong,
    Unplayable,
    /// No WebView2.
    NoWeb,
    /// It plays, and cannot be made as loud as it is to be.
    NoSound,
    Silent,
}

impl Why {
    pub fn text(self) -> &'static str {
        match self {
            Why::NoProgram => "播放 YouTube 需要先安装 yt-dlp",
            Why::NoRuntime => "yt-dlp 还需要 Deno 或 Node.js",
            Why::Refused => "YouTube 没有给出这首歌",
            Why::Gone => "这首歌现在不能播放",
            Why::TooLong => "这段太长，只有兼容模式能放",
            Why::Unplayable => "这首歌放不出来",
            Why::NoSound => "兼容模式没有声音，请重试",
            Why::NoWeb => "没有找到 WebView2，兼容模式不能用",
            Why::Silent => "YouTube 没有回应",
        }
    }

    /// It is about this one song only.
    fn is_the_songs(self) -> bool {
        matches!(self, Why::Gone | Why::TooLong | Why::Unplayable)
    }
}

/// What a voice tells of the song it was given.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sound {
    /// Where it is, how long the song is, and whether it goes on.
    At {
        at: f64,
        of: Option<f64>,
        plays: bool,
    },
    /// Something else comes first, which the person may skip by now or not.
    Ad {
        skips: bool,
    },
    /// It was played to the end.
    Over,
    Wrong(Why),
}

/// What makes the music heard. It is told what to do and does it when it can; dropped, it is silent.
pub trait Voice: Send {
    /// Plays this song from here on, and nothing of the one before. What it tells comes with `run`.
    fn start(&mut self, run: u64, track: &Track, from: f64);
    /// The song that comes after it, as far as that is known.
    fn ahead(&mut self, track: Option<&Track>);
    fn pause(&mut self, on: bool);
    fn seek(&mut self, to: f64);
    /// A part of all there is.
    fn volume(&mut self, part: f64, muted: bool);
    /// The person does not want to hear the rest of what comes before the song.
    fn skip(&mut self) {}
}

/// What the other threads tell the one that plays.
pub enum Heard {
    Sound(u64, Sound),
    Do(Act, Arc<Vec<Track>>),
    /// More songs, for the request with this number.
    More(u64, Vec<Track>),
    Picture {
        key: String,
        side: Side,
        ask: u64,
        picture: Option<Vec<u8>>,
    },
    /// The person signed in, or closed the window for it.
    Account(Option<Account>),
    /// There is no window to sign in with.
    NoWindow,
    /// The site does not know the account any more.
    SignedOut,
    /// The site was asked too much, and says no to all for a while.
    Busy,
}

/// How things are, besides what a zone tells.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Standing {
    pub compat: bool,
    pub signed: bool,
    /// The window for it is open.
    pub signing: bool,
    pub trouble: Option<Why>,
    /// Something is played before the song, and it can be skipped.
    pub ad: bool,
    pub skips: bool,
}

type Make = Box<dyn Fn(Sender<Input>) -> Box<dyn Voice> + Send>;

/// What it works with. Others in tests.
pub struct Tools {
    pub fetch: Fetch,
    pub native: Make,
    pub web: Make,
    /// Opens the window to sign in with.
    pub sign_in: Box<dyn Fn(Sender<Input>) + Send>,
    /// The browser is to know nobody any more. False when it still may.
    pub forget: Box<dyn Fn() -> bool + Send>,
    /// How long nothing may be heard of a voice, [`NATIVE`] and [`WEB`].
    pub patience: (Duration, Duration),
    /// The account's file.
    pub file: PathBuf,
}

impl Tools {
    pub fn new(folder: &Path) -> Tools {
        let web = folder.join("web");
        let (own, signs) = (web.clone(), web.clone());
        Tools {
            fetch: Arc::new(|a| net::ask(&a.url, &a.headers, a.body.as_deref())),
            native: Box::new(|back| Box::new(native::Native::new(back))),
            web: Box::new(move |back| Box::new(web::Web::new(own.clone(), back))),
            sign_in: Box::new(move |back| web::sign_in(signs.clone(), back)),
            forget: Box::new(move || web::forget(&web)),
            patience: (NATIVE, WEB),
            file: folder.join("account.bin"),
        }
    }
}

/// Whoever reads it can use YouTube as the person, so it is for this Windows account only.
fn read(file: &Path) -> Option<Account> {
    let open = win::unseal(&std::fs::read(file).ok()?)?;
    let account = Account(serde_json::from_slice(&open).ok()?);
    account.is_somebody().then_some(account)
}

fn write(file: &Path, account: &Account) -> bool {
    let open = serde_json::to_vec(&account.0).unwrap_or_default();
    let sealed = win::seal(&open);
    sealed.is_some_and(|sealed| std::fs::write(file, sealed).is_ok())
}

type Wanted = (String, Side, u64);

pub struct Tube<W> {
    desk: Desk<W>,
    inputs: Receiver<Input>,
    back: Sender<Input>,
    tools: Tools,
    client: Client,
    shelf: Shelf,
    pictures: Sender<Wanted>,
    deck: Deck,
    voice: Option<Box<dyn Voice>>,
    standing: Standing,
    /// The song the voice has, by a number that none before it had. None when it is to be given one first.
    run: Option<u64>,
    runs: u64,
    state: State,
    /// The person wants to hear something.
    wants: bool,
    at: f64,
    of: Option<f64>,
    /// When it was told to go on or to rest, and to go where.
    ordered: Instant,
    sought: Option<(f64, Instant)>,
    heard: Instant,
    /// The voice has come to the song.
    begun: bool,
    /// Songs in a row that could not be played.
    passed: usize,
    /// More songs are on their way: the number of the request, and the song they are to be like.
    more: Option<(u64, String)>,
    /// All was played, and it goes on once there are more.
    dry: bool,
    /// The number of the order for the queue, and what was told.
    queue: Option<(u64, Vec<Queued>)>,
    told: Option<Zone>,
    /// The volume was moved, and is not saved.
    moved: Option<Instant>,
    /// When it was said that the site is asked too much.
    busy: Option<Instant>,
}

enum End {
    Stop,
    Switch,
}

fn painters(client: &Client, back: &Sender<Input>) -> Sender<Wanted> {
    let (say, wanted) = channel::<Wanted>();
    let wanted = Arc::new(Mutex::new(wanted));
    for _ in 0..PAINTERS {
        let (client, back, wanted) = (client.clone(), back.clone(), wanted.clone());
        std::thread::spawn(move || loop {
            // Held only while it waits.
            let next = lock(&wanted).recv();
            let Ok((key, side, ask)) = next else { return };
            let picture = client.picture(&key, side);
            let picture = Heard::Picture {
                key,
                side,
                ask,
                picture,
            };
            if back.send(Input::Tube(picture)).is_err() {
                return;
            }
        });
    }
    say
}

impl<W: Way> Tube<W> {
    /// `back` leads to `inputs`.
    pub fn new(
        desk: Desk<W>,
        tools: Tools,
        back: Sender<Input>,
        inputs: Receiver<Input>,
    ) -> Tube<W> {
        let account = read(&tools.file);
        let client = Client::new(tools.fetch.clone(), account);
        let mut deck = Deck::default();
        deck.set_shuffle(desk.kept.tube.shuffle);
        let now = Instant::now();
        Tube {
            standing: Standing {
                compat: desk.kept.tube.compat,
                signed: client.is_signed_in(),
                ..Standing::default()
            },
            shelf: Shelf::new(client.clone(), back.clone()),
            pictures: painters(&client, &back),
            desk,
            inputs,
            back,
            tools,
            client,
            deck,
            voice: None,
            run: None,
            // What was told to one before this is not for it.
            runs: random() as u64 >> 1,
            state: State::Stopped,
            wants: false,
            at: 0.0,
            of: None,
            ordered: now,
            sought: None,
            heard: now,
            begun: false,
            passed: 0,
            more: None,
            dry: false,
            queue: None,
            told: None,
            moved: None,
            busy: None,
        }
    }

    /// Until it is told to stop; then nothing comes back. All comes back when the music is to come from elsewhere.
    pub fn work(mut self) -> Option<(Desk<W>, Receiver<Input>)> {
        self.stand();
        self.tell();
        let end = loop {
            let ticks = self.waits() || self.moved.is_some();
            let next = match ticks {
                true => self.inputs.recv_timeout(Duration::from_secs(1)),
                false => (self.inputs.recv()).map_err(|_| RecvTimeoutError::Disconnected),
            };
            match next {
                Ok(Input::Order(order)) => {
                    if let Some(end) = self.order(order) {
                        break end;
                    }
                }
                Ok(Input::Call {
                    method,
                    body,
                    answer,
                }) => self.shelf.call(method, body, answer),
                Ok(Input::Tube(heard)) => self.hear(heard),
                // From a server that was left.
                Ok(Input::Heard(..)) | Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break End::Stop,
            }
            self.look_at_the_time();
        };
        self.voice = None;
        if self.moved.is_some() {
            self.desk.save();
        }
        match end {
            End::Stop => {
                self.desk.close();
                None
            }
            End::Switch => Some((self.desk, self.inputs)),
        }
    }

    fn look_at_the_time(&mut self) {
        if self.moved.is_some_and(|at| at.elapsed() > SETTLED) {
            self.moved = None;
            self.desk.save_or_warn();
        }
        let (native, web) = self.tools.patience;
        // Only to begin takes that long.
        let patience = match self.standing.compat || self.state == State::Playing {
            true => web,
            false => native,
        };
        if self.waits() && self.heard.elapsed() > patience {
            self.wrong(Why::Silent);
        }
    }

    /// Something is to be heard of the voice. While it waits for more songs it is not the voice that is silent.
    fn waits(&self) -> bool {
        self.run.is_some() && matches!(self.state, State::Loading | State::Playing)
    }

    fn order(&mut self, order: Order) -> Option<End> {
        match self.desk.does(order)? {
            Order::Stop => return Some(End::Stop),
            Order::Source(source) => {
                if self.desk.kept.source != source {
                    self.desk.kept.source = source;
                    self.desk.save_or_warn();
                    return Some(End::Switch);
                }
            }
            Order::Press { by, .. } if Instant::now() > by => self.desk.way.tell(News::Failed),
            Order::Control { zone, what } | Order::Press { zone, what, .. } if zone == OUTPUT => {
                self.control(what);
            }
            Order::Setting { zone, name, to } if zone == OUTPUT => self.set(name, &to),
            Order::Seek { zone, to } if zone == OUTPUT => self.seek(to.into()),
            Order::PlayFrom { zone, item } if zone == OUTPUT => {
                if self.deck.jump(item) {
                    self.begin(0.0);
                }
            }
            Order::Queue { zone, ask } if zone == OUTPUT => {
                self.queue = Some((ask, Vec::new()));
                self.tell_queue(true);
            }
            Order::Unqueue => self.queue = None,
            Order::Volume { output, to, ask } if output == OUTPUT => {
                self.desk.kept.tube.volume = to.clamp(0.0, 100.0);
                self.loud();
                self.desk.way.tell(News::Volume { ask, done: true });
            }
            Order::Mute { output, on } if output == OUTPUT => {
                self.desk.kept.tube.muted = on;
                self.loud();
            }
            Order::Picture { key, side, ask } => {
                let _ = self.pictures.send((key, side, ask));
            }
            Order::Compat(on) if self.standing.compat != on => {
                self.standing.compat = on;
                self.desk.kept.tube.compat = on;
                self.desk.save_or_warn();
                self.voice = None;
                self.go_on();
            }
            Order::Retry if self.standing.trouble.is_some() => self.go_on(),
            Order::Skip => {
                if let Some(voice) = &mut self.voice {
                    voice.skip();
                }
            }
            Order::SignIn if !self.standing.signing => {
                self.standing.signing = true;
                (self.tools.sign_in)(self.back.clone());
                self.stand();
            }
            Order::SignOut => self.sign_out(),
            // What only a server has, and what was meant for one.
            _ => {}
        }
        None
    }

    fn control(&mut self, what: &str) {
        let plays = matches!(self.state, State::Playing | State::Loading);
        match what {
            "playpause" => self.control(if plays { "pause" } else { "play" }),
            "play" if !plays && self.deck.current().is_some() => {
                if self.run.is_none() {
                    return self.begin(self.at);
                }
                let now = Instant::now();
                (self.wants, self.ordered, self.heard) = (true, now, now);
                self.state = match self.begun {
                    true => State::Playing,
                    false => State::Loading,
                };
                if let Some(voice) = &mut self.voice {
                    voice.pause(false);
                }
            }
            "pause" | "stop" if plays => {
                (self.wants, self.ordered) = (false, Instant::now());
                (self.state, self.dry) = (State::Paused, false);
                if let Some(voice) = &mut self.voice {
                    voice.pause(true);
                }
            }
            "next" if self.deck.next(true) => return self.begin(0.0),
            "previous" if self.at <= ANEW && self.deck.previous() => return self.begin(0.0),
            "previous" => return self.seek(0.0),
            _ => return,
        }
        self.tell();
    }

    fn set(&mut self, name: &str, to: &Value) {
        let on = to.as_bool().unwrap_or_default();
        match name {
            "shuffle" => {
                self.deck.set_shuffle(on);
                self.desk.kept.tube.shuffle = on;
            }
            "loop" => {
                self.deck.again = match to.as_str() {
                    Some("loop") => Again::Loop,
                    Some("loop_one") => Again::LoopOne,
                    _ => Again::Disabled,
                };
            }
            "auto_radio" => self.desk.kept.tube.radio = on,
            _ => return,
        }
        if name != "loop" {
            self.desk.save_or_warn();
        }
        if !self.radio() {
            // What is on its way is not wanted any more, nor waited for.
            self.more = None;
            if std::mem::take(&mut self.dry) {
                self.rest(0.0);
            }
        }
        self.changed();
    }

    fn seek(&mut self, to: f64) {
        if self.deck.current().is_none() {
            return;
        }
        let to = to.clamp(0.0, self.of.unwrap_or(f64::MAX));
        self.at = to;
        if let (Some(voice), Some(_)) = (&mut self.voice, self.run) {
            self.sought = Some((to, Instant::now()));
            voice.seek(to);
        }
        self.tell();
    }

    fn loud(&mut self) {
        let own = self.desk.kept.tube;
        if let Some(voice) = &mut self.voice {
            voice.volume(own.volume / 100.0, own.muted);
        }
        self.moved = Some(Instant::now());
        self.tell();
    }

    /// Plays the song the deck is at.
    fn begin(&mut self, from: f64) {
        let Some(track) = self.deck.current().map(|i| i.track.clone()) else {
            return;
        };
        self.runs += 1;
        self.run = Some(self.runs);
        let now = Instant::now();
        (self.state, self.wants, self.dry) = (State::Loading, true, false);
        self.begun = false;
        (self.at, self.of) = (from, track.length);
        (self.ordered, self.heard, self.sought) = (now, now, None);
        (self.standing.trouble, self.standing.ad) = (None, false);
        self.standing.skips = false;
        let voice = self.voice.get_or_insert_with(|| {
            let make = match self.standing.compat {
                true => &self.tools.web,
                false => &self.tools.native,
            };
            make(self.back.clone())
        });
        let own = self.desk.kept.tube;
        voice.volume(own.volume / 100.0, own.muted);
        voice.start(self.runs, &track, from);
        self.stand();
        self.changed();
    }

    /// The voice is another, or did not do it: the same song from where it was, if it is to be heard.
    fn go_on(&mut self) {
        let wanted = self.wants || self.standing.trouble.is_some();
        self.run = None;
        (self.standing.trouble, self.standing.ad) = (None, false);
        self.standing.skips = false;
        if wanted && !self.dry && self.deck.current().is_some() {
            self.begin(self.at);
        } else {
            self.stand();
        }
    }

    /// Nothing is heard any more, and pressing play begins with this song from here.
    fn rest(&mut self, at: f64) {
        (self.run, self.wants, self.state, self.at) = (None, false, State::Stopped, at);
        (self.standing.ad, self.standing.skips) = (false, false);
    }

    fn wrong(&mut self, why: Why) {
        self.passed += 1;
        if why.is_the_songs() && self.passed <= PASSED {
            let title = self.deck.current().map(|i| i.track.title.clone());
            let (at, wrong) = (self.at, true);
            if self.deck.has_next() && self.deck.left().len() > 1 && self.deck.next(true) {
                let text = format!("已跳过「{}」：{}", title.unwrap_or_default(), why.text());
                self.desk.way.tell(News::Said { text, wrong });
                return self.begin(0.0);
            }
            self.rest(at);
        } else {
            self.rest(self.at);
            // Whatever it hangs at, the next song begins with a new one.
            self.voice = None;
        }
        self.passed = 0;
        self.standing.trouble = Some(why);
        self.stand();
        self.tell();
    }

    fn hear(&mut self, heard: Heard) {
        match heard {
            Heard::Sound(run, sound) if self.run == Some(run) => self.sound(sound),
            Heard::Sound(..) => {}
            Heard::Do(act, tracks) => self.act(act, &tracks),
            Heard::More(ask, tracks) => {
                if self.more.as_ref().is_none_or(|m| m.0 != ask) {
                    return;
                }
                self.more = None;
                let before = self.deck.left().len();
                self.deck.add_new(tracks);
                let came = self.deck.left().len() > before;
                if std::mem::take(&mut self.dry) {
                    if came && self.deck.next(false) {
                        return self.begin(0.0);
                    }
                    self.rest(0.0);
                }
                match came {
                    true => self.changed(),
                    // It is asked for again with the next song, or once this one is over, and not at once.
                    false => self.tell(),
                }
            }
            Heard::Picture {
                key,
                side,
                ask,
                picture,
            } => self.desk.way.tell(News::Picture {
                key,
                side,
                ask,
                picture,
            }),
            Heard::Account(account) => {
                self.standing.signing = false;
                if let Some(account) = account {
                    let kept = write(&self.tools.file, &account);
                    self.client.sign(Some(account));
                    self.standing.signed = true;
                    let text = match kept {
                        true => "已登录 YouTube",
                        false => "已登录 YouTube，但没能保存，下次要重新登录",
                    };
                    let (text, wrong) = (text.into(), !kept);
                    self.desk.way.tell(News::Said { text, wrong });
                }
                self.stand();
            }
            Heard::NoWindow => {
                let text = "打不开登录窗口：没有找到 WebView2".into();
                self.desk.way.tell(News::Said { text, wrong: true });
            }
            Heard::SignedOut => {
                let _ = std::fs::remove_file(&self.tools.file);
                self.client.sign(None);
                self.standing.signed = false;
                let text = "需要重新登录 Google 才能看到你的歌单".into();
                self.desk.way.tell(News::Said { text, wrong: true });
                self.stand();
            }
            Heard::Busy => {
                if self.busy.is_none_or(|at| at.elapsed() > ONCE) {
                    self.busy = Some(Instant::now());
                    let text = "YouTube 暂时不接受这个网络的请求，过几分钟再试".into();
                    self.desk.way.tell(News::Said { text, wrong: true });
                }
            }
        }
    }

    fn sign_out(&mut self) {
        let web = self.standing.compat && self.voice.take().is_some();
        let forgot = (self.tools.forget)();
        // As long as the browser may know the person, the file says so, also after the next start.
        let gone = forgot
            && match std::fs::remove_file(&self.tools.file) {
                Ok(()) => true,
                Err(e) => e.kind() == std::io::ErrorKind::NotFound,
            };
        if gone {
            self.client.sign(None);
            self.standing.signed = false;
        } else {
            // The person stays signed in, and can do it once more.
            let text = "没能删除登录记录，还没有退出，请再试一次".into();
            self.desk.way.tell(News::Said { text, wrong: true });
        }
        match web {
            true => self.go_on(),
            false => self.stand(),
        }
    }

    fn sound(&mut self, sound: Sound) {
        self.heard = Instant::now();
        match sound {
            Sound::At { at, of, plays } => {
                // It is not there yet.
                let late =
                    |(to, when): (f64, Instant)| when.elapsed() < OBEYS && (at - to).abs() > 3.0;
                if self.sought.is_some_and(late) {
                    return;
                }
                self.sought = None;
                if plays != self.wants {
                    if self.ordered.elapsed() < OBEYS {
                        return;
                    }
                    // It rests, or goes on, by itself.
                    self.wants = plays;
                }
                if plays {
                    self.passed = 0;
                }
                self.begun = true;
                (self.at, self.of) = (at, of.or(self.of));
                self.state = if plays { State::Playing } else { State::Paused };
                if self.standing.ad {
                    (self.standing.ad, self.standing.skips) = (false, false);
                    self.stand();
                }
                self.tell();
            }
            Sound::Ad { skips } => {
                let before = (self.standing.ad, self.standing.skips);
                (self.standing.ad, self.standing.skips) = (true, skips);
                if before != (true, skips) {
                    self.stand();
                }
            }
            Sound::Over => {
                if self.deck.next(false) {
                    return self.begin(0.0);
                }
                self.rest(0.0);
                self.fill();
                if self.more.is_some() && self.radio() {
                    (self.dry, self.state) = (true, State::Loading);
                }
                self.tell();
            }
            Sound::Wrong(why) => self.wrong(why),
        }
    }

    fn act(&mut self, act: Act, tracks: &[Track]) {
        let mut tracks = tracks.to_vec();
        let Some(first) = tracks.first().cloned() else {
            return;
        };
        self.passed = 0;
        let empty = self.deck.current().is_none();
        match act {
            Act::Now if tracks.len() == 1 => self.deck.play_one(first),
            Act::Next if !empty => {
                self.deck.add_next(tracks);
                return self.changed();
            }
            Act::Queue if !empty => {
                self.deck.add_last(tracks);
                return self.changed();
            }
            Act::Now | Act::Next | Act::Queue => self.deck.play_all(tracks, false),
            Act::Shuffle => {
                self.deck.play_all(tracks, true);
                self.desk.kept.tube.shuffle = true;
                self.desk.save_or_warn();
            }
            Act::Radio => {
                tracks.truncate(1);
                self.deck.play_all(tracks, false);
                self.desk.kept.tube.radio = true;
                self.desk.save_or_warn();
            }
        }
        self.more = None;
        self.begin(0.0);
    }

    /// Whether it goes on with other music once all is played.
    fn radio(&self) -> bool {
        self.desk.kept.tube.radio && self.deck.again == Again::Disabled
    }

    /// Asks for more songs when there are few.
    fn fill(&mut self) {
        let left = self.deck.left();
        let Some(last) = left.last().map(|i| i.track.id.clone()) else {
            return;
        };
        if left.len() > FEW || !self.radio() || self.more.as_ref().is_some_and(|m| m.1 == last) {
            return;
        }
        self.runs += 1;
        let ask = self.runs;
        self.more = Some((ask, last.clone()));
        let (client, back) = (self.client.clone(), self.back.clone());
        std::thread::spawn(move || {
            let more = match client.similar(&last) {
                // Without the account it is told as well.
                Err(Wrong::SignedOut) => {
                    let _ = back.send(Input::Tube(Heard::SignedOut));
                    vec![]
                }
                Err(Wrong::Busy) => {
                    let _ = back.send(Input::Tube(Heard::Busy));
                    vec![]
                }
                more => more.unwrap_or_default(),
            };
            let _ = back.send(Input::Tube(Heard::More(ask, more)));
        });
    }

    /// The deck is another.
    fn changed(&mut self) {
        self.fill();
        let ahead = self.deck.ahead();
        if let Some(voice) = &mut self.voice {
            voice.ahead(ahead);
        }
        self.tell();
        self.tell_queue(false);
    }

    fn stand(&mut self) {
        self.desk.way.tell(News::Tube(self.standing));
    }

    fn tell(&mut self) {
        let zone = self.zone();
        if self.told.as_ref() != Some(&zone) {
            self.told = Some(zone.clone());
            self.desk.way.tell(News::Zones(Zones { all: vec![zone] }));
        }
    }

    fn zone(&self) -> Zone {
        let own = self.desk.kept.tube;
        let current = self.deck.current();
        // A server tells whole seconds too.
        let at = self.at.floor();
        let left = self.deck.left();
        let after: f64 = left.iter().skip(1).filter_map(|i| i.track.length).sum();
        let plays = matches!(self.state, State::Playing | State::Loading);
        let volume = Volume {
            kind: Some("number".into()),
            min: Some(0.0),
            max: Some(100.0),
            value: Some(own.volume),
            step: Some(1.0),
            muted: Some(own.muted),
            ..Volume::default()
        };
        Zone {
            id: OUTPUT.into(),
            name: "这台电脑".into(),
            state: self.state,
            outputs: vec![Output {
                id: OUTPUT.into(),
                name: "这台电脑".into(),
                volume: Some(volume),
                fitting: vec![],
                sources: vec![],
            }],
            previous: current.is_some(),
            next: self.deck.has_next(),
            pause: plays,
            play: !plays && current.is_some(),
            seek: current.is_some() && self.of.is_some(),
            queue: Some(left.len() as u64),
            left: self.of.map(|of| (of - at).max(0.0) + after),
            playing: current.map(|i| Playing {
                lines: lines(&i.track),
                length: self.of,
                position: Some(at),
                image: i.track.image.clone(),
            }),
            settings: Some(Settings {
                shuffle: self.deck.shuffles(),
                again: self.deck.again,
                radio: own.radio,
            }),
        }
    }

    /// The queue, if it is wanted, and is another than the one that was told or has to be told in any case.
    fn tell_queue(&mut self, anew: bool) {
        let Some((ask, told)) = &mut self.queue else {
            return;
        };
        let items = self.deck.left().iter().take(queue::MOST).enumerate();
        let items: Vec<Queued> = items
            .map(|(n, item)| Queued {
                id: item.id,
                length: item.track.length,
                image: item.track.image.clone(),
                lines: lines(&item.track),
                first: n == 0,
            })
            .collect();
        if anew || *told != items {
            told.clone_from(&items);
            let (ask, items) = (*ask, Some(items));
            self.desk.way.tell(News::Queue { ask, items });
        }
    }
}

fn lines(track: &Track) -> Lines {
    let line = |text: &String| Some(text.clone());
    Lines {
        line1: line(&track.title),
        line2: line(&track.artist),
        line3: line(&track.album),
    }
    .cleaned()
}

#[cfg(test)]
mod tests;
