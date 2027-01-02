//! YouTube as a source. It is spoken with as with a Roon Server: the same orders come in, and the same news of one zone, its
//! queue and its covers go out, so that the window, the strip and the hotkeys need not know the difference. What is played
//! is kept here ([`deck`]), found on the site ([`api`], [`shelf`]), and heard through one of two voices: Windows' own player
//! ([`native`]), or the site's own page in a browser that is not seen ([`web`]). A third one is a TV that the person
//! linked ([`tv`]). What has a film shows it in the place of the cover ([`crate::stage`]), and where the person wants to see
//! one, a song is played as in its film.

mod aired;
pub mod api;
pub mod deck;
mod guess;
mod kit;
#[allow(unsafe_code)]
pub(crate) mod media;
#[allow(unsafe_code)]
mod native;
mod quick;
pub mod shelf;
pub(crate) mod tape;
mod taste;
pub mod tv;
#[allow(unsafe_code)]
mod web;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use lang::{tr, trf, Text};
use serde_json::Value;

use crate::air::Far;
use crate::browse::Act;
use crate::finder::Told;
use crate::link::{Desk, Input, News, Order, Side, Target, Way};
use crate::phrase::Phrase;
use crate::queue::{self, Queued};
use crate::stage::Nest;
use crate::zones::{Again, Lines, Output, Playing, Settings, State, Volume, Zone, Zones};
use crate::{claude, lock, net, random, win};
use api::{Account, Client, Fetch, Renew, Unrenewed, Wrong};
pub use api::{Added, Own, Plan, Who};
use deck::{Deck, Track};
pub use guess::Unpicked;
use guess::{Asker, Guess};
use shelf::Shelf;
use tv::{Screen, Site, Unlinked};
pub use web::{close_page, move_page, next_page};

/// The one output there is, and its zone, wherever it is heard.
pub const OUTPUT: &str = "youtube";
/// What it is called while that is here.
pub const HERE: Text = Text::new("这台电脑", "This PC");
/// Threads that fetch covers.
/// So many of the lists that took a song last are known.
const LAST_LISTS: usize = 8;
const PAINTERS: usize = 4;
/// Pressed later than this, the button for the one before starts the song anew.
const ANEW: f64 = 5.0;
/// With fewer songs to come than this, more like them are asked for.
const FEW: usize = 3;
/// So many songs in a row that cannot be played are passed over. After that it is not the songs.
const PASSED: usize = 3;
/// What the voice tells for this long after an order may be from before it.
const OBEYS: Duration = Duration::from_secs(2);
/// How loud it is made on this computer for a volume of a hundred, as a part of all there is. As the ear has it and not as the
/// numbers go: a tenth of those is still a quarter as loud, so that all that is of use would be at the very left of the bar.
fn as_heard(volume: f64) -> f64 {
    (volume / 100.0).clamp(0.0, 1.0).powi(3)
}

/// The volume is moved in many small steps, and only the last is worth a file.
const SETTLED: Duration = Duration::from_secs(2);
/// Without a word from the voice for so long, there comes none. yt-dlp first waits as long as YouTube wants it to.
const NATIVE: Duration = Duration::from_secs(180);
const WEB: Duration = Duration::from_secs(45);
/// One search is refused for each kind there is, and that is said once.
const ONCE: Duration = Duration::from_secs(10);
/// Heard for so long, or for half of it, a song says something of the person. Left sooner than that by its own button, it says
/// the opposite.
const LISTENED: f64 = 240.0;
const LEFT: f64 = 30.0;
/// The voice tells where it is more often than this. A longer way is one that was jumped.
const TICK: f64 = 5.0;
/// What the person heard, in the plug-in's folder.
const TASTE: &str = "taste.bin";
/// So many lines are kept of what became of the account.
const LINES: usize = 20;
/// What could not be asked is asked again after this.
const LATER: Duration = Duration::from_secs(60);

/// Why nothing is to be heard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// No yt-dlp, and none to be had.
    NoProgram,
    /// YouTube does not want to be asked this way.
    /// The program says something nobody here knows, or nothing.
    Refused,
    /// YouTube has had enough of this computer for a while.
    Limited,
    /// There is no getting to YouTube.
    Offline,
    /// Not this song, which others may be: a private one, one for other countries or for those who signed in.
    Gone,
    TooLong,
    Unplayable,
    /// No WebView2.
    NoWeb,
    /// It plays, and cannot be made as loud as it is to be.
    NoSound,
    /// The TV is off, or shows something else than YouTube.
    NoScreen,
    /// The TV was linked, and does not know of it any more.
    Unlinked,
    Silent,
}

impl Why {
    pub fn text(self) -> &'static str {
        match self {
            Why::NoProgram => tr!(
                "没能下载播放组件，请检查网络",
                "Couldn’t download the playback components. Check your network connection"
            ),
            Why::Refused => tr!(
                "这次没能取到这首歌，请重试",
                "Couldn’t get this song. Try again"
            ),
            Why::Limited => tr!(
                "YouTube 暂时限制了访问，请过一会儿再试",
                "YouTube is limiting requests for now. Try again later"
            ),
            Why::Offline => tr!(
                "连不上 YouTube，请检查网络",
                "Couldn’t connect to YouTube. Check your network connection"
            ),
            Why::Gone => tr!("这首歌现在不能播放", "This song can’t be played right now"),
            Why::TooLong => tr!(
                "这段太长，只有兼容模式能放",
                "This one is too long. Only compatibility mode can play it"
            ),
            Why::Unplayable => tr!("这首歌放不出来", "This song can’t be played"),
            Why::NoSound => tr!(
                "兼容模式没有声音，请重试",
                "There’s no sound in compatibility mode. Try again"
            ),
            Why::NoScreen => tr!(
                "电视没有回应，请打开电视上的 YouTube",
                "The TV didn’t respond. Open YouTube on the TV"
            ),
            Why::Unlinked => tr!(
                "电视不认得这台电脑了，请重新连接电视",
                "The TV no longer recognizes this PC. Connect the TV again"
            ),
            Why::NoWeb => tr!(
                "没有找到 WebView2，兼容模式不能用",
                "WebView2 wasn’t found, so compatibility mode can’t be used"
            ),
            Why::Silent => tr!("YouTube 没有回应", "YouTube didn’t respond"),
        }
    }

    /// It is about this one song only.
    fn is_the_songs(self) -> bool {
        matches!(self, Why::Gone | Why::TooLong | Why::Unplayable)
    }

    /// It may well be over a moment later. YouTube is not asked again at once when it has had enough.
    fn passes(self) -> bool {
        matches!(self, Why::Refused | Why::Offline)
    }
}

