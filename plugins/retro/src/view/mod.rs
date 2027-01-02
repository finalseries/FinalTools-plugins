//! The window that stands in FinalTools' panel: the wall of covers, the game that is played, and what is over it while it stands.
//!
//! FinalTools has the keyboard. On the wall what is typed goes into its box and looks for a game; while a game is played every
//! key is told to this window, and what is held is asked of Windows.

mod consoles;
mod faces;
mod friends;
pub mod front;
mod link;
mod needs;
mod pages;
pub mod parts;
mod photo;
mod shell;
mod sorting;
mod stage;
#[cfg(test)]
mod tests;
pub mod theme;
mod which;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ft_plugin_guest::core::ui::{Event, Kind, Node, Tree};
use ft_plugin_guest::Remote;
use gpui::prelude::*;
use gpui::{Context, PathPromptOptions, RenderImage, SharedString, Task};
use lang::{tr, trf, Text};
use own_window::hosted::{Stand, LARGE};

use crate::esde;
use crate::hands::{pressed, Button, Hands, Held, Keys, Pads};
use crate::kept::{Case, Face, Folder, Kept, CANNOT};
use crate::library::{self, search, Found, NewSpot, News, Search};
use crate::link::Link;
use crate::mail::Mail;
use crate::picture::{dusk, Picture};
use crate::play::{fits, From, Order, Play, State};
use crate::settings;
use crate::setup::Setup;
use crate::share::{give_all, Others};
use crate::wall::{Look, Spot, Wall, NEAR};
use crate::when;
use crate::win::Place;
use faces::Faces;
use photo::Photos;
use which::Then;

/// How long what was done is said.
const SAID: Duration = Duration::from_secs(3);
/// How fast the wall and the zoom go to where they are to be: so much of the way in a second.
const GLIDE: f32 = 10.;
const ZOOM: f32 = 13.;
/// How long a cover takes to become the game.
const GROWS: f32 = 0.42;
/// How loud it is until the person says something else.
const LOUD: u8 = 60;
/// How long it is said that an emulator starts. It may bring the saves from the cloud first.
const STARTS: Duration = Duration::from_secs(12);
/// How long the window waits until FinalTools' is in front.
const FRONT: Duration = Duration::from_millis(1500);

/// Why it was not started over.
const NOT_OVER: [Text; 2] = [
    Text::new(
        "读不出上次停下的地方，所以没有从头开始",
        "Couldn’t read where you left off, so the game didn’t start over",
    ),
    Text::new(
        "没能先存下原来的进度，所以没有从头开始",
        "Couldn’t save your old progress first, so the game didn’t start over",
    ),
];

/// What the window begins with.
pub struct Begin {
    pub folder: PathBuf,
    pub remote: Remote,
    pub setup: Setup,
    /// Only to play with a friend, for whoever has ES-DE as the panel: a game is chosen first, and it is back to that in the end.
    pub friends: bool,
    /// The person is at a window of a test, which is not on the screen.
    pub test: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Wall,
    /// What the typed words are in the name of.
    Results,
    Play,
    Pause,
    Keys,
    /// The consoles, or how games of others come here.
    Consoles,
    /// Which console the games are for that the person gave.
    Sort,
    /// What is missing for a game to be played.
    Needs,
    /// Another person is waited for, to play with.
    Link,
    /// The game was played elsewhere too, and it is asked with which save it goes on.
    Which,
    /// Which game is to be played with a friend, when that is all that this window is for.
    Friends,
}

pub struct Game {
    pub found: Found,
    pub id: Arc<str>,
    pub played: u64,
}

impl Game {
    fn ratio(&self) -> f32 {
        let (wide, high) = self.found.shape;
        wide as f32 / high as f32
    }

    /// It is played in another window.
    pub fn is_away(&self) -> bool {
        self.found.away.is_some()
    }
}

/// The hands of the person, for the thread of the game.
struct Reach {
    own: u64,
    place: Option<Place>,
    since: Instant,
    hands: Hands,
    /// In a test, what is held.
    test: Option<Held>,
}

impl Reach {
    fn held(&mut self) -> Option<Held> {
        if self.test.is_some() {
            return self.test;
        }
        match self.place {
            Some(place) if place.holds() => Some(self.hands.held()),
            Some(_) => None,
            None => {
                self.place = Place::of(self.own);
                (self.place.is_some() || self.since.elapsed() < FRONT).then(Held::default)
            }
        }
    }
}

type Shared = Arc<std::sync::Mutex<Reach>>;

/// A game that is there to be played.
struct Session {
    /// `None` for one whose spots are looked at before it begins.
    play: Option<Play>,
    game: usize,
    from: From,
    /// How many seconds of it are written down already.
    counted: u64,
    past: Vec<Arc<Picture>>,
    /// Which of them is shown.
    cut: usize,
    fast: bool,
    /// The buttons that light up on the handheld.
    held: u16,
    /// Somebody else plays too, and what is waited for of them.
    linked: bool,
    waits: Option<Text>,
}

/// The picture on the stage.
#[derive(Default)]
struct Screen {
    picture: Option<Arc<Picture>>,
    ready: Option<(i32, Arc<RenderImage>)>,
    old: Vec<Arc<RenderImage>>,
}

impl Screen {
    fn show(&mut self, picture: Arc<Picture>) {
        if self
            .picture
            .as_ref()
            .is_some_and(|p| Arc::ptr_eq(p, &picture))
        {
            return;
        }
        self.clear();
        self.picture = Some(picture);
    }

    fn clear(&mut self) {
        self.picture = None;
        self.old.extend(self.ready.take().map(|r| r.1));
    }
}

/// The pointer on the wall, from when it was pressed.
struct Hold {
    from: (f32, f32),
    last: (f32, f32),
    at: Instant,
    moved: f32,
    speed: (f32, f32),
}

/// The keys page: for the keyboard or a pad, and which button waits for another key.
#[derive(Default)]
struct Asks {
    pad: bool,
    ask: Option<Button>,
    /// All keys were let go since.
    free: bool,
}

pub struct Board {
    remote: Remote,
    stand: Option<Stand>,
    folder: Folder,
    kept: Kept,
    setup: Setup,
    others: Arc<Others>,
    /// The folder that has one for every console: EmuDeck's, or the person's own. None when there is no such one yet.
    roms: Option<PathBuf>,
    /// Looks whether the person did what the page about it asks for.
    checks: Task<()>,
    test: bool,

    pub games: Vec<Game>,
    pub wall: Wall,
    look: Look,
    goal: Look,
    /// The zoom that the fingers asked for, which the wall does not follow all of the way.
    turned: f32,
    /// The cover that the wall comes to rest at.
    at: Option<Spot>,
    hold: Option<Hold>,
    wheel: Option<(Instant, bool)>,
    rests: Task<()>,
    crown: bool,
    uncrown: Task<()>,
    faces: Faces,
    dusk: Arc<Picture>,
    dusk_ready: Option<Arc<RenderImage>>,

    /// As large as FinalTools made the window: a screen may be small, and a newer FinalTools has a line of its own under it.
    size: (f32, f32),
    pub page: Page,
    /// Where the keys page was opened from.
    before: Page,
    text: String,
    pub matches: Vec<usize>,
    pub picked: usize,
    /// The console whose games are the only ones that are shown.
    pub only: Option<String>,
    /// The console that is picked among all, and how far they are scrolled.
    pub shelf: usize,
    shelves_at: gpui::ScrollHandle,
    /// How much of the way from the cover to the game it is.
    grown: f32,
    grows: bool,
    /// What was around it, what is to be, and how much of the way there it is. One that is chosen meanwhile comes after.
    was: Case,
    shown: Case,
    cased: f32,
    photos: Photos,
    photos_read: Task<()>,
    frame: Option<Instant>,
    screen: Screen,
    session: Option<Session>,
    reach: Shared,
    pub menu: bool,
    pub spots: bool,
    /// What may be around a game is there to be chosen.
    cases: bool,
    asks: Asks,
    pads: (Pads, u32, Option<Instant>),
    slides: Option<bool>,
    laid: Rc<RefCell<pages::Laid>>,

    /// Made into words each time it is drawn: the language may be another one meanwhile.
    said: Option<Box<dyn Fn() -> SharedString>>,
    unsaid: Task<()>,
    /// The games that were handed to their emulators, and when.
    starts: BTreeMap<Arc<str>, Instant>,
    told: Option<(bool, bool)>,
    news: Mail<News>,
    search: Option<Search>,
    /// Every file was read.
    pub all: bool,
    /// The same of the search that goes on now.
    done: bool,
    /// Whether any search came to its end yet. Until then nothing is said about what is missing.
    looked: bool,
    /// Games that were found while one was played.
    later: Option<Vec<Found>>,
    /// Files that the person has just given.
    fresh: Vec<PathBuf>,
    sorting: sorting::Sorting,
    needs: Option<needs::Needs>,
    linking: Option<link::Linking>,
    which: Option<which::Which>,
    /// This window is only for a game with a friend: [`Begin::friends`].
    friends: bool,
    /// The game that is picked for that, and how far they are scrolled.
    friend: Option<Arc<str>>,
    friends_at: gpui::ScrollHandle,
    #[cfg(test)]
    went_back: bool,
    /// Looks what the other person does.
    link_looks: Task<()>,
    _tasks: [Task<()>; 2],
}

impl Board {
    pub fn new(begin: Begin, stand: Option<Stand>, cx: &mut Context<Self>) -> Board {
        let folder = Folder::new(&begin.folder);
        let kept = folder.read();
        let hands = Hands::new(Keys::keyboard(&kept.keys), Keys::pad(&kept.pad));
        let reach = Reach {
            own: stand.as_ref().map_or(0, Stand::handle),
            place: None,
            since: Instant::now(),
            hands,
            test: begin.test.then(Held::default),
        };
        let news = Mail::default();
        let mail: Mail<News> = news.clone();
        let hears = cx.spawn(async move |board, cx| loop {
            let one = mail.next().await;
            if board.update(cx, |b, cx| b.hear(one, cx)).is_err() {
                return;
            }
        });
        let asks = cx.spawn(async move |board, cx| loop {
            let Ok(wait) = board.update(cx, Self::ask_hands) else {
                return;
            };
            cx.background_executor().timer(wait).await;
        });
        let home = Look {
            x: 0.,
            y: 0.,
            zoom: 1.,
        };
        let others = Others::of(begin.setup.clone());
        if !begin.test {
            let (folder, others) = (folder.clone(), others.clone());
            std::thread::spawn(move || give_all(&folder, &others));
        }
        let mut board = Board {
            others,
            remote: begin.remote,
            stand,
            folder,
            kept,
            roms: None,
            setup: begin.setup,
            checks: Task::ready(()),
            test: begin.test,
            games: Vec::new(),
            wall: Wall::default(),
            look: home,
            goal: home,
            turned: 1.,
            at: None,
            hold: None,
            wheel: None,
            rests: Task::ready(()),
            crown: false,
            uncrown: Task::ready(()),
            faces: Faces::default(),
            dusk: Arc::new(dusk()),
            dusk_ready: None,
            size: LARGE,
            page: if begin.friends {
                Page::Friends
            } else {
                Page::Wall
            },
            before: Page::Wall,
            text: String::new(),
            matches: Vec::new(),
            picked: 0,
            only: None,
            shelf: 0,
            shelves_at: gpui::ScrollHandle::new(),
            grown: 0.,
            grows: false,
            was: Case::Drawn,
            shown: Case::Drawn,
            cased: 1.,
            photos: Photos::default(),
            photos_read: Task::ready(()),
            frame: None,
            screen: Screen::default(),
            session: None,
            reach: Arc::new(std::sync::Mutex::new(reach)),
            menu: false,
            spots: false,
            cases: false,
            asks: Asks::default(),
            pads: Default::default(),
            slides: None,
            laid: Rc::default(),
            said: None,
            unsaid: Task::ready(()),
            starts: BTreeMap::new(),
            told: None,
            news,
            search: None,
            all: false,
            done: false,
            looked: false,
            later: None,
            fresh: Vec::new(),
            sorting: Default::default(),
            needs: None,
            linking: None,
            which: None,
            friends: begin.friends,
            friend: None,
            friends_at: gpui::ScrollHandle::new(),
            #[cfg(test)]
            went_back: false,
            link_looks: Task::ready(()),
            _tasks: [hears, asks],
        };
        board.look_for_games();
        board.tell_apart(cx);
        board
    }

    /// Tells FinalTools that this window is the panel, and which keys are for it. Whether it has a place there.
    pub fn stand(&mut self) -> bool {
        let Some(stand) = &self.stand else {
            return self.test;
        };
        let keys = matches!(self.page, Page::Play | Page::Pause | Page::Keys);
        let within = matches!(
            self.page,
            Page::Consoles | Page::Sort | Page::Needs | Page::Link | Page::Which | Page::Friends
        ) || self.page == Page::Results && self.only.is_some();
        let back = keys || within || self.menu || self.page == Page::Wall && self.goal.zoom != 1.;
        if self.told.replace((back, keys)) != Some((back, keys)) {
            let kind = Kind::Window {
                window: stand.handle(),
                height: LARGE.1 as u32,
                back,
                keys,
                action: None,
            };
            let id = "window".into();
            self.remote.ui(Tree {
                root: Node { id, kind },
            });
        }
        true
    }

    /// The last thing that is done: the game writes down where it is.
    pub fn close(&mut self) {
        self.search = None;
        self.linking = None;
        self.end_moving();
        self.end_session();
        // The spot that was kept just before may be told of only now.
        while let Some(news) = at_once(&self.news) {
            if let News::Spot(new, true) = news {
                self.add_spot(new);
            }
        }
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.stand();
        cx.notify();
    }

    pub fn say<T: Into<SharedString>>(
        &mut self,
        words: impl Fn() -> T + 'static,
        cx: &mut Context<Self>,
    ) {
        self.say_for(SAID, words, cx);
    }