/// What comes before a song.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ad {
    /// The person may skip it by now.
    pub skips: bool,
    /// Or may in so many seconds. None for one that cannot be skipped, or where that is not known.
    pub waits: Option<u32>,
    /// So many seconds of it are left, where that is known.
    pub left: Option<u32>,
    /// Which one of how many, where there are more.
    pub nth: Option<(u32, u32)>,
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
    /// Something else comes first.
    Ad(Ad),
    /// There is a film to be seen, or none any more.
    Film(bool),
    /// How loud it is, where that is not decided here.
    Volume {
        part: f64,
        muted: bool,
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
    /// The person may want to hear this one at any moment. It is only made ready.
    fn soon(&mut self, _: &Track) {}
    fn pause(&mut self, on: bool);
    fn seek(&mut self, to: f64);
    /// A part of all there is.
    fn volume(&mut self, part: f64, muted: bool);
    /// Whether a film would be seen. It need not be drawn for nobody.
    fn watch(&mut self, _: bool) {}
    /// The person does not want to hear the rest of what comes before the song.
    fn skip(&mut self) {}
    /// It is heard on this TV from here on, or on this computer.
    fn air(&mut self, _: Option<Arc<Far>>) {}
}

/// What the other threads tell the one that plays.
pub enum Heard {
    Sound(u64, Sound),
    Do(Act, Arc<Vec<Track>>),
    /// The person looks at this song, or is about to do something with it.
    Soon(Track),
    /// More songs, for the request with this number.
    More(u64, Vec<Track>),
    Picture {
        key: String,
        side: Side,
        ask: u64,
        picture: Option<Vec<u8>>,
    },
    /// The film to the song with this id, or that there is none, or that it could not be asked.
    Film(String, Result<Option<Track>, Wrong>),
    /// So much of the programs that fetch songs is here, of a hundred. None once they are.
    Fetches(Option<u8>),
    /// What became of a TV's code, for the request with this number.
    Linked(u64, Result<Screen, Unlinked>),
    /// The lists that a song can go to, for the request with this number.
    Lists(u64, Result<Vec<Own>, Wrong>),
    /// What became of the song that was to go into a list: whose, by the number they are counted with, for the request with
    /// this number, and which list that was.
    Saved(u64, u64, Target, Result<Added, Wrong>),
    /// What became of the list that Claude was to make, for the request with this number.
    Picked(u64, Result<u64, Unpicked>),
    /// The person signed in, or closed the window for it.
    Account(Option<Account>),
    /// Whose page it is that asks them.
    Asks(String),
    /// For the person with this number.
    Who(u64, Who),
    /// There is no window to sign in with.
    NoWindow,
    /// The site did not know the account any more, and what the browser had for it.
    Renewed(Result<(), Unrenewed>),
    /// What the browser has for the account by now, while it plays.
    Cookies(Account),
    /// The site does not know the account any more, and there is no better one.
    SignedOut,
    /// The site was asked too much, and says no to all for a while.
    Busy,
}

/// How far it is with a TV's code.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Linking {
    #[default]
    No,
    Asks,
    Wrong(Unlinked),
    Linked,
}

/// A song that is to go into one of the person's lists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Saving {
    /// Another number for each time it is asked.
    pub ask: u64,
    pub title: Phrase,
    pub lists: Lists,
    pub went: Went,
}

/// Where that song is on its way, with the name of the list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Went {
    /// None was chosen.
    #[default]
    No,
    Goes(String),
    In(String, Added),
    /// It could not be put there, which is said.
    Not,
}

/// What is said of a song that is in the list `name` now.
pub fn went_in(name: &str, added: Added) -> Told {
    let text = Phrase::new(|| match added {
        Added::Yes => trf!("已加到歌单「{name}」", "Added to “{name}”"),
        Added::There => trf!(
            "歌单「{name}」里已经有这首歌了",
            "This song is already in “{name}”"
        ),
    });
    Told { text, wrong: false }
}

/// Those there are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lists {
    Asked,
    Failed,
    There(Arc<Vec<Own>>),
}

/// How far it is with the songs that Claude is to choose.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Picks {
    /// There is no Claude Code on this computer.
    #[default]
    Off,
    /// It can be asked.
    Ready,
    Waits,
    Not(Unpicked),
    /// They are the list with this number.
    There(u64),
}

/// How things are, besides what a zone tells.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Standing {
    pub compat: bool,
    pub signed: bool,
    /// The window for it is open.
    pub signing: bool,
    /// And has a page of this host.
    pub asks: String,
    /// The last page in the panel that was asked for ([`Nest::ask`]), as far as this knows.
    pub page: u64,
    /// Once it is known.
    pub who: Option<Who>,
    pub trouble: Option<Why>,
    /// This is played before the song.
    pub ad: Option<Ad>,
    /// So much of what fetches songs is here, of a hundred, while it is not all.
    pub fetches: Option<u8>,
    /// Songs are played as in their films, where they have one, and one is looked for just now.
    pub films: bool,
    pub looks: bool,
    /// What plays is a film by itself.
    pub is_film: bool,
    /// The person gave it a heart.
    pub loved: bool,
    /// One is to be seen.
    pub film: bool,
    /// The TVs that were linked, by number and name, and the one it is heard on, if not here.
    pub tvs: Vec<(u64, String)>,
    pub tv: Option<u64>,
    /// It is heard on the TV that shows what plays ([`crate::cast`]).
    pub airs: bool,
    pub linking: Linking,
    /// The song that was last asked about.
    pub saving: Option<Box<Saving>>,
    /// Counts what went into the person's lists: they are others than before.
    pub saved: u64,
    /// Counts how often what they heard was forgotten: what was offered is of no use then.
    pub forgot: u64,
    pub picks: Picks,
}

type Make = Box<dyn Fn(Sender<Input>) -> Box<dyn Voice> + Send>;
type MakeOn = Box<dyn Fn(&Screen, Sender<Input>) -> Box<dyn Voice> + Send>;
type Link = Arc<dyn Fn(&str) -> Result<Screen, Unlinked> + Send + Sync>;

/// What it works with. Others in tests.
pub struct Tools {
    pub fetch: Fetch,
    pub native: Make,
    pub web: Make,
    pub tv: MakeOn,
    /// The TV with this code.
    pub link: Link,
    /// Opens the window to sign in with, in another one or by itself.
    pub sign_in: Box<dyn Fn(Option<Nest>, Sender<Input>) + Send>,
    /// The browser is to know nobody any more. False when it still may.
    pub forget: Box<dyn Fn() -> bool + Send>,
    /// Asks the browser for what it knows of the person by now.
    pub renew: Renew,
    /// How long nothing may be heard of a voice, [`NATIVE`] and [`WEB`].
    pub patience: (Duration, Duration),
    /// The account's file, and that of the TVs.
    pub file: PathBuf,
    pub tvs: PathBuf,
    /// What became of the account, for whoever looks into it. Nothing of the account is in it.
    pub notes: PathBuf,
    /// What the person heard here.
    pub taste: PathBuf,
    /// The person's own Claude, if there is one.
    pub claude: Option<Asker>,
}

impl Tools {
    pub fn new(folder: &Path) -> Tools {
        let web = folder.join("web");
        let (own, signs, renews) = (web.clone(), web.clone(), web.clone());
        let kit = Arc::new(kit::Kit::new(folder.join("tools")));
        let line = Arc::new(net::Line::default());
        let quick = Arc::new(quick::Quick::new(
            line.clone(),
            Some(folder.join("visitor.txt")),
        ));
        let fetch: Fetch = Arc::new(move |a| match a.once {
            // A line that is kept asks again when it was cut off meanwhile.
            true => net::ask(&a.url, &a.headers, a.body.as_deref()),
            false => line.ask(&a.url, &a.headers, a.body.as_deref()),
        });
        // What a TV is told is to be done once.
        let site = Site::new(Arc::new(|a| {
            net::ask(&a.url, &a.headers, a.body.as_deref())
        }));
        let links = site.clone();
        let own_folder = folder.to_path_buf();
        let claude = claude::program().map(|program| -> Asker {
            Arc::new(move |manner, text| claude::say(&program, &own_folder, manner, text))
        });
        Tools {
            fetch,
            native: Box::new(move |back| {
                Box::new(native::Native::new(kit.clone(), quick.clone(), back))
            }),
            web: Box::new(move |back| Box::new(web::Web::new(own.clone(), back))),
            tv: Box::new(move |screen, back| Box::new(tv::Tv::new(site.clone(), screen, back))),
            link: Arc::new(move |code| tv::link(&links, code)),
            sign_in: Box::new(move |nest, back| web::sign_in(signs.clone(), nest, back)),
            forget: Box::new(move || web::forget(&web)),
            renew: Arc::new(move || web::renew(&renews)),
            patience: (NATIVE, WEB),
            file: folder.join("account.bin"),
            tvs: folder.join("tvs.bin"),
            notes: folder.join("sign-in.txt"),
            taste: folder.join(TASTE),
            claude,
        }
    }
}

/// Nothing of what the person heard is known any more, while there is no player. False when it still may be.
pub fn forget(folder: &Path) -> bool {
    guess::forget(&folder.join(TASTE))
}

/// What a player that is gone does each time an answer comes to it after that: it writes all it knows.
#[cfg(test)]
pub fn late(folder: &Path) -> impl Fn() {
    let guess = guess::Guess::new(folder.join(TASTE));
    move || guess.heard(&Track::default())
}

/// Whoever reads it can use YouTube as the person, so it is for this Windows account only.
fn read(file: &Path) -> Option<Account> {
    let open = win::unseal(&std::fs::read(file).ok()?)?;
    let account = Account(serde_json::from_slice(&open).ok()?);
    account.is_somebody().then_some(account)
}

fn write(file: &Path, account: &Account) -> bool {
    let open = serde_json::to_vec(&account.0).unwrap_or_default();
    let new = file.with_extension("new");
    let written = win::seal(&open).is_some_and(|sealed| {
        std::fs::write(&new, sealed).is_ok() && std::fs::rename(&new, file).is_ok()
    });
    if !written {
        // The one from before stays.
        let _ = std::fs::remove_file(&new);
    }
    written
}

/// False when it may still be there.
fn remove(file: &Path) -> bool {
    // Of the second one there is something only when a write was cut off.
    let gone = [file, &file.with_extension("new")].map(|file| match std::fs::remove_file(file) {
        Ok(()) => true,
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    });
    gone == [true, true]
}

/// Adds a line with the time, and lets go of the oldest.
fn note(file: &Path, words: &str) {
    let now = api::seconds();
    let ((year, month, day), minutes) = (api::date(now), now / 60 % 1440);
    let (hour, minute) = (minutes / 60, minutes % 60);
    let line = format!("{year}-{month:02}-{day:02} {hour:02}:{minute:02} UTC  {words}");
    let before = std::fs::read_to_string(file).unwrap_or_default();
    let mut lines: Vec<&str> = before.lines().collect();
    lines.push(&line);
    let last = &lines[lines.len().saturating_sub(LINES)..];
    let _ = std::fs::write(
        file,
        last.join(
            "
",
        ) + "
",
    );
}

/// Whoever reads it can play something on these TVs.
fn read_tvs(file: &Path) -> Vec<Screen> {
    let open = std::fs::read(file).ok().and_then(|all| win::unseal(&all));
    let all = open.and_then(|open| serde_json::from_slice(&open).ok());
    tv::kept(all.unwrap_or_default())
}

fn write_tvs(file: &Path, all: &[Screen]) -> bool {
    let sealed = win::seal(&serde_json::to_vec(all).unwrap_or_default());
    sealed.is_some_and(|sealed| std::fs::write(file, sealed).is_ok())
}

/// How much of a song was heard, however often it was begun.
#[derive(Default)]
struct Ear {
    /// The one of the deck.
    item: u64,
    heard: f64,
    at: Option<f64>,
    /// That it was heard is told.
    told: bool,
}

impl Ear {
    fn at(&mut self, at: f64) {
        let gone = self.at.replace(at).map_or(0.0, |before| at - before);
        if (0.0..TICK).contains(&gone) {
            self.heard += gone;
        }
    }

    /// Of a song this long. That it is enough is told once.
    fn has_enough(&mut self, of: Option<f64>) -> bool {
        let enough = self.heard >= of.map_or(LISTENED, |of| (of / 2.0).min(LISTENED));
        enough && !std::mem::replace(&mut self.told, true)
    }
}

type Wanted = (String, Side, u64);

pub struct Tube<W> {
    desk: Desk<W>,
    inputs: Receiver<Input>,
    back: Sender<Input>,
    tools: Tools,
    client: Client,
    shelf: Shelf,
    guess: Arc<Guess>,
    ear: Ear,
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
    /// The films to songs, by the songs' ids, and those that are looked for.
    films: HashMap<String, Option<Track>>,
    looked: HashSet<String>,
    /// Those that could not be asked for, and when.
    unasked: HashMap<String, Instant>,
    /// Counts who signs in and out: what comes late is of somebody else.
    persons: u64,
    /// The page to sign in with that comes after the one there is.
    next_page: Option<Nest>,
    /// The song begins once it is known whether it has one.
    awaits: bool,
    /// It is played as in its film, and is a song by itself.
    as_film: bool,
    /// There is somebody to see it.
    watched: bool,
    /// Songs in a row that could not be played.
    passed: usize,
    /// The song that the person looks at.
    soon: Option<Track>,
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
    tvs: Vec<Screen>,
    /// How loud the TV is, and whether muted, as far as it told, and when it was asked to be another, with what it told since.
    loud: Option<(f64, bool)>,
    louder: Option<(Instant, Option<(f64, bool)>)>,
    /// Counts the codes that were asked for.
    links: u64,
    /// The song that is to go into a list, by the number it was asked about with.
    saves: Option<(u64, Track)>,
    asks: u64,
    /// Counts what Claude was asked.
    picks: u64,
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
        if account.is_none() && tools.file.exists() {
            // One language: a line of the log.
            note(&tools.notes, "这个 Windows 账户读不出保存的登录记录");
        }