    fn say_for<T: Into<SharedString>>(
        &mut self,
        long: Duration,
        words: impl Fn() -> T + 'static,
        cx: &mut Context<Self>,
    ) {
        self.said = Some(Box::new(move || words().into()));
        self.unsaid = cx.spawn(async move |board, cx| {
            cx.background_executor().timer(long).await;
            let _ = board.update(cx, |board, cx| {
                board.said = None;
                cx.notify();
            });
        });
        cx.notify();
    }

    fn said(&self) -> Option<SharedString> {
        self.said.as_ref().map(|words| words())
    }

    /// Whether it is on the disk.
    fn write(&mut self, cx: &mut Context<Self>) -> bool {
        let done = self.folder.write(&self.kept).is_ok();
        if !done {
            self.say(|| CANNOT.s(), cx);
        }
        done
    }

    // ---- the games

    /// What there is now: EmuDeck may have come, or another folder.
    fn look_around(&mut self) {
        self.setup = match self.test {
            true => std::mem::take(&mut self.setup).with(&self.folder),
            false => Setup::here(&self.folder),
        };
        self.roms = esde::home(&self.setup);
    }

    fn look_for_games(&mut self) {
        self.look_around();
        let places = library::places(self.folder.places(), &self.setup);
        self.done = false;
        self.search = Some(search(
            places,
            self.setup.clone(),
            self.kept.known.clone(),
            self.folder.clone(),
            self.page == Page::Play,
            self.news.clone(),
        ));
    }

    fn hear(&mut self, news: News, cx: &mut Context<Self>) {
        match news {
            News::Cover(id, cover) => {
                self.faces
                    .put((id.into(), Face::Cover), cover.map(Arc::new));
            }
            News::Games { old, .. } if old.load(Ordering::Relaxed) => return,
            News::Games {
                games, known, all, ..
            } => {
                let mut new = self.kept.known != known;
                self.kept.known = known;
                self.compare_editions();
                self.all |= all;
                self.done = all;
                self.looked |= all;
                // One that was taken away and is given again is wanted, wherever its file is now.
                for id in self.fresh_games(games.iter()) {
                    if let Some(game) = self.kept.games.get_mut(&id) {
                        new |= std::mem::take(&mut game.hidden);
                    }
                }
                match self.session {
                    // The one that is played stays the one it is until it ends.
                    Some(_) => self.later = Some(games),
                    None => self.take(games),
                }
                if all {
                    // It may be looked again and again, and mostly nothing is new.
                    if new {
                        self.write(cx);
                    }
                    if self.session.is_none() {
                        self.greet(cx);
                    }
                }
            }
            News::Started(id, Ok(())) => {
                let now = when::now();
                self.kept.game(&id).played = now;
                if let Some(game) = self.games.iter_mut().find(|g| g.id == id) {
                    game.played = now;
                }
                self.write(cx);
            }
            News::Started(id, Err(trouble)) => {
                self.starts.remove(&id);
                match trouble {
                    esde::Trouble::Words(words) => self.say(move || words.s(), cx),
                    esde::Trouble::NoEmulator => self.open_needs(id, cx),
                }
            }
            News::Spot(new, kept) => {
                let kept = kept && self.add_spot(new);
                let words = move || match kept {
                    true => tr!("已存下这里", "Saved"),
                    false => tr!(
                        "没能存下这里，磁盘可能满了或不能写入",
                        "Couldn’t save. The disk may be full or read-only"
                    ),
                };
                self.say(words, cx);
            }
        }
        self.changed(cx);
    }

    /// The games in what the person has just given. `all`: those that there are now.
    fn fresh_games<'a>(&self, all: impl Iterator<Item = &'a Found>) -> BTreeSet<String> {
        let Some((first, rest)) = self.fresh.split_first() else {
            return BTreeSet::new();
        };
        // As in esde::is_in, compare components only after normalizing both paths.
        // Avoid indexing a large selection for a single game or when the first folder covers all.
        let few_games = self.kept.known.len() <= 1 && matches!(all.size_hint().1, Some(0 | 1));
        let first = esde::known_by(first);
        let roots = std::cell::LazyCell::new(|| {
            let mut roots: Vec<PathBuf> = rest.iter().map(|p| esde::known_by(p).into()).collect();
            roots.sort_unstable();
            // In component order a folder is followed by all its descendants.
            // Drop them so only the last root at or before a path can match.
            roots.dedup_by(|path, root| path.starts_with(root));
            roots
        });
        let is_fresh = |path: &PathBuf| {
            let path = PathBuf::from(esde::known_by(path));
            if path.starts_with(&first) {
                return true;
            }
            if few_games {
                return rest.iter().any(|p| path.starts_with(esde::known_by(p)));
            }
            let end = roots.partition_point(|root| root <= &path);
            roots[..end]
                .last()
                .is_some_and(|root| path.starts_with(root))
        };
        let known = self.kept.known.iter().filter(|(path, _)| is_fresh(path));
        let known = known.filter_map(|(_, k)| k.id.clone());
        let away = all.filter(|f| f.away.is_some() && is_fresh(&f.path));
        known.chain(away.map(|f| f.id.clone())).collect()
    }

    fn take(&mut self, found: Vec<Found>) {
        let before = self.at.and_then(|s| self.games.get(s.game));
        let before = before.map(|g| g.id.clone());
        let of = |found: Found| {
            let kept = self.kept.games.get(&found.id);
            let hidden = kept.is_some_and(|k| k.hidden);
            (!hidden).then(|| Game {
                id: found.id.as_str().into(),
                played: kept.map_or(0, |k| k.played),
                found,
            })
        };
        self.games = found.into_iter().filter_map(of).collect();
        // They come by their names, and stay so where neither was played.
        self.games.sort_by_key(|g| std::cmp::Reverse(g.played));
        let ratios: Vec<_> = self.games.iter().map(Game::ratio).collect();
        self.wall = Wall::new(&ratios);
        // While the person did nothing yet, the first one is it.
        let moved = self.look.x != 0. || self.look.y != 0.;
        let same = before
            .filter(|_| moved)
            .and_then(|id| self.games.iter().position(|g| g.id == id));
        self.at = match same {
            Some(game) => self.wall.find(game, self.look.x, self.look.y),
            None => self.wall.nearest(0., 0.),
        };
        let (x, y) = self.at.map_or((0., 0.), |s| (s.x, s.y));
        (self.look.x, self.look.y, self.goal.x, self.goal.y) = (x, y, x, y);
        self.find();
    }

    /// What came of the files that the person gave.
    fn greet(&mut self, cx: &mut Context<Self>) {
        if self.fresh.is_empty() {
            return;
        }
        let fresh = self.fresh_games(self.games.iter().map(|g| &g.found));
        self.fresh.clear();
        let new: Vec<_> = (0..self.games.len())
            .filter(|n| fresh.contains(&*self.games[*n].id))
            .collect();
        match new[..] {
            [] => self.say(
                || {
                    tr!(
                        "里面没有能玩的游戏",
                        "No games that can be played were found"
                    )
                },
                cx,
            ),
            [one] => {
                self.go_to(one);
                let name = self.games[one].found.name.clone();
                self.say(move || trf!("已加入「{name}」", "Added “{name}”"), cx);
            }
            [first, ..] => {
                self.go_to(first);
                let count = new.len();
                let words = move || {
                    trf!(
                        zh: ("已加入 {count} 个游戏"),
                        en: ("Added {}", lang::count(count, "game", "games"))
                    )
                };
                self.say(words, cx);
            }
        }
        self.say_trouble(cx);
    }

    pub fn add(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if paths.is_empty() || self.page == Page::Play {
            return;
        }
        self.menu = false;
        self.take_in(paths, false, cx);
        self.changed(cx);
    }

    /// The person changed the folders in the settings, and gave these.
    pub fn other_places(&mut self, given: Vec<PathBuf>, cx: &mut Context<Self>) {
        match given.is_empty() {
            true => self.look_for_games(),
            false => self.take_in(given, true, cx),
        }
        self.changed(cx);
    }

    /// For whoever has no folder for games yet. It is opened, for them to put some into it.
    fn make_folder(&mut self, cx: &mut Context<Self>) {
        // It is called as in the language of now.
        self.look_around();
        match settings::make(&self.folder, self.setup.made.clone()) {
            Ok(made) => {
                self.other_places(Vec::new(), cx);
                crate::tell(&self.folder, &self.remote, None);
                self.open_outside(&made.to_string_lossy(), cx);
            }
            Err(words) => self.say(move || words.s(), cx),
        }
    }

    fn choose(&mut self, folders: bool, cx: &mut Context<Self>) {
        self.menu = false;
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: !folders,
            directories: folders,
            multiple: true,
            prompt: None,
        });
        cx.spawn(async move |board, cx| {
            if let Ok(Ok(Some(paths))) = paths.await {
                let _ = board.update(cx, |board, cx| board.add(paths, cx));
            }
        })
        .detach();
        self.changed(cx);
    }

    /// The game that is meant: the one in the middle, or the one that was looked for.
    pub fn game(&self) -> Option<usize> {
        match (&self.session, self.page) {
            (Some(session), _) => Some(session.game),
            (None, Page::Results | Page::Friends) => self.matches.get(self.picked).copied(),
            _ => self.at.map(|s| s.game),
        }
    }

    fn remove(&mut self, cx: &mut Context<Self>) {
        self.menu = false;
        let Some(game) = self.game() else { return };
        let id = self.games[game].id.clone();
        self.kept.game(&id).hidden = true;
        self.write(cx);
        let left = self.games.iter().filter(|g| g.id != id);
        self.take(left.map(|g| g.found.clone()).collect());
        self.say(|| tr!(
            "已从游戏库移除。文件和存档都还在，再拖进来就回来了",
            "Removed from the library. The file and saves are still there. To bring the game back, drag it in again"
        ), cx);
        self.changed(cx);
    }

    // ---- the wall

    fn go_to(&mut self, game: usize) {
        self.at = self.wall.find(game, self.look.x, self.look.y);
        self.rest();
    }

    /// The wall glides to the cover it is to rest at.
    fn rest(&mut self) {
        if let Some(at) = self.at {
            (self.goal.x, self.goal.y) = (at.x, at.y);
        }
    }

    fn pull(&mut self, x: f32, y: f32) {
        self.look.x -= x / self.look.zoom;
        self.look.y -= y / self.look.zoom;
        (self.goal.x, self.goal.y) = (self.look.x, self.look.y);
        self.at = self.wall.nearest(self.look.x, self.look.y);
    }

    /// It was let go with this speed, in units of the panel in a millisecond.
    fn throw(&mut self, speed: (f32, f32)) {
        let far = 230. / self.look.zoom;
        let (x, y) = (self.look.x - speed.0 * far, self.look.y - speed.1 * far);
        self.at = self.wall.nearest(x, y);
        self.rest();
    }

    /// By a little, as fingers and wheels do. Each step may be too small to get away from where it snaps to; all of them are not.
    fn zoom_by(&mut self, by: f32, cx: &mut Context<Self>) {
        self.zoom(self.turned * by, cx);
    }

    pub fn zoom(&mut self, to: f32, cx: &mut Context<Self>) {
        if self.games.is_empty() {
            return;
        }
        let to = to.clamp(self.wall.far(), NEAR);
        self.turned = to;
        // It snaps to where the wall is as it was made.
        self.goal.zoom = if (to - 1.).abs() < 0.04 { 1. } else { to };
        self.crown = true;
        self.uncrown = cx.spawn(async move |board, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(900))
                .await;
            let _ = board.update(cx, |board, cx| {
                board.crown = false;
                board.turned = board.goal.zoom;
                cx.notify();
            });
        });
        self.changed(cx);
    }

    // ---- looking for one

    pub fn typed(&mut self, text: &str, cx: &mut Context<Self>) {
        if self.text == text.trim() {
            return;
        }
        self.text = text.trim().into();
        if self.page == Page::Friends {
            self.friend = None;
            self.find();
            self.friends_at.scroll_to_item(0);
        }
        if matches!(self.page, Page::Wall | Page::Results | Page::Consoles) {
            self.menu = false;
            self.only = None;
            let found = self.matches.get(self.picked).copied();
            self.find();
            if self.text.is_empty() && self.page == Page::Results {
                if let Some(game) = found {
                    self.go_to(game);
                }
                self.page = Page::Wall;
            } else if !self.text.is_empty() {
                (self.page, self.picked) = (Page::Results, 0);
            }
        }
        self.changed(cx);
    }

    fn find(&mut self) {
        if self.friends {
            return self.find_for_two();
        }
        if let Some(only) = &self.only {
            let all = self.games.iter().enumerate();
            let of = all.filter(|(_, g)| g.console() == only);
            self.matches = of.map(|(n, _)| n).collect();
            self.picked = self.picked.min(self.matches.len().saturating_sub(1));
            return;
        }
        let words = self.text.to_lowercase();
        let mut found: Vec<(u8, usize)> = Vec::new();
        for (n, game) in self.games.iter().enumerate() {
            let name = game.found.name.to_lowercase();
            // All of a console are found by what that is called.
            let console = || {
                let away = game.found.away.as_ref();
                away.is_some_and(|a| a.system == words || a.console.to_lowercase().contains(&words))
            };
            if name.contains(&words) {
                found.push((u8::from(!name.starts_with(&words)), n));
            } else if console() {
                found.push((2, n));
            }
        }
        found.sort_unstable();
        self.matches = found.into_iter().map(|(_, n)| n).collect();
        self.picked = self.picked.min(self.matches.len().saturating_sub(1));
    }

    // ---- playing

    fn face(&self, game: usize, face: Face) -> faces::Of {
        (self.games[game].id.clone(), face)
    }

    /// Whether the game was left somewhere, to go on from there.
    pub fn was_left(&self, game: usize) -> bool {
        self.games[game].played > 0 && !self.games[game].is_away()
    }

    pub fn play(&mut self, from: From, cx: &mut Context<Self>) {
        let Some(game) = self.game() else { return };
        if self.games[game].is_away() {
            self.hand_over(game, cx);
        } else {
            self.begin(game, from, cx);
        }
    }

    /// Has the game's emulator play it, in a window of its own.
    fn hand_over(&mut self, game: usize, cx: &mut Context<Self>) {
        self.menu = false;
        let found = self.games[game].found.clone();
        let Some(away) = found.away else { return };
        let setup = self.setup.clone();
        // Whoever presses again because nothing is to be seen yet wants it once.
        self.starts.retain(|_, at| at.elapsed() < STARTS);
        let id = self.games[game].id.clone();
        if self.starts.contains_key(&id) {
            return;
        }
        self.starts.insert(id.clone(), Instant::now());
        let (name, deck) = (found.name.clone(), setup.deck.is_some());
        self.say_for(STARTS, move || starting(&name, deck), cx);
        let news = self.news.clone();
        let test = self.test;
        std::thread::spawn(move || {
            // A test starts nothing.
            let done = match test {
                true => esde::ready(&setup, &away.system, &found.path).map(drop),
                false => esde::start(&setup, &away.system, &found.path),
            };
            news.send(News::Started(id, done));
        });
        self.changed(cx);
    }

    fn order(&self, game: usize, from: From) -> Order {
        Order {
            path: self.games[game].found.path.clone(),
            id: self.games[game].id.to_string(),
            from,
            folder: self.folder.clone(),
            others: self.others.clone(),
            link: None,
        }
    }

    /// It could not begin. Its file may be another one, or gone. So it is read again, whatever is known of it.
    fn fails(&mut self, game: usize, words: Option<Text>, cx: &mut Context<Self>) {
        self.kept.known.remove(&self.games[game].found.path);
        self.session = None;
        self.leave(cx);
        self.look_for_games();
        if let Some(words) = words {
            self.say(move || words.s(), cx);
        }
    }

    pub fn begin(&mut self, game: usize, from: From, cx: &mut Context<Self>) {
        self.begin_with(game, from, None, cx);
    }

    /// `link`: somebody else plays too.
    fn begin_with(&mut self, game: usize, from: From, link: Option<Link>, cx: &mut Context<Self>) {
        let trouble = self.end_session();
        self.menu = false;
        (self.spots, self.cases) = (false, false);
        // It grows out of its cover.
        if self.at.is_none_or(|s| s.game != game) {
            self.go_to(game);
        }
        (self.look.x, self.look.y) = (self.goal.x, self.goal.y);
        let of = match from {
            From::Left if self.was_left(game) => Face::Left,
            From::Spot(n) => Face::Spot(n),
            _ => Face::Cover,
        };
        let of = self.face(game, of);
        if let Some(picture) = self.faces.picture(&of) {
            self.screen.show(picture);
        } else {
            self.screen.clear();
        }
        let linked = link.is_some();
        let order = Order {
            link,
            ..self.order(game, from)
        };
        // For a game for two the person may be in another program, and comes back when they like.
        self.reach_out(!linked);
        let reach = self.reach.clone();
        let volume = self.kept.volume.unwrap_or(LOUD);
        let play = Play::new(order, volume, move || lock(&reach).held());
        self.session = Some(Session {
            play: Some(play),
            game,
            from,
            counted: 0,
            past: Vec::new(),
            cut: 0,
            fast: false,
            held: 0,
            linked,
            waits: None,
        });
        self.plays(cx);
        if let Some(words) = trouble {
            self.say(move || words.s(), cx);
        }
    }

    /// The keyboard is wanted. `calls`: FinalTools' window is to be in front.
    fn reach_out(&mut self, calls: bool) {
        let mut reach = lock(&self.reach);
        reach.place = Place::of(reach.own);
        reach.since = Instant::now();
        if calls && reach.place.is_none() && reach.test.is_none() {
            self.remote.front();
        }
    }

    fn plays(&mut self, cx: &mut Context<Self>) {
        self.read_photos(cx);
        self.page = Page::Play;
        self.grows = true;
        if let Some(search) = &self.search {
            search.wait(true);
        }
        self.changed(cx);
    }

    /// Looks at the game that is played. It may stand by itself: the person went to another program, or pressed a trigger.
    fn watch(&mut self, cx: &mut Context<Self>) {
        self.watch_link(cx);
        let Some(session) = &mut self.session else {
            return;
        };
        let Some(play) = &session.play else { return };
        let trouble = play.trouble();
        let taken = play.taken();
        let now = play.now();
        let apart = now.apart.filter(|_| now.state == State::Stands);
        if self.page == Page::Play {
            if let Some(picture) = &now.picture {
                self.screen.show(picture.clone());
            }
            session.fast = now.fast;
            session.held = now.buttons;
            session.waits = now.waits;
            match now.state {
                State::Loads | State::Goes => {}
                State::Fails => {
                    let game = session.game;
                    return self.fails(game, now.trouble, cx);
                }
                State::Asks => {
                    let (game, then) = (session.game, Then::Play(session.from));
                    self.session = None;
                    if let Some(newer) = now.newer {
                        self.settle(game, newer, then, cx);
                    }
                    return;
                }
                State::Stands => {
                    let new = now.seconds - session.counted;
                    session.counted = now.seconds;
                    session.cut = now.past.len().saturating_sub(1);
                    session.past = now.past;
                    let last = session.past.last().cloned();
                    let game = session.game;
                    self.page = Page::Pause;
                    self.count(game, new, last, cx);
                    self.changed(cx);
                }
            }
        }
        if let Some(why) = apart {
            self.went_apart(why, cx);
        }
        if let Some(who) = taken {
            self.say(move || who.taken().s(), cx);
        }
        // After that: what could not be written down is what has to be read.
        if let Some(words) = trouble {
            self.say(move || words.s(), cx);
        }
    }

    /// Writes down that it was played.
    fn count(
        &mut self,
        game: usize,
        seconds: u64,
        last: Option<Arc<Picture>>,
        cx: &mut Context<Self>,
    ) {
        let now = when::now();
        let id = self.games[game].id.clone();
        let kept = self.kept.game(&id);
        kept.played = now;
        kept.seconds += seconds;
        self.games[game].played = now;
        if let Some(last) = last {
            self.faces.put((id, Face::Left), Some(last));
        }
        self.write(cx);
    }

    pub fn go_on(&mut self, cx: &mut Context<Self>) {
        let Some(session) = &mut self.session else {
            return;
        };
        let game = session.game;
        (self.spots, self.cases) = (false, false);
        match &session.play {
            Some(play) => {
                play.go(session.cut);
                self.reach_out(true);
                self.plays(cx);
            }
            None => self.begin(game, From::Left, cx),
        }
    }

    /// Ends the game, if there is one. All of it is written down after this, or it is said what could not be.
    fn end_session(&mut self) -> Option<Text> {
        let session = self.session.take()?;
        let play = session.play?;
        if self.page == Page::Play {
            // It stands because of this, and where is known only then.
            play.stand();
            let began = Instant::now();
            let mut now = play.now();
            while !matches!(now.state, State::Stands | State::Fails | State::Asks)
                && began.elapsed() < Duration::from_millis(400)
            {
                std::thread::sleep(Duration::from_millis(2));
                now = play.now();
            }
            if !matches!(now.state, State::Fails | State::Asks) {
                let id = self.games[session.game].id.clone();
                let kept = self.kept.game(&id);
                kept.played = when::now();
                kept.seconds += now.seconds.saturating_sub(session.counted);
                let _ = self.folder.write(&self.kept);
            }
        }
        play.end()
    }

    /// The person ends the game.
    pub fn leave(&mut self, cx: &mut Context<Self>) {
        let over = self.friends && self.session.as_ref().is_some_and(|s| s.linked);
        // What went wrong is said here, and then it is for the person to go.
        if self.let_go(cx) && over {
            self.back_to_es_de();
        }
    }

    /// Ends the game that is played, if there is one. False when something of it could not be written down.
    fn let_go(&mut self, cx: &mut Context<Self>) -> bool {
        let trouble = self.end_session();
        let done = trouble.is_none();
        self.page = self.home(Page::Wall);
        self.only = None;
        self.which = None;
        if let Some(games) = self.later.take() {
            self.take(games);
        }
        if self.done {
            self.greet(cx);
        }
        if let Some(words) = trouble {
            self.say(move || words.s(), cx);
        }
        self.grows = false;
        (self.spots, self.cases) = (false, false);
        self.goal.zoom = self.goal.zoom.min(1.);
        self.look.zoom = self.look.zoom.min(1.);
        self.turned = self.goal.zoom;
        if let Some(search) = &self.search {
            search.wait(false);
        }
        // What was given meanwhile.
        self.ask_console(cx);
        self.changed(cx);
        done
    }

    /// The spots of the game in the middle, before it begins.
    fn open_spots(&mut self, cx: &mut Context<Self>) {
        let Some(game) = self.game() else { return };
        let of = self.face(game, Face::Left);
        let left = self.faces.picture(&of);
        match &left {
            Some(left) => self.screen.show(left.clone()),
            // It is read now. Until then not that of another game.
            None => self.screen.clear(),
        }
        self.session = Some(Session {
            play: None,
            game,
            from: From::Left,
            counted: 0,
            past: left.into_iter().collect(),
            cut: 0,
            fast: false,
            held: 0,
            linked: false,
            waits: None,
        });
        (self.page, self.spots, self.grows, self.menu) = (Page::Pause, true, true, false);
        self.changed(cx);
    }

    pub fn cut(&mut self, at: usize, cx: &mut Context<Self>) {
        let Some(session) = &mut self.session else {
            return;
        };
        session.cut = at.min(session.past.len().saturating_sub(1));
        if let Some(picture) = session.past.get(session.cut) {
            self.screen.show(picture.clone());
        }
        cx.notify();
    }

    pub fn keep_spot(&mut self, cx: &mut Context<Self>) {
        let Some(session) = &self.session else { return };
        let (Some(play), Some(picture)) = (&session.play, session.past.get(session.cut)) else {
            return;
        };
        let id = self.games[session.game].id.clone();
        let new = NewSpot {
            spot: self.kept.game(&id).new_spot(when::now()),
            id,
            picture: picture.clone(),
        };
        let (number, news) = (new.spot.number, self.news.clone());
        play.keep_spot(session.cut, number, move |kept| {
            news.send(News::Spot(new, kept));
        });
        cx.notify();
    }

    /// Takes a spot whose files are on the disk to the others. The oldest goes only when that is written down. Whether it is.
    fn add_spot(&mut self, new: NewSpot) -> bool {
        let NewSpot { id, spot, picture } = new;
        let game = self.kept.game(&id);
        let before = game.spots.clone();
        let gone = game.add_spot(spot);
        if self.folder.write(&self.kept).is_err() {
            self.kept.game(&id).spots = before;
            self.folder.forget_spot(&id, spot.number);
            return false;
        }
        if let Some(gone) = gone {
            self.folder.forget_spot(&id, gone);
            self.faces.forget(&(id.clone(), Face::Spot(gone)));
        }
        self.faces.put((id, Face::Spot(spot.number)), Some(picture));
        true
    }

    pub fn forget_spot(&mut self, number: u32, cx: &mut Context<Self>) {
        let Some(game) = self.game() else { return };
        let id = self.games[game].id.clone();
        let spots = &mut self.kept.game(&id).spots;
        let before = spots.clone();
        spots.retain(|s| s.number != number);
        if self.write(cx) {
            self.folder.forget_spot(&id, number);
            self.faces.forget(&(id, Face::Spot(number)));
        } else {
            self.kept.game(&id).spots = before;
        }
        cx.notify();
    }

    pub fn set_cover(&mut self, cx: &mut Context<Self>) {
        let Some(session) = &self.session else { return };
        let Some(picture) = session.past.get(session.cut).cloned() else {
            return;
        };
        let id = self.games[session.game].id.clone();
        if self.folder.put_face(&id, Face::Cover, &picture).is_err() {
            return self.say(
                || {
                    tr!(
                        "没能换封面，磁盘可能满了或不能写入",
                        "Couldn’t change the cover. The disk may be full or read-only"
                    )
                },
                cx,
            );
        }
        self.faces.put((id, Face::Cover), Some(picture));
        self.say(|| tr!("已设为封面", "Cover changed"), cx);
    }

    /// From the beginning. Where it was left is kept as a spot, for whoever did not mean it.
    pub fn start_over(&mut self, cx: &mut Context<Self>) {
        let Some(game) = self.game() else { return };
        // If it is played now, where it is comes to the disk with this.
        if let Some(words) = self.end_session() {
            self.leave(cx);
            return self.say(move || words.s(), cx);
        }
        let Some(kept) = self.keep_left(game, NOT_OVER, cx) else {
            return;
        };
        self.begin(game, From::Start, cx);
        if kept {
            self.say(
                || {
                    tr!(
                        "已从头开始，原来的进度在「存档」里",
                        "Started over. Your old progress is in Saves"
                    )
                },
                cx,
            );
        }
    }

    /// Before the game is switched on: where it was left becomes a spot. Whether there was something to keep. None when it could not
    /// be kept; then the person is at the wall and was told so: that it could not be read, or not be written.
    fn keep_left(
        &mut self,
        game: usize,
        [unread, unkept]: [Text; 2],
        cx: &mut Context<Self>,
    ) -> Option<bool> {
        let id = self.games[game].id.clone();
        let broken = io::ErrorKind::InvalidData;
        let left = match self.folder.left(&id) {
            Ok(Some(moment)) => match fits(&self.order(game, From::Start), &moment) {
                Ok(true) => Ok(Some(moment)),
                Ok(false) => Err(broken.into()),
                Err(words) => {
                    self.fails(game, Some(words), cx);
                    return None;
                }
            },
            left => left,
        };
        // What the game cannot go to is no spot, and none goes for it. It stays beside the others.
        let left = left.or_else(|e| match e.kind() == broken {
            true => self.folder.put_left_aside(&id).map(|()| None),
            false => Err(e),
        });
        let Ok(left) = left else {
            self.leave(cx);
            self.say(move || unread.s(), cx);
            return None;
        };
        let kept = left.is_some();
        if let Some(moment) = left {
            // Without its own picture it has another one. The moment is what counts.
            let own = [Face::Left, Face::Cover];
            let picture = own.iter().find_map(|f| self.folder.face(&id, *f));
            let new = NewSpot {
                spot: self.kept.game(&id).new_spot(self.games[game].played),
                picture: picture.map_or(self.dusk.clone(), Arc::new),
                id,
            };
            let number = new.spot.number;
            let put = self.folder.put_spot(&new.id, number, &moment, &new.picture);
            if put.is_err() || !self.add_spot(new) {
                self.leave(cx);
                self.say(move || unkept.s(), cx);
                return None;
            }
        }
        Some(kept)
    }

    pub fn loud(&mut self, volume: u8, cx: &mut Context<Self>) {
        self.kept.volume = Some(volume);
        if let Some(play) = self.session.as_ref().and_then(|s| s.play.as_ref()) {
            play.loud(volume);
        }
        cx.notify();
    }

    fn open_cases(&mut self, cx: &mut Context<Self>) {
        (self.spots, self.cases) = (false, !self.cases);
        self.read_photos(cx);
        self.changed(cx);
    }

    fn set_case(&mut self, case: Case, cx: &mut Context<Self>) {
        if case == self.kept.case() {
            return;
        }
        self.kept.case = Some(case);
        self.read_photos(cx);
        self.write(cx);
        cx.notify();
    }

    /// They are only read by those who want them.
    fn read_photos(&mut self, cx: &mut Context<Self>) {
        if self.photos.are_read() || !self.cases && self.kept.case() != Case::Photo {
            return;
        }
        let photos = self.photos.clone();
        let read = cx.background_spawn(async move { photos.read() });
        self.photos_read = cx.spawn(async move |board, cx| {
            read.await;
            let _ = board.update(cx, |_, cx| cx.notify());
        });
    }

    // ---- keys

    fn open_keys(&mut self, cx: &mut Context<Self>) {
        self.before = self.page;
        self.menu = false;
        self.page = Page::Keys;
        self.said = None;
        self.asks = Asks {
            pad: self.asks.pad,
            ..Asks::default()
        };
        self.reach_out(true);
        self.changed(cx);
    }

    fn close_keys(&mut self, cx: &mut Context<Self>) {
        self.page = self.before;
        self.asks.ask = None;
        self.changed(cx);
    }

    fn keys(&self) -> Keys {
        let reach = lock(&self.reach);
        if self.asks.pad {
            reach.hands.pad
        } else {
            reach.hands.keyboard
        }
    }

    fn set_keys(&mut self, keys: Keys, cx: &mut Context<Self>) {
        let none = Default::default();
        if self.asks.pad {
            lock(&self.reach).hands.pad = keys;
            self.kept.pad = keys.chosen(&Keys::pad(&none));
        } else {
            lock(&self.reach).hands.keyboard = keys;
            self.kept.keys = keys.chosen(&Keys::keyboard(&none));
        }
        self.write(cx);
        cx.notify();
    }

    fn reset_keys(&mut self, cx: &mut Context<Self>) {
        self.asks.ask = None;
        let none = Default::default();
        let own = if self.asks.pad {
            Keys::pad(&none)
        } else {
            Keys::keyboard(&none)
        };
        self.set_keys(own, cx);
    }

    fn take_key(&mut self, key: u32, cx: &mut Context<Self>) {
        if let Some(button) = self.asks.ask.take() {
            let mut keys = self.keys();
            keys.set(button, key);
            self.set_keys(keys, cx);
        }
    }

    /// Asks the pads, and the keyboard for a button that wants another key; not while a game is played, which does so itself. How
    /// long until the next time.
    fn ask_hands(&mut self, cx: &mut Context<Self>) -> Duration {
        const SOON: Duration = Duration::from_millis(16);
        const LATER: Duration = Duration::from_millis(500);
        if self.page == Page::Play || self.test {
            return LATER;
        }
        let own = lock(&self.reach).own;
        if Place::of(own).is_none() {
            return LATER;
        }
        let down = self.pads.0.down();
        let new = down.unwrap_or(0) & !self.pads.1;
        self.pads.1 = down.unwrap_or(0);
        if self.page == Page::Keys && self.asks.ask.is_some() {
            let key = match self.asks.pad {
                true => (new != 0).then(|| 1 << new.trailing_zeros()),
                false => pressed(),
            };
            match key {
                Some(key) if self.asks.free || self.asks.pad => self.take_key(key, cx),
                Some(_) => {}
                None => self.asks.free = true,
            }
            return SOON;
        }
        const NAMES: [(u32, &str); 8] = [
            (0x1, "up"),
            (0x2, "down"),
            (0x4, "left"),
            (0x8, "right"),
            (0x1000, "enter"),
            (0x2000, "escape"),
            (0x10, "enter"),
            (0x4000, "spots"),
        ];
        // A direction that is held goes on.
        const FIRST: Duration = Duration::from_millis(380);
        const NEXT: Duration = Duration::from_millis(90);
        let mut told = new;
        if new & 0xf != 0 {
            self.pads.2 = Some(Instant::now() + FIRST);
        } else if self.pads.1 & 0xf == 0 {
            self.pads.2 = None;
        } else if self.pads.2.is_some_and(|at| at <= Instant::now()) {
            self.pads.2 = Some(Instant::now() + NEXT);
            told |= self.pads.1 & 0xf;
        }
        for (bit, name) in NAMES {
            if told & bit != 0 {
                self.key(name, false, cx);
            }
        }
        if down.is_some() || self.page == Page::Keys {
            SOON
        } else {
            LATER
        }
    }

    pub fn event(&mut self, event: &Event, cx: &mut Context<Self>) {
        match event {
            Event::Key {
                key,
                ctrl,
                alt: false,
                win: false,
                ..
            } => self.key(key, *ctrl, cx),
            // Enter with words in the box, and the one that opened the panel, which has none.
            Event::Entered { text } if !text.trim().is_empty() => {
                self.typed(text, cx);
                self.key("enter", false, cx);
            }
            _ => {}
        }
    }

    fn key(&mut self, key: &str, ctrl: bool, cx: &mut Context<Self>) {
        if ctrl && self.page != Page::Wall {
            return;
        }
        match self.page {
            Page::Wall => self.key_wall(key, cx),
            Page::Results => self.key_results(key, cx),
            Page::Play => {
                if key == "escape" {
                    if let Some(play) = self.session.as_ref().and_then(|s| s.play.as_ref()) {
                        play.stand();
                    }
                }
            }
            Page::Pause => self.key_pause(key, cx),
            Page::Keys => {
                if key == "escape" && self.asks.ask.take().is_none() {
                    self.close_keys(cx);
                }
                cx.notify();
            }
            Page::Consoles => self.key_consoles(key, cx),
            Page::Sort => self.key_sort(key, cx),
            Page::Needs => self.key_needs(key, cx),
            Page::Link => self.key_link(key, cx),
            Page::Which => self.key_which(key, cx),
            Page::Friends => self.key_friends(key, cx),
        }
    }

    fn key_wall(&mut self, key: &str, cx: &mut Context<Self>) {
        if self.menu {
            if matches!(key, "escape" | "backspace") {
                self.menu = false;
                self.changed(cx);
            }
            return;
        }
        let (right, down) = match key {
            "left" => (-1, 0),
            "right" => (1, 0),
            "up" => (0, -1),
            "down" => (0, 1),
            "enter" if self.games.is_empty() => return self.choose(false, cx),
            "enter" => return self.play(From::Left, cx),
            "escape" | "backspace" => {
                return if self.goal.zoom != 1. {
                    self.zoom(1., cx);
                };
            }
            "pageup" | "=" | "+" => return self.zoom(self.goal.zoom * 1.25, cx),
            "pagedown" | "-" => return self.zoom(self.goal.zoom * 0.8, cx),
            "spots" if self.game().is_some_and(|g| self.count_spots(g) > 0) => {
                return self.open_spots(cx);
            }
            _ => return,
        };
        let next = self.at.and_then(|at| self.wall.beside(at, right, down));
        if next.is_some() {
            self.at = next;
            self.rest();
        }
        cx.notify();
    }

    fn count_spots(&self, game: usize) -> usize {
        let kept = self.kept.games.get(&*self.games[game].id);
        kept.map_or(0, |k| k.spots.len())
    }

    fn key_results(&mut self, key: &str, cx: &mut Context<Self>) {
        let step = match key {
            "left" => -1,
            "right" => 1,
            "up" => -(pages::ACROSS as isize),
            "down" => pages::ACROSS as isize,
            "enter" => return self.play(From::Left, cx),
            "escape" | "backspace" if self.only.is_some() => return self.open_consoles(cx),
            _ => return,
        };
        let next = self.picked as isize + step;
        if (0..self.matches.len() as isize).contains(&next) {
            self.picked = next as usize;
        }
        cx.notify();
    }

    fn key_pause(&mut self, key: &str, cx: &mut Context<Self>) {
        let cut = self.session.as_ref().map_or(0, |s| s.cut);
        let linked = self.session.as_ref().is_some_and(|s| s.linked);
        match key {
            "spots" if linked => {}
            "escape" | "left" | "right" if self.cases => {
                let at = Case::ALL.iter().position(|c| *c == self.kept.case());
                let at = at.unwrap_or(0) as isize;
                let to = match key {
                    "left" => at - 1,
                    "right" => at + 1,
                    _ => return self.open_cases(cx),
                };
                if let Some(case) = usize::try_from(to).ok().and_then(|to| Case::ALL.get(to)) {
                    self.set_case(*case, cx);
                }
            }
            "escape" if self.spots && self.session.as_ref().is_some_and(|s| s.play.is_some()) => {
                (self.spots, self.cases) = (false, false);
                self.changed(cx);
            }
            "escape" => self.leave(cx),
            "enter" => self.go_on(cx),
            "left" if !self.spots => self.cut(cut.saturating_sub(1), cx),
            "right" if !self.spots => self.cut(cut + 1, cx),
            "spots" => {
                (self.spots, self.cases) = (!self.spots, false);
                self.changed(cx);
            }
            _ => {}
        }
    }

    // ---- time

    /// Goes on with all that moves. Whether something still does.
    fn step(&mut self, still: bool) -> bool {
        let now = Instant::now();
        let last = self.frame.replace(now);
        let time = last.map_or(0.016, |l| (now - l).as_secs_f32().min(0.05));
        let far = (self.goal.x - self.look.x).hypot(self.goal.y - self.look.y);
        let part = 1. - (-time * GLIDE).exp();
        if still || far < 0.15 {
            (self.look.x, self.look.y) = (self.goal.x, self.goal.y);
        } else if self.hold.is_none() {
            self.look.x += (self.goal.x - self.look.x) * part;
            self.look.y += (self.goal.y - self.look.y) * part;
        }
        let ratio = self.goal.zoom / self.look.zoom;
        if still || (ratio - 1.).abs() < 0.0015 {
            self.look.zoom = self.goal.zoom;
        } else {
            self.look.zoom *= ratio.powf(1. - (-time * ZOOM).exp());
        }
        let to = if self.grows { 1. } else { 0. };
        let step = if still { 1. } else { time / GROWS };
        self.grown += (to - self.grown).clamp(-step, step);
        self.cased = (self.cased + step).min(1.);
        if self.grown == 0. {
            self.shown = self.kept.case();
            self.cased = 1.;
        } else if self.cased == 1. && self.shown != self.kept.case() {
            (self.was, self.shown) = (self.shown, self.kept.case());
            self.cased = if still { 1. } else { 0. };
        }
        let grows = self.grown != to || self.cased < 1.;
        let moves = self.look != self.goal && self.hold.is_none() || grows;
        if !moves {
            self.frame = None;
        }
        moves
    }

    /// Reads the pictures that were seen to be missing.
    fn read_faces(&mut self, cx: &mut Context<Self>) {
        let wanted = self.faces.wanted();
        if wanted.is_empty() {
            return;
        }
        let folder = self.folder.clone();
        let read = cx.background_spawn(async move {
            let read = |of: faces::Of| {
                let picture = folder.face(&of.0, of.1).map(Arc::new);
                (of, picture)
            };
            wanted.into_iter().map(read).collect::<Vec<_>>()
        });
        cx.spawn(async move |board, cx| {
            let read = read.await;
            let _ = board.update(cx, |board, cx| {
                for (of, picture) in read {
                    // A cover may have been made meanwhile.
                    if picture.is_some() {
                        board.faces.put(of, picture);
                    }
                }
                board.show_left();
                cx.notify();
            });
        })
        .detach();
    }

    /// The spots of a game are looked at before it begins, and only now there is the picture of where it was left.
    fn show_left(&mut self) {
        let Some(session) = &self.session else { return };
        if session.play.is_some() || !session.past.is_empty() {
            return;
        }
        let of = self.face(session.game, Face::Left);
        if let Some(left) = self.faces.picture(&of) {
            self.screen.show(left.clone());
            if let Some(session) = &mut self.session {
                session.past = vec![left];
            }
        }
    }

    /// What is over the picture of the game: how many faces it has besides its cover.
    fn others(&self, game: usize) -> Vec<Face> {
        let game = &self.games[game];
        let mut all = Vec::new();
        if game.played > 0 && !game.is_away() {
            all.push(Face::Left);
        }
        let kept = self.kept.games.get(&*game.id);
        let spots: BTreeSet<u32> = kept
            .iter()
            .flat_map(|k| k.spots.iter().map(|s| s.number))
            .collect();
        all.extend(spots.last().map(|n| Face::Spot(*n)));
        all
    }
}

fn starting(name: &str, deck: bool) -> String {
    match deck {
        true => trf!(
            "正在打开「{name}」。EmuDeck 可能会先同步存档，要等一会儿",
            "Opening “{name}”. EmuDeck may sync your saves first"
        ),
        false => trf!("正在打开「{name}」…", "Opening “{name}”…"),
    }
}

/// News that is there already, for when nobody waits for more.
fn at_once(mail: &Mail<News>) -> Option<News> {
    use std::future::Future;
    use std::task::{Context, Poll, Waker};
    let next = std::pin::pin!(mail.next());
    match next.poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(news) => Some(news),
        Poll::Pending => None,
    }
}

fn lock(reach: &Shared) -> std::sync::MutexGuard<'_, Reach> {
    reach
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