        let client = Client::new(tools.fetch.clone(), account);
        let client = client.renewing(tools.renew.clone(), back.clone());
        let mut deck = Deck::default();
        deck.set_shuffle(desk.kept.tube.shuffle);
        let now = Instant::now();
        let tvs = read_tvs(&tools.tvs);
        let guess = Arc::new(Guess::new(tools.taste.clone()));
        Tube {
            standing: Standing {
                tvs: names(&tvs),
                compat: desk.kept.tube.compat,
                films: desk.kept.tube.film,
                signed: client.is_signed_in(),
                picks: match tools.claude {
                    Some(_) => Picks::Ready,
                    None => Picks::Off,
                },
                ..Standing::default()
            },
            shelf: Shelf::new(client.clone(), guess.clone(), back.clone()),
            guess,
            ear: Ear::default(),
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
            films: HashMap::new(),
            looked: HashSet::new(),
            unasked: HashMap::new(),
            persons: 0,
            next_page: None,
            awaits: false,
            as_film: false,
            watched: false,
            passed: 0,
            soon: None,
            more: None,
            dry: false,
            queue: None,
            told: None,
            moved: None,
            busy: None,
            tvs,
            loud: None,
            louder: None,
            links: 0,
            saves: None,
            asks: 0,
            picks: 0,
        }
    }

    /// Until it is told to stop; then nothing comes back. All comes back when the music is to come from elsewhere.
    pub fn work(mut self) -> Option<(Desk<W>, Receiver<Input>)> {
        self.stand();
        self.tell();
        self.ask_who();
        // It is asked for anew.
        self.desk.far.place(false);
        let end = loop {
            let ticks = self.waits() || self.moved.is_some() || self.louder.is_some();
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
                    opening,
                }) => self.shelf.call(method, body, answer, opening),
                Ok(Input::Tube(heard)) => self.hear(heard),
                Ok(Input::Save(_done)) => match self.moved.take() {
                    Some(_) => self.desk.save_or_warn(),
                    None => self.desk.close(),
                },
                // From a server or external source that was left.
                Ok(Input::Heard(..) | Input::Here(..) | Input::Ext(_))
                | Err(RecvTimeoutError::Timeout) => {}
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
        // How loud it became there, which may be another than was asked for.
        let louder = self.louder.take_if(|(at, _)| at.elapsed() > OBEYS);
        if let Some(told) = louder.and_then(|(_, last)| last) {
            self.loud = Some(told);
            self.tell();
        }
        let (native, web) = self.tools.patience;
        // Only to begin takes that long.
        let soon = self.standing.compat || self.standing.tv.is_some();
        let patience = match soon || self.state == State::Playing {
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
            Order::ExtSource(id) => {
                self.desk.kept.source = crate::kept::Source::External;
                self.desk.kept.ext.id = Some(id);
                self.desk.save_or_warn();
                return Some(End::Switch);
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
                self.loud(Some(to.clamp(0.0, 100.0)), None);
                self.desk.way.tell(News::Volume { ask, done: true });
            }
            Order::Mute { output, on } if output == OUTPUT => {
                self.loud(None, Some(on));
            }
            Order::Picture { key, side, ask } => {
                let _ = self.pictures.send((key, side, ask));
            }
            Order::Compat(on) => {
                // It may be so for now only, and is to stay.
                if self.desk.kept.tube.compat != on {
                    self.desk.kept.tube.compat = on;
                    self.desk.save_or_warn();
                }
                if self.standing.compat != on {
                    self.play_by(on);
                }
            }
            Order::CompatOnce if !self.standing.compat => self.play_by(true),
            // The player was opened. What plays goes on as it is, and is asked about again the next time.
            Order::Now
                if self.standing.compat != self.desk.kept.tube.compat
                    && !matches!(self.state, State::Playing | State::Loading) =>
            {
                // It was of the way that is left, and nobody pressed play. A TV's is still that one's.
                if self.standing.tv.is_none() {
                    self.standing.trouble = None;
                }
                self.play_by(self.desk.kept.tube.compat);
            }
            Order::Place(tv) => self.move_to(tv),
            Order::Air { on, hush } => self.air(on, hush),
            Order::Link(code) => self.link(code),
            Order::Unlink(tv) => self.unlink(tv),
            Order::Watch(on) => {
                self.watched = on;
                if let Some(voice) = &mut self.voice {
                    voice.watch(on);
                }
            }
            Order::Film(on) if self.standing.films != on => self.film(on),
            Order::Retry if self.standing.trouble.is_some() => self.go_on(),
            Order::Skip => {
                if let Some(voice) = &mut self.voice {
                    voice.skip();
                }
            }
            Order::SignIn(nest) => self.sign_in(nest),
            // Pressed twice it is done once: it takes a while, and nothing else is done meanwhile.
            Order::SignOut if self.standing.signed => self.sign_out(),
            Order::Love(on) => {
                if let Some(item) = self.deck.current() {
                    self.guess.love(&item.track, on);
                }
                self.look_at_heart();
            }
            Order::Forget => self.forget(),
            Order::Save => {
                if let Some(track) = self.deck.current().map(|i| i.track.clone()) {
                    self.save(track);
                }
            }
            Order::SaveIn { ask, list } => self.save_in(ask, list),
            Order::Pick => self.pick(),
            Order::Language => {
                self.tell();
                self.tell_queue(false);
                self.stand();
            }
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
                // It still has the song before while this one waits for its film.
                if let Some(voice) = self.voice.as_mut().filter(|_| !self.awaits) {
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
            "next" if self.deck.has_next() => {
                self.is_left();
                self.deck.next(true);
                return self.begin(0.0);
            }
            "previous" if self.at <= ANEW && self.deck.previous() => return self.begin(0.0),
            "previous" => return self.seek(0.0),
            _ => return,
        }
        self.tell();
    }

    /// The person does not want to hear the rest of it.
    fn is_left(&mut self) {
        let heard = self.begun && !self.ear.told && self.ear.heard < LEFT;
        if let Some(item) = self.deck.current().filter(|_| heard) {
            self.guess.skipped(&item.track);
        }
    }

    /// What the person heard here is not to be known any more.
    fn forget(&mut self) {
        let (text, wrong) = match self.guess.forget() {
            true => (
                Text::new(
                    "已清空听歌记录，从头开始猜",
                    "Listening history cleared. Recommendations start over",
                )
                .into(),
                false,
            ),
            false => (
                Text::new(
                    "没能删除听歌记录，请再试一次",
                    "Couldn’t delete the listening history. Try again",
                )
                .into(),
                true,
            ),
        };
        self.desk.way.tell(News::Said { text, wrong });
        self.unpick();
        self.standing.forgot += 1;
        self.stand();
        self.look_at_heart();
    }

    /// Asks which lists this song can go to.
    fn save(&mut self, track: Track) {
        if !self.standing.signed {
            let text = Text::new(
                "先登录 Google，才能加进你的歌单",
                "Sign in to Google first to add songs to your playlists",
            )
            .into();
            self.desk.way.tell(News::Said { text, wrong: true });
            return;
        }
        self.asks += 1;
        self.standing.saving = Some(Box::new(Saving {
            ask: self.asks,
            title: Phrase::new(|| track.title()),
            lists: Lists::Asked,
            went: Went::No,
        }));
        let (client, back, ask) = (self.client.clone(), self.back.clone(), self.asks);
        let id = track.id.clone();
        self.saves = Some((ask, track));
        std::thread::spawn(move || {
            let _ = back.send(Input::Tube(Heard::Lists(ask, client.own_lists(&id))));
        });
        self.stand();
    }

    /// The song that was asked about goes there. Done once: whoever wants it in another list too asks again.
    fn save_in(&mut self, ask: u64, list: Target) {
        let Some((_, track)) = self.saves.take_if(|s| s.0 == ask) else {
            return;
        };
        self.goes(ask, Went::Goes(list.name().into()));
        let person = self.persons;
        let (client, back) = (self.client.clone(), self.back.clone());
        std::thread::spawn(move || {
            let how = match &list {
                Target::List(id, _) => client.add(id, &track.id),
                Target::New(name) => client.create(name, &track.id).map(|()| Added::Yes),
            };
            let _ = back.send(Input::Tube(Heard::Saved(person, ask, list, how)));
        });
    }

    /// So far is the song that was asked about with this number, if none was since.
    fn goes(&mut self, ask: u64, went: Went) {
        let saving = self.standing.saving.as_mut();
        if let Some(saving) = saving.filter(|s| s.ask == ask) {
            saving.went = went;
            self.stand();
        }
    }

    /// The song that was asked about with this number is in the list with this id now.
    fn has(&mut self, ask: u64, id: &str) {
        let saving = self.standing.saving.as_mut().filter(|s| s.ask == ask);
        if let Some(Lists::There(lists)) = saving.map(|s| &mut s.lists) {
            let lists = Arc::make_mut(lists);
            lists
                .iter_mut()
                .filter(|l| l.id == id)
                .for_each(|l| l.has = true);
        }
    }

    /// The list that took a song last is the first one to be offered the next time.
    fn took(&mut self, list: &Target) {
        if let Target::List(id, _) = list {
            let lists = &mut self.desk.kept.lists;
            lists.retain(|l| l != id);
            lists.insert(0, id.clone());
            lists.truncate(LAST_LISTS);
            self.desk.save_or_warn();
        }
    }

    /// Somebody else is signed in, or nobody.
    fn other_person(&mut self) {
        self.guess.other_person();
        self.persons += 1;
        (self.saves, self.standing.saving) = (None, None);
        if !std::mem::take(&mut self.desk.kept.lists).is_empty() {
            self.desk.save_or_warn();
        }
        self.unpick();
    }

    /// Has Claude choose songs from what may be liked.
    fn pick(&mut self) {
        let Some(asker) = self.tools.claude.clone() else {
            return;
        };
        if self.standing.picks == Picks::Waits {
            return;
        }
        self.picks += 1;
        self.standing.picks = Picks::Waits;
        let (guess, client) = (self.guess.clone(), self.client.clone());
        let (back, ask) = (self.back.clone(), self.picks);
        std::thread::spawn(move || {
            let picked = guess.pick(&client, &asker);
            let _ = back.send(Input::Tube(Heard::Picked(ask, picked)));
        });
        self.stand();
    }

    /// What it chose was for somebody else, or for what is not known any more.
    fn unpick(&mut self) {
        self.picks += 1;
        if self.standing.picks != Picks::Off {
            self.standing.picks = Picks::Ready;
        }
    }

    /// Whether what plays has one, which may have changed.
    fn look_at_heart(&mut self) {
        let current = self.deck.current();
        let loved = current.is_some_and(|i| self.guess.is_loved(&i.track));
        if std::mem::replace(&mut self.standing.loved, loved) != loved {
            self.stand();
        }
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
        if let (Some(voice), Some(_), false) = (&mut self.voice, self.run, self.awaits) {
            self.sought = Some((to, Instant::now()));
            voice.seek(to);
        }
        self.tell();
    }

    /// So loud, and muted or not, where that is to be another.
    fn loud(&mut self, to: Option<f64>, muted: Option<bool>) {
        if self.is_elsewhere() {
            // What it is here is not for the TV, nor the other way round.
            if let (Some(voice), Some(own)) = (&mut self.voice, &mut self.loud) {
                *own = (to.unwrap_or(own.0), muted.unwrap_or(own.1));
                voice.volume(own.0 / 100.0, own.1);
                self.louder = Some((Instant::now(), None));
            }
            return self.tell();
        }
        let own = &mut self.desk.kept.tube;
        own.volume = to.unwrap_or(own.volume);
        own.muted = muted.unwrap_or(own.muted);
        if let Some(voice) = &mut self.voice {
            voice.volume(as_heard(own.volume), own.muted);
        }
        self.moved = Some(Instant::now());
        self.tell();
    }

    /// How loud it is there is not decided here.
    fn is_elsewhere(&self) -> bool {
        self.standing.tv.is_some() || self.standing.airs
    }

    /// The same song goes on there from here on: on the TV that shows it, or on this computer. A browser cannot, and one that
    /// plays by itself need not.
    fn air(&mut self, on: bool, hush: bool) {
        if hush {
            self.control("pause");
        }
        if self.standing.airs == on || on && !self.makes_ready() {
            return;
        }
        self.standing.airs = on;
        (self.loud, self.louder) = (None, None);
        self.desk.far.place(on);
        let far = on.then(|| self.desk.far.clone());
        let own = self.desk.kept.tube;
        if let Some(voice) = &mut self.voice {
            voice.air(far);
            if !on {
                voice.volume(as_heard(own.volume), own.muted);
            }
        }
        self.stand();
        self.tell();
    }

    /// It is not heard on the TV that shows it any more, since another way was chosen.
    fn unair(&mut self) {
        if std::mem::take(&mut self.standing.airs) {
            self.desk.far.place(false);
        }
    }

    /// The same song goes on there from here on: on this TV, or on this computer.
    fn move_to(&mut self, tv: Option<u64>) {
        let known = tv.is_none_or(|tv| self.tvs.iter().any(|s| s.id == tv));
        if !known || self.standing.tv == tv {
            return;
        }
        self.voice = None;
        self.unair();
        (self.standing.tv, self.standing.fetches) = (tv, None);
        (self.loud, self.louder) = (None, None);
        self.go_on();
        self.tell();
    }

    /// Asks which TV has this code. None forgets what became of the last one.
    fn link(&mut self, code: Option<String>) {
        self.links += 1;
        self.standing.linking = match code {
            None => Linking::No,
            Some(code) => {
                let (link, back, ask) = (self.tools.link.clone(), self.back.clone(), self.links);
                std::thread::spawn(move || {
                    let _ = back.send(Input::Tube(Heard::Linked(ask, link(&code))));
                });
                Linking::Asks
            }
        };
        self.stand();
    }

    fn linked(&mut self, screen: Result<Screen, Unlinked>) {
        let mut screen = match screen {
            Ok(screen) => screen,
            Err(why) => {
                self.standing.linking = Linking::Wrong(why);
                return self.stand();
            }
        };
        self.standing.linking = Linking::Linked;
        if let Some(before) = self.tvs.iter().position(|s| s.key == screen.key) {
            screen.id = self.tvs.remove(before).id;
        }
        screen.tell_apart(&self.tvs);
        let id = screen.id;
        self.tvs.push(screen.clone());
        let kept = self.keep_tvs();
        let text = match kept {
            true => Phrase::new(|| trf!("已连接电视「{}」", "Connected to “{}”", screen.called())),
            false => Phrase::new(|| {
                trf!("已连接电视「{}」，但没能保存，下次要重新连接", "Connected to “{}”, but it couldn’t be saved. You’ll need to connect it again next time", screen.called())
            }),
        };
        let wrong = !kept;
        self.desk.way.tell(News::Said { text, wrong });
        // Whoever links one wants to hear it there.
        self.move_to(Some(id));
        self.stand();
    }

    fn unlink(&mut self, tv: u64) {
        let before = self.tvs.clone();
        self.tvs.retain(|s| s.id != tv);
        if self.keep_tvs() {
            if self.standing.tv == Some(tv) {
                self.move_to(None);
            }
        } else {
            // It would be there again the next time, so that it stays.
            self.tvs = before;
            self.standing.tvs = names(&self.tvs);
            let text = Text::new(
                "没能移除这台电视，请再试一次",
                "Couldn’t remove this TV. Try again",
            )
            .into();
            self.desk.way.tell(News::Said { text, wrong: true });
        }
        self.stand();
    }

    fn keep_tvs(&mut self) -> bool {
        self.standing.tvs = names(&self.tvs);
        write_tvs(&self.tools.tvs, &self.tvs)
    }

    /// Where it is heard.
    fn place(&self) -> String {
        let tv = self.tvs.iter().find(|s| Some(s.id) == self.standing.tv);
        tv.map_or(HERE.into(), |s| s.called())
    }

    /// Plays the song the deck is at.
    fn begin(&mut self, from: f64) {
        let Some((item, track)) = self.deck.current().map(|i| (i.id, i.track.clone())) else {
            return;
        };
        if self.ear.item != item || from == 0.0 {
            self.ear = Ear {
                item,
                ..Ear::default()
            };
        }
        self.ear.at = None;
        self.runs += 1;
        self.run = Some(self.runs);
        let now = Instant::now();
        (self.state, self.wants, self.dry) = (State::Loading, true, false);
        self.begun = false;
        (self.awaits, self.as_film) = (false, false);
        self.standing.looks = false;
        (self.standing.is_film, self.standing.film) = (track.film, false);
        self.standing.loved = self.guess.is_loved(&track);
        (self.at, self.of) = (from, track.length);
        (self.ordered, self.heard, self.sought) = (now, now, None);
        (self.standing.trouble, self.standing.ad) = (None, None);
        let Some(own) = self.as_heard(&track) else {
            self.awaits = true;
            // The one before is not to go on meanwhile.
            if let Some(voice) = &mut self.voice {
                voice.pause(true);
            }
            if self.makes_ready() {
                // Many have no film, and are heard by themselves.
                self.voice().soon(&track);
            }
            self.stand();
            return self.changed();
        };
        self.as_film = own.film && !track.film;
        self.of = own.length.or(track.length);
        let (loud, here) = (self.desk.kept.tube, !self.is_elsewhere());
        let (run, watched) = (self.runs, self.watched);
        let voice = self.voice();
        if here {
            voice.volume(as_heard(loud.volume), loud.muted);
        }
        voice.watch(watched);
        voice.start(run, &own, from);
        self.stand();
        self.changed();
    }

    /// What makes it heard, which is made when there is none.
    fn voice(&mut self) -> &mut dyn Voice {
        let tv = self.tvs.iter().find(|s| Some(s.id) == self.standing.tv);
        let voice = self.voice.get_or_insert_with(|| {
            let make = match (tv, self.standing.compat) {
                (Some(tv), _) => return (self.tools.tv)(tv, self.back.clone()),
                (None, true) => &self.tools.web,
                (None, false) => &self.tools.native,
            };
            let mut voice = make(self.back.clone());
            if self.standing.airs {
                voice.air(Some(self.desk.far.clone()));
            }
            voice
        });
        voice.as_mut()
    }

    /// A browser and a TV fetch what they play by themselves.
    fn makes_ready(&self) -> bool {
        !self.standing.compat && self.standing.tv.is_none()
    }

    /// The song that the person looks at begins at once when it is played.
    fn make_ready(&mut self) {
        let Some(track) = self.soon.clone().filter(|_| self.makes_ready()) else {
            return;
        };
        if let Some(own) = self.as_heard(&track) {
            self.soon = None;
            self.voice().soon(&own);
        }
    }

    /// The song as it is to be heard: by itself, or as in its film. None while that is looked for.
    fn as_heard(&mut self, track: &Track) -> Option<Track> {
        if track.film || !self.standing.films {
            return Some(track.clone());
        }
        match self.films.get(&track.id) {
            Some(film) => Some(film.clone().unwrap_or(track.clone())),
            None if self.is_unasked(&track.id) => Some(track.clone()),
            None => {
                self.look_for_film(track);
                None
            }
        }
    }

    /// It could not be asked for its film just now, and is heard by itself meanwhile.
    fn is_unasked(&self, id: &str) -> bool {
        self.unasked.get(id).is_some_and(|at| at.elapsed() < LATER)
    }

    fn look_for_film(&mut self, track: &Track) {
        if !self.looked.insert(track.id.clone()) {
            return;
        }
        let (client, back, track) = (self.client.clone(), self.back.clone(), track.clone());
        std::thread::spawn(move || {
            // Without an answer the song is played by itself.
            let film = client.film(&track);
            if film == Err(Wrong::Busy) {
                let _ = back.send(Input::Tube(Heard::Busy));
            }
            let _ = back.send(Input::Tube(Heard::Film(track.id, film)));
        });
    }

    /// Songs are to be played as in their films from here on, or by themselves.
    fn film(&mut self, on: bool) {
        (self.standing.films, self.standing.looks) = (on, false);
        self.desk.kept.tube.film = on;
        self.desk.save_or_warn();
        let current = self.deck.current().map(|i| i.track.clone());
        if let Some(track) = current.filter(|t| !t.film) {
            if !on && (self.as_film || self.awaits) {
                self.go_on();
            } else if on {
                // It goes on until there is one.
                match self.films.contains_key(&track.id) || self.is_unasked(&track.id) {
                    true => self.film_is_known(&track.id),
                    false => {
                        self.standing.looks = true;
                        self.look_for_film(&track);
                    }
                }
            }
        }
        self.stand();
        self.changed();
    }

    /// It was looked for a film to this song.
    fn film_is_known(&mut self, id: &str) {
        let is_current = self.deck.current().is_some_and(|i| i.track.id == id);
        if !is_current || !self.standing.films {
            return;
        }
        self.standing.looks = false;
        if self.awaits {
            // It may have been told to rest meanwhile.
            let wants = self.wants;
            self.begin(self.at);
            if !wants {
                self.control("pause");
            }
        } else if self.films.get(id).is_some_and(Option::is_some) {
            if !self.as_film {
                self.go_on();
            }
        } else {
            let text = match self.films.contains_key(id) {
                true => Text::new(
                    "没有找到这首歌的 MV，继续放歌曲",
                    "No music video found for this song. Playing the audio",
                ),
                false => Text::new(
                    "现在查不到这首歌的 MV，继续放歌曲",
                    "Couldn’t look up the music video for this song. Playing the audio",
                ),
            };
            let text = text.into();
            self.desk.way.tell(News::Said { text, wrong: false });
        }
        self.stand();
    }

    /// Who signed in, for the person to see that it is them.
    fn ask_who(&self) {
        if !self.standing.signed {
            return;
        }
        let (client, back, person) = (self.client.clone(), self.back.clone(), self.persons);
        std::thread::spawn(move || {
            // That it is nobody any more is told once something is wanted that needs them.
            let Ok((who, music)) = client.who() else {
                return;
            };
            let tell = |plan| {
                let who = Who {
                    plan,
                    ..who.clone()
                };
                let _ = back.send(Input::Tube(Heard::Who(person, who)));
            };
            // Their name does not wait for what they pay for.
            tell(None);
            if let Some(plan) = client.plan(music) {
                tell(Some(plan));
            }
        });
    }

    /// By the browser or not, from here on.
    fn play_by(&mut self, compat: bool) {
        self.standing.compat = compat;
        if self.standing.tv.is_some() {
            // It is for when it is heard here again.
            return self.stand();
        }
        self.voice = None;
        self.unair();
        (self.loud, self.louder) = (None, None);
        self.standing.fetches = None;
        self.go_on();
    }

    /// The voice is another, or did not do it: the same song from where it was, if it is to be heard.
    fn go_on(&mut self) {
        let wanted = self.wants || self.standing.trouble.is_some();
        self.run = None;
        (self.standing.trouble, self.standing.ad) = (None, None);
        self.standing.film = false;
        self.awaits = false;
        if wanted && !self.dry && self.deck.current().is_some() {
            self.begin(self.at);
        } else {
            self.stand();
        }
    }

    /// Nothing is heard any more, and pressing play begins with this song from here.
    fn rest(&mut self, at: f64) {
        (self.run, self.wants, self.state, self.at) = (None, false, State::Stopped, at);
        self.standing.ad = None;
        (self.standing.film, self.awaits) = (false, false);
    }

    fn wrong(&mut self, why: Why) {
        if self.as_film && why.is_the_songs() {
            // The film is what cannot be played, and the song may be.
            if let Some(track) = self.deck.current().map(|i| i.track.clone()) {
                self.films.insert(track.id, None);
                return self.begin(self.at);
            }
        }
        self.passed += 1;
        if why.is_the_songs() && self.passed <= PASSED {
            let track = self.deck.current().map(|i| i.track.clone());
            let (at, wrong) = (self.at, true);
            if self.deck.has_next() && self.deck.left().len() > 1 && self.deck.next(true) {
                let track = track.unwrap_or_default();
                let text = Phrase::new(|| {
                    trf!(
                        "已跳过「{}」：{}",
                        "Skipped “{}”. {}",
                        track.title(),
                        why.text()
                    )
                });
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
            Heard::Soon(track) => {
                self.soon = Some(track);
                self.make_ready();
            }
            Heard::More(ask, mut tracks) => {
                if self.more.as_ref().is_none_or(|m| m.0 != ask) {
                    return;
                }
                self.more = None;
                tracks.retain(|t| !self.guess.unwanted(t));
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
            Heard::Film(id, film) => {
                self.looked.remove(&id);
                match film {
                    Ok(film) => {
                        self.unasked.remove(&id);
                        self.films.insert(id.clone(), film);
                    }
                    Err(_) => {
                        self.unasked.insert(id.clone(), Instant::now());
                    }
                }
                self.film_is_known(&id);
                self.make_ready();
                // It may be the one that comes next.
                self.changed();
            }
            Heard::Fetches(part) => {
                self.heard = Instant::now();
                let here = !self.standing.compat && self.standing.tv.is_none();
                self.standing.fetches = part.filter(|_| here);
                self.stand();
            }
            Heard::Linked(ask, screen) if ask == self.links => self.linked(screen),
            Heard::Linked(..) => {}
            Heard::Lists(ask, lists) => {
                let saving = self.standing.saving.as_mut();
                let Some(saving) = saving.filter(|s| s.ask == ask) else {
                    return;
                };
                saving.lists = match lists {
                    Ok(mut lists) => {
                        let last = &self.desk.kept.lists;
                        lists.sort_by_key(|l| {
                            last.iter().position(|id| *id == l.id).unwrap_or(last.len())
                        });
                        Lists::There(Arc::new(lists))
                    }
                    Err(wrong) => {
                        let sorry = match wrong {
                            Wrong::SignedOut => Some(Heard::SignedOut),
                            Wrong::Busy => Some(Heard::Busy),
                            Wrong::Silent => None,
                        };
                        saving.lists = Lists::Failed;
                        if let Some(sorry) = sorry {
                            self.hear(sorry);
                        }
                        return self.stand();
                    }
                };
                self.stand();
            }
            Heard::Saved(person, ask, list, how) => {
                let name = list.name();
                let went = match how {
                    Ok(added) => Went::In(name.into(), added),
                    Err(_) => Went::Not,
                };
                if let (Target::List(id, _), Went::In(..)) = (&list, &went) {
                    self.has(ask, id);
                }
                self.goes(ask, went);
                let Told { text, wrong } = match how {
                    Ok(Added::Yes) => {
                        // Whoever is signed in by now has other lists.
                        if person == self.persons {
                            self.took(&list);
                        }
                        self.standing.saved += 1;
                        self.stand();
                        went_in(name, Added::Yes)
                    }
                    Ok(Added::There) => went_in(name, Added::There),
                    Err(Wrong::SignedOut) => return self.hear(Heard::SignedOut),
                    Err(Wrong::Busy) => return self.hear(Heard::Busy),
                    Err(Wrong::Silent) => Told {
                        text: Phrase::new(|| {
                            trf!(
                                "没能加到歌单「{name}」，请再试一次",
                                "Couldn’t add the song to “{name}”. Try again"
                            )
                        }),
                        wrong: true,
                    },
                };
                self.desk.way.tell(News::Said { text, wrong });
            }
            Heard::Picked(ask, picked) if ask == self.picks => {
                self.standing.picks = match picked {
                    Ok(number) => Picks::There(number),
                    Err(why) => Picks::Not(why),
                };
                self.stand();
            }
            Heard::Picked(..) => {}
            Heard::Asks(host) => {
                self.standing.asks = host;
                self.stand();
            }
            Heard::Who(person, who) if person == self.persons => {
                self.standing.who = self.standing.signed.then_some(who);
                self.stand();
            }
            Heard::Who(..) => {}
            Heard::Account(account) => {
                self.standing.signing = false;
                self.standing.asks.clear();
                let next = self.next_page.take().filter(|_| account.is_none());
                if next.is_some() {
                    return self.sign_in(next);
                }
                if let Some(account) = account {
                    let kept = write(&self.tools.file, &account);
                    self.client.sign(Some(account));
                    self.other_person();
                    (self.standing.signed, self.standing.who) = (true, None);
                    self.ask_who();
                    let text = match kept {
                        true => Text::new("已登录 YouTube", "Signed in to YouTube"),
                        false => Text::new("已登录 YouTube，但没能保存，下次要重新登录", "Signed in to YouTube, but the sign-in couldn’t be saved. You’ll need to sign in again next time"),
                    };
                    let (text, wrong) = (text.into(), !kept);
                    self.desk.way.tell(News::Said { text, wrong });
                }
                self.stand();
            }
            Heard::NoWindow => {
                let text = Text::new(
                    "打不开登录窗口：没有找到 WebView2",
                    "Couldn’t open the sign-in window because WebView2 wasn’t found",
                )
                .into();
                self.desk.way.tell(News::Said { text, wrong: true });
            }
            Heard::Renewed(how) => {
                // One language: a line of the log.
                let words = match how {
                    Ok(()) => "YouTube 不认得原来的登录，已从浏览器取得新的",
                    Err(Unrenewed::Nobody) => "YouTube 不认得登录了，Google 也要求重新登录",
                    Err(Unrenewed::NoWeb) => "YouTube 不认得登录了，打不开 WebView2 去取新的",
                    Err(Unrenewed::Late) => "YouTube 不认得登录了，浏览器没有及时取得新的",
                    Err(Unrenewed::Useless) => "从浏览器取得的登录，YouTube 也不认得",
                };
                note(&self.tools.notes, words);

                // The one there is now: the person may have left since.
                if let (Ok(()), Some(account)) = (how, self.client.account()) {
                    write(&self.tools.file, &account);
                    if self.standing.who.is_none() {
                        self.ask_who();
                    }
                }
            }
            Heard::Cookies(account) => {
                if self.client.freshen(&account) {
                    write(&self.tools.file, &account);
                }
            }
            // It was asked before the person left.
            Heard::SignedOut if !self.standing.signed => {}
            Heard::SignedOut => {
                remove(&self.tools.file);
                // One language: a line of the log.
                note(&self.tools.notes, "已请用户重新登录");

                self.client.sign(None);
                self.other_person();
                (self.standing.signed, self.standing.who) = (false, None);
                let text = Text::new(
                    "需要重新登录 Google 才能看到你的歌单",
                    "Sign in to Google again to see your playlists",
                )
                .into();
                self.desk.way.tell(News::Said { text, wrong: true });
                self.stand();
            }
            Heard::Busy => {
                if self.busy.is_none_or(|at| at.elapsed() > ONCE) {
                    self.busy = Some(Instant::now());
                    let text = Text::new("YouTube 暂时不接受这个网络的请求，过几分钟再试", "YouTube isn’t accepting requests from this network right now. Try again in a few minutes").into();
                    self.desk.way.tell(News::Said { text, wrong: true });
                }
            }
        }
    }

    /// One page at a time. One in the panel that is asked for while there is another has its turn once that is closed.
    fn sign_in(&mut self, nest: Option<Nest>) {
        if let Some(nest) = nest {
            self.standing.page = nest.ask;
        }
        if self.standing.signing {
            self.next_page = nest.or(self.next_page);
        } else {
            self.standing.signing = true;
            self.standing.asks.clear();
            (self.tools.sign_in)(nest, self.back.clone());
        }
        self.stand();
    }

    fn sign_out(&mut self) {
        let here = self.standing.tv.is_none();
        let web = here && self.standing.compat && self.voice.take().is_some();
        let forgot = (self.tools.forget)();
        // As long as the browser may know the person, the file says so, also after the next start.
        let gone = forgot && remove(&self.tools.file);
        if gone {
            self.client.sign(None);
            self.other_person();
            (self.standing.signed, self.standing.who) = (false, None);
        } else {
            // The person stays signed in, and can do it once more.
            let text = Text::new(
                "没能删除登录记录，还没有退出，请再试一次",
                "Couldn’t delete the sign-in record, so you’re still signed in. Try again",
            )
            .into();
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
                if plays {
                    self.ear.at(at);
                }
                if self.ear.has_enough(self.of) {
                    if let Some(item) = self.deck.current() {
                        self.guess.heard(&item.track);
                    }
                }
                self.state = if plays { State::Playing } else { State::Paused };
                if self.standing.ad.take().is_some() {
                    self.stand();
                }
                self.tell();
            }
            Sound::Ad(ad) => {
                if self.standing.ad.replace(ad) != Some(ad) {
                    self.stand();
                }
            }
            Sound::Film(seen) => {
                self.standing.film = seen;
                self.stand();
            }
            Sound::Volume { part, muted } => {
                let told = Some((part * 100.0, muted));
                let elsewhere = self.is_elsewhere();
                match &mut self.louder {
                    _ if !elsewhere => {}
                    // It tells of each step it was led through.
                    Some((at, last)) if at.elapsed() <= OBEYS => *last = told,
                    _ => {
                        (self.loud, self.louder) = (told, None);
                        self.tell();
                    }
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
        match act {
            Act::Love | Act::Unlove => self.guess.love(&first, act == Act::Love),
            Act::Never | Act::Allow => self.guess.never(&first, act == Act::Never),
            Act::Save => return self.save(first),
            _ => {}
        }
        if matches!(act, Act::Love | Act::Unlove | Act::Never | Act::Allow) {
            // It may be the one that plays.
            return self.look_at_heart();
        }
        // Of a whole list nobody knows which of them the person wants.
        if tracks.len() == 1 {
            self.guess.chosen(&first);
        }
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
            Act::Love | Act::Unlove | Act::Never | Act::Allow | Act::Save => return,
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
        let ahead = self.deck.ahead().cloned();
        let ahead = ahead.and_then(|track| self.as_heard(&track));
        if let Some(voice) = &mut self.voice {
            voice.ahead(ahead.as_ref());
        }
        self.tell();
        self.tell_queue(false);
    }

    fn stand(&mut self) {
        self.desk.way.tell(News::Tube(self.standing.clone()));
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
        let loud = match self.is_elsewhere() {
            true => self.loud,
            false => Some((own.volume, own.muted)),
        };
        let volume = loud.map(|(value, muted)| Volume {
            kind: Some("number".into()),
            min: Some(0.0),
            max: Some(100.0),
            value: Some(value),
            step: Some(1.0),
            muted: Some(muted),
            ..Volume::default()
        });
        let name = self.place();
        Zone {
            id: OUTPUT.into(),
            name: name.clone(),
            state: self.state,
            outputs: vec![Output {
                id: OUTPUT.into(),
                name,
                volume,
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
        let items = self.deck.left().iter().take(queue::MOST);
        // Each deck id keeps the same track. A NaN length still compares unequal to itself.
        if !anew
            && items.len() == told.len()
            && items
                .clone()
                .zip(told.iter())
                .all(|(item, old)| item.id == old.id && !old.length.is_some_and(f64::is_nan))
        {
            return;
        }
        let items: Vec<Queued> = items
            .enumerate()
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

fn names(tvs: &[Screen]) -> Vec<(u64, String)> {
    tvs.iter().map(|s| (s.id, s.called())).collect()
}

fn lines(track: &Track) -> Lines {
    Lines {
        line1: Some(track.title()),
        line2: Some(track.artist()),
        line3: Some(track.album.clone()),
    }
    .cleaned()
}

#[cfg(test)]
mod tests;
