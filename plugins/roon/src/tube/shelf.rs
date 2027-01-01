//! YouTube Music as a server's browser: lists that are opened one after the other, in each session by itself, and what can
//! be done with what is in them. It answers as [`crate::browse`] reads, so the search and the window are the same for both.

use std::collections::HashMap;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

use lang::{tr, trf};
use serde_json::{json, Value};

use super::api::{tracks, Client, Found, Kind, Link, List, Wrong};
use super::deck::Track;
use super::guess::{About, Guess, Pick};
use super::taste::{Musician, Sort};
use super::Heard;
use crate::browse::Act;
use crate::finder::Opening;
use crate::link::Input;
use crate::lock;

/// Searched for, it is the person's own lists. Nobody can type it.
pub const LIBRARY: &str = "\u{0}library";

/// The person left before we entered the item. The finder can still use the parent.
pub const CANCELLED: &str = "cancelled";

/// Searched for, with a number after it, it is songs that the person may like. See [`Guess::list`].
pub const GUESS: &str = "\u{0}guess ";

/// Searched for, it is what is known of what the person likes to hear. See [`Guess::about`].
pub const TASTE: &str = "\u{0}taste";

/// Searched for, with the id of a list after it, it is what is in that list, wherever it was found. A list is known by it.
pub const LIST: &str = "\u{0}list ";

/// Of its headings, those with songs that can be put right.
pub const HEARTS: &str = "hearts";
pub const NEVERS: &str = "nevers";
const MUSICIANS: &str = "musicians";
const GENRES: &str = "genres";

/// The heading over what Claude chose.
pub const CLAUDE: &str = "claude";

/// What is shown for a heading. What is under it is told by its name here, which is the same in every language.
pub fn heading(under: &str) -> &str {
    match under {
        HEARTS => tr!("喜欢的歌", "Favorite songs"),
        NEVERS => tr!("不再推荐的歌", "Songs not recommended"),
        MUSICIANS => tr!("常听的歌手", "Artists you play often"),
        GENRES => tr!("常听的曲风", "Genres you play often"),
        CLAUDE => tr!("Claude 为你挑的", "Picked for you by Claude"),
        "near" => tr!("合口味", "To your taste"),
        "bridge" => tr!("跨出一步", "One step further"),
        "new" => tr!("开新坑", "Something new"),
        other => other,
    }
}

/// What there is to search for, as the server would call it.
const KINDS: [(&str, Kind); 5] = [
    ("Tracks", Kind::Song),
    ("Videos", Kind::Video),
    ("Albums", Kind::Album),
    ("Artists", Kind::Artist),
    ("Playlists", Kind::Playlist),
];

#[derive(Clone)]
enum Node {
    /// All of a kind that is found with these words.
    Group(&'static str, Kind, String),
    Track(Track),
    /// One that may be liked, with the reason.
    Pick(Pick),
    List(List),
    /// Songs that are here already, with the id of their genre and what to call it.
    Songs(String, String, Vec<Track>),
    /// One with a heading over it, which those with the same share.
    Under(&'static str, Box<Node>),
    /// All songs of the list it is in, which is called this.
    Whole(&'static str, Arc<Vec<Track>>),
    Does(&'static str, Act, Arc<Vec<Track>>),
}

impl Node {
    fn told(&self, key: String) -> Value {
        let (count, own);
        if let Node::Under(words, node) = self {
            let mut told = node.told(key);
            told["under"] = json!(words);
            return told;
        }
        if let Node::Pick(pick) = self {
            let mut told = Node::Track(pick.track.clone()).told(key);
            told["why"] = json!(pick.why.text());
            return told;
        }
        let (title, subtitle, image, hint) = match self {
            // How many there are is not known before it is opened.
            Node::Group(name, ..) => (*name, "1 Results", None, "list"),
            Node::Track(track) => {
                // One with nothing here would be a word of the server's own.
                own = (track.title(), track.artist());
                let by = match own.1.as_str() {
                    "" => "YouTube",
                    artist => artist,
                };
                (own.0.as_str(), by, track.image.as_ref(), "action_list")
            }
            Node::List(list) => {
                let of = (list.title.as_str(), list.subtitle.as_str());
                (of.0, of.1, list.image.as_ref(), "list")
            }
            Node::Songs(_, name, songs) => {
                count = format!("{} Tracks", songs.len());
                let image = songs.iter().find_map(|s| s.image.as_ref());
                (name.as_str(), count.as_str(), image, "list")
            }
            Node::Under(..) | Node::Pick(_) => ("", "", None, ""),
            Node::Whole(name, _) => (*name, "", None, "action_list"),
            Node::Does(name, ..) => (*name, "", None, "action"),
        };
        // What these are called is another thing in each language.
        let same = match self {
            Node::Track(track) => Some(track.id.clone()),
            Node::List(list) => Some(format!("{LIST}{}", list.id)),
            Node::Songs(id, ..) => Some(format!("genre {id}")),
            _ => None,
        };
        json!({
            "title": title, "subtitle": subtitle, "image_key": image, "hint": hint, "item_key": key, "same": same,
        })
    }
}

/// So many of [`acts`] can be done with a whole list, which are the first.
const OF_ALL: usize = 5;

/// What can be done with these.
fn acts(tracks: Arc<Vec<Track>>) -> Vec<Node> {
    let all = [
        ("Play Now", Act::Now),
        ("Shuffle", Act::Shuffle),
        ("Add Next", Act::Next),
        ("Queue", Act::Queue),
        ("Start Radio", Act::Radio),
        ("Love", Act::Love),
        ("Unlove", Act::Unlove),
        ("Never Offer", Act::Never),
        ("Offer Again", Act::Allow),
        ("Save To", Act::Save),
    ];
    let one = |(name, act)| Node::Does(name, act, tracks.clone());
    all.into_iter().map(one).collect()
}

fn nodes(found: Vec<Found>) -> Vec<Node> {
    let node = |f| match f {
        Found::Track(track) => Node::Track(track),
        Found::List(list) => Node::List(list),
    };
    found.into_iter().map(node).collect()
}

/// All of them as they are played one after the other. What Claude chose begins with the best. Else the sorts are spread over it, or the new ones would all come last.
fn mixed(picks: &[Pick]) -> Vec<Track> {
    if picks.iter().any(|p| p.by_claude) {
        return picks.iter().map(|p| p.track.clone()).collect();
    }
    let mut all: Vec<(f64, &Pick)> = Vec::new();
    for sort in Sort::ALL {
        let own: Vec<&Pick> = picks.iter().filter(|p| p.sort == sort).collect();
        let count = own.len() as f64;
        let at = |n: usize| (n as f64 + 0.5) / count;
        all.extend(own.into_iter().enumerate().map(|(n, p)| (at(n), p)));
    }
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    all.into_iter().map(|(_, p)| p.track.clone()).collect()
}

/// What is known of the person, under its headings.
fn known(about: About) -> Vec<Node> {
    let under = |words, nodes: Vec<Node>| {
        let nodes = nodes.into_iter();
        nodes.map(move |node| Node::Under(words, Box::new(node)))
    };
    let musician = |m: Musician| {
        let mut words = Vec::new();
        if m.heard > 0 {
            words.push(trf!(zh: ("听过 {} 首", m.heard), en: ("{} played", lang::count(m.heard, "song", "songs"))));
        }
        if m.loved > 0 {
            words.push(trf!(zh: ("喜欢 {} 首", m.loved), en: ("{}", lang::count(m.loved, "favorite", "favorites"))));
        }
        Some(Node::List(List {
            kind: Kind::Artist,
            id: m.id?,
            title: m.name,
            subtitle: words.join(" · "),
            image: m.image,
        }))
    };
    let songs = |tracks: Vec<Track>| tracks.into_iter().map(Node::Track).collect();
    let musicians = about.musicians.into_iter().filter_map(musician).collect();
    let genres = about.genres.into_iter();
    let genres = genres
        .map(|(id, name, songs)| Node::Songs(id, name, songs))
        .collect();
    under(HEARTS, songs(about.hearts))
        .chain(under(MUSICIANS, musicians))
        .chain(under(GENRES, genres))
        .chain(under(NEVERS, songs(about.nevers)))
        .collect()
}

#[derive(Default)]
struct Session {
    /// Each with a number that none before it had, so that the key of an item is good for its own list only.
    open: Vec<(Vec<Node>, u64)>,
    lists: u64,
}

impl Session {
    fn enter(&mut self, nodes: Vec<Node>) {
        self.lists += 1;
        self.open.push((nodes, self.lists));
    }

    fn about(&self) -> Option<Value> {
        let (nodes, _) = self.open.last()?;
        Some(json!({"level": self.open.len() - 1, "count": nodes.len()}))
    }

    fn load(&self, body: &Value) -> Option<Value> {
        let (nodes, number) = self.open.last()?;
        if body["level"].as_u64()? as usize + 1 != self.open.len() {
            return None;
        }
        let number_of = |name: &str| Some(body[name].as_u64()? as usize);
        let (from, count) = (number_of("offset")?, number_of("count")?);
        let part = nodes.iter().enumerate().skip(from).take(count);
        let part: Vec<Value> = part
            .map(|(n, node)| node.told(format!("{number}:{n}")))
            .collect();
        Some(json!({"list": self.about()?, "items": part}))
    }

    fn picked(&self, key: &str) -> Option<Node> {
        let (nodes, number) = self.open.last()?;
        let (of, at) = key.split_once(':')?;
        (of.parse() == Ok(*number)).then_some(())?;
        match nodes.get(at.parse::<usize>().ok()?).cloned()? {
            Node::Under(_, node) => Some(*node),
            node => Some(node),
        }
    }
}

#[derive(Clone)]
pub struct Shelf {
    client: Client,
    guess: Arc<Guess>,
    /// To the thread that plays.
    back: Sender<Input>,
    sessions: Arc<Mutex<HashMap<String, Arc<Mutex<Session>>>>>,
}

impl Shelf {
    pub fn new(client: Client, guess: Arc<Guess>, back: Sender<Input>) -> Shelf {
        Shelf {
            client,
            guess,
            back,
            sessions: Arc::default(),
        }
    }

    /// Answers a request to the browser, on a thread of its own: it may take as long as the internet does.
    pub fn call(
        &self,
        method: &'static str,
        body: Value,
        answer: Sender<Value>,
        opening: Option<Opening>,
    ) {
        let own = self.clone();
        std::thread::spawn(move || {
            let wanted = || opening.as_ref().is_none_or(Opening::wanted);
            if let Some(done) = own.answer(method, &body, &wanted) {
                let _ = answer.send(done);
            }
        });
    }

    fn answer(&self, method: &str, body: &Value, wanted: &dyn Fn() -> bool) -> Option<Value> {
        let name = body["multi_session_key"].as_str()?;
        let session = lock(&self.sessions).entry(name.into()).or_default().clone();
        let mut session = lock(&session);
        let reply = match method {
            "browse" if wanted() => self.browse(&mut session, body, wanted),
            "load" => session.load(body),
            _ => None,
        };
        // Only opening an item leaves the session intact on cancellation. A search
        // or a pop may already have removed lists by the time we notice.
        reply.or_else(|| {
            (method == "browse"
                && body["input"].is_null()
                && body["pop_levels"].is_null()
                && body["item_key"].is_string()
                && !wanted())
            .then(|| json!({"action": CANCELLED}))
        })
    }

    fn browse(
        &self,
        session: &mut Session,
        body: &Value,
        wanted: &dyn Fn() -> bool,
    ) -> Option<Value> {
        let found = if let Some(text) = body["input"].as_str() {
            session.open.clear();
            self.search(text, wanted)
        } else if let Some(levels) = body["pop_levels"].as_u64() {
            let left = session.open.len().checked_sub(levels as usize)?;
            session.open.truncate(left);
            let (nodes, _) = session.open.pop()?;
            Ok(nodes)
        } else {
            match session.picked(body["item_key"].as_str()?)? {
                Node::Does(_, act, tracks) => {
                    let _ = self.back.send(Input::Tube(Heard::Do(act, tracks)));
                    return Some(json!({"action": "none"}));
                }
                Node::Group(_, kind, text) => self.client.search(kind, &text).map(nodes),
                Node::List(list) => self.list(&list.id, list.kind, wanted),
                Node::Track(track) | Node::Pick(Pick { track, .. }) => {
                    let _ = self.back.send(Input::Tube(Heard::Soon(track.clone())));
                    let mut acts = acts(Arc::new(vec![track]));
                    acts.retain(|a| !matches!(a, Node::Does(_, Act::Shuffle, _)));
                    Ok(acts)
                }
                Node::Whole(_, tracks) => {
                    let mut acts = acts(tracks);
                    // The others are of one song.
                    acts.truncate(OF_ALL);
                    Ok(acts)
                }
                Node::Songs(.., songs) => {
                    let whole = Node::Whole("Play Playlist", Arc::new(songs.clone()));
                    let songs = songs.into_iter().map(Node::Track);
                    Ok(std::iter::once(whole).chain(songs).collect())
                }
                Node::Under(..) => return None,
            }
        };
        match found {
            Ok(nodes) if wanted() => {
                session.enter(nodes);
                Some(json!({"action": "list", "list": session.about()?}))
            }
            Ok(_) | Err(Wrong::Silent) => None,
            Err(Wrong::SignedOut) => {
                let _ = self.back.send(Input::Tube(Heard::SignedOut));
                None
            }
            Err(Wrong::Busy) => {
                let _ = self.back.send(Input::Tube(Heard::Busy));
                None
            }
        }
    }

    fn search(&self, text: &str, wanted: &dyn Fn() -> bool) -> Result<Vec<Node>, Wrong> {
        if text == LIBRARY {
            return self.client.library(wanted).map(nodes);
        }
        if let Some(number) = text.strip_prefix(GUESS) {
            let picks = self.guess.list(number.parse().unwrap_or(0), &self.client)?;
            let whole = Node::Whole("Play Playlist", Arc::new(mixed(&picks)));
            let pick = |p: Pick| {
                let words = if p.by_claude {
                    CLAUDE
                } else {
                    p.sort.heading()
                };
                Node::Under(words, Box::new(Node::Pick(p)))
            };
            let picks = picks.into_iter().map(pick);
            return Ok(std::iter::once(whole).chain(picks).collect());
        }
        if text == TASTE {
            self.guess.name_genres(&self.client);
            return Ok(known(self.guess.about()));
        }
        if let Some(id) = text.strip_prefix(LIST) {
            return self.list(id, Kind::of(id), wanted);
        }
        let Some(link) = Link::read(text) else {
            let group = |(name, kind)| Node::Group(name, kind, text.into());
            return Ok(KINDS.map(group).into());
        };
        let mut found = Vec::new();
        if let Some(song) = link.song {
            found.push(Node::Track(self.client.song(&song)?));
        }
        if let Some(list) = link.list {
            let id = format!("VL{list}");
            let (title, songs) = self.client.list(&id)?;
            let image = songs.iter().find_map(|s| match s {
                Found::Track(track) => track.image.clone(),
                Found::List(_) => None,
            });
            found.push(Node::List(List {
                kind: Kind::Playlist,
                id,
                title,
                subtitle: format!("{} Tracks", songs.len()),
                image,
            }));
        }
        Ok(found)
    }

    fn list(&self, id: &str, kind: Kind, wanted: &dyn Fn() -> bool) -> Result<Vec<Node>, Wrong> {
        let (_, found) = self.client.list_while(id, wanted)?;
        let songs = tracks(found.clone());
        let name = match kind {
            Kind::Album => "Play Album",
            Kind::Artist => "Play Artist",
            _ => "Play Playlist",
        };
        let whole = (!songs.is_empty()).then(|| Node::Whole(name, Arc::new(songs)));
        Ok(whole.into_iter().chain(nodes(found)).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::super::api::tests::line;
    use super::super::api::{Ask, Fetch};
    use super::*;
    use crate::finder::{Entry, Finder, Section};
    use std::sync::mpsc::{channel, Receiver};
    use std::time::{Duration, Instant};

    fn site(ask: &Ask) -> Option<(u32, Vec<u8>)> {
        let body: Value = serde_json::from_slice(ask.body.as_ref()?).ok()?;
        let song = |id, title| line(id, title, &[("林夜", "")], "3:00");
        let list = |id: &str| {
            let runs = json!({"runs": [{"text": "夜里听"}]});
            json!({"musicTwoRowItemRenderer": {
                "title": runs, "navigationEndpoint": {"browseEndpoint": {"browseId": id}}}})
        };
        let answer = if ask.url.contains("/search") {
            // One of each, of which only one is of the kind that is asked for.
            json!([song("aaaaaaaaaaa", "月光"), list("VLPL1")])
        } else if body["browseId"] == "FEmusic_liked_playlists" {
            json!([list("VLLM")])
        } else {
            json!({"musicPlaylistShelfRenderer": [song("aaaaaaaaaaa", "月光"), song("bbbbbbbbbbb", "潮汐")]})
        };
        Some((200, answer.to_string().into_bytes()))
    }

    /// It has no file to read, and none that could be written.
    fn guess() -> Arc<Guess> {
        Arc::new(Guess::new("no folder/taste.bin".into()))
    }

    fn test() -> (Finder, Receiver<(Act, usize)>) {
        let (orders, inputs) = channel();
        let (say, done) = channel();
        let fetch: Fetch = Arc::new(site);
        let shelf = Shelf::new(Client::new(fetch, None), guess(), orders.clone());
        std::thread::spawn(move || {
            for input in inputs {
                match input {
                    Input::Call {
                        method,
                        body,
                        answer,
                        opening,
                    } => shelf.call(method, body, answer, opening),
                    Input::Tube(Heard::Do(act, tracks)) => say.send((act, tracks.len())).unwrap(),
                    _ => {}
                }
            }
        });
        (Finder::new(orders, Arc::new(|| ())), done)
    }

    fn until<T>(mut is: impl FnMut() -> Option<T>) -> T {
        let by = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(is) = is() {
                return is;
            }
            assert!(Instant::now() < by);
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn found(finder: &Finder) -> Arc<Vec<Section>> {
        until(|| finder.found().filter(|f| !f.busy)).sections
    }

    fn opened(finder: &Finder) -> Arc<Vec<Entry>> {
        until(|| finder.opened().filter(|o| !o.busy)).entries
    }

    #[test]
    fn closing_during_a_library_fetch_releases_the_session_for_a_fresh_browse() {
        use super::super::OUTPUT;
        use std::sync::atomic::{AtomicUsize, Ordering};

        let (orders, inputs) = channel();
        let finder = Finder::new(orders.clone(), Arc::new(|| ()));
        let own = finder.clone();
        let calls = Arc::new(AtomicUsize::new(0));
        let count = calls.clone();
        let fetch: Fetch = Arc::new(move |ask| {
            if count.fetch_add(1, Ordering::SeqCst) == 0 {
                assert!(own.back());
                own.library(OUTPUT);
                let page = json!({"gridRenderer":{"nextContinuationData":{"continuation":"old"}}});
                return Some((200, page.to_string().into_bytes()));
            }
            site(ask)
        });
        let shelf = Shelf::new(Client::new(fetch, None), guess(), orders);
        let dispatch = |expected| {
            let Input::Call {
                method,
                body,
                answer,
                opening,
            } = inputs.recv_timeout(Duration::from_secs(10)).unwrap()
            else {
                panic!()
            };
            assert_eq!(method, expected);
            shelf.call(method, body, answer, opening);
        };
        finder.library(OUTPUT);
        dispatch("browse");
        dispatch("browse");
        dispatch("load");
        assert_eq!(opened(&finder)[0].title, "夜里听");
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn a_queued_library_browse_cannot_replace_a_newer_list() {
        let (orders, inputs) = channel();
        let finder = Finder::new(orders.clone(), Arc::new(|| ()));
        let shelf = Shelf::new(Client::new(Arc::new(site), None), guess(), orders);
        finder.library(super::super::OUTPUT);
        let Input::Call {
            method,
            body,
            answer,
            opening,
        } = inputs.recv_timeout(Duration::from_secs(10)).unwrap()
        else {
            panic!()
        };
        finder.forget();
        let fresh = json!({"multi_session_key":body["multi_session_key"],"input":"new"});
        assert!(shelf.answer("browse", &fresh, &|| true).is_some());
        let (reply, received) = channel();
        shelf.call(method, body, reply, opening);
        assert_eq!(
            received.recv_timeout(Duration::from_secs(10)),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
        );
        drop(answer);
        let load =
            json!({"multi_session_key":fresh["multi_session_key"],"level":0,"offset":0,"count":1});
        assert_eq!(
            shelf.answer("load", &load, &|| true).unwrap()["items"][0]["title"],
            "Tracks"
        );
    }

    #[test]
    fn a_song_that_is_looked_at_is_told_and_nothing_is_done_with_it() {
        let (orders, inputs) = channel();
        let shelf = Shelf::new(Client::new(Arc::new(site), None), guess(), orders.clone());
        let (say, told) = channel();
        std::thread::spawn(move || {
            for input in inputs {
                match input {
                    Input::Call {
                        method,
                        body,
                        answer,
                        opening,
                    } => shelf.call(method, body, answer, opening),
                    Input::Tube(heard) => drop(say.send(heard)),
                    _ => {}
                }
            }
        });
        let finder = Finder::new(orders, Arc::new(|| ()));
        finder.search("月光", super::super::OUTPUT);
        let sections = found(&finder);
        let all = || sections.iter().flat_map(|s| &s.entries);
        // A list is not played before it was opened, and a server needs no telling.
        let list = all().find(|e| e.opens).unwrap();
        let song = all().find(|e| !e.opens).unwrap();
        finder.look_at(list, super::super::OUTPUT);
        finder.look_at(song, "a server's");
        finder.look_at(song, super::super::OUTPUT);
        let soon = told.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(matches!(soon, Heard::Soon(track) if track.title == "月光"));
        assert!(told.recv_timeout(Duration::from_millis(50)).is_err());
    }

    #[test]
    fn the_finder_walks_through_it_as_through_a_server() {
        let (finder, done) = test();
        let soon = Duration::from_secs(10);
        finder.search("月光", super::super::OUTPUT);
        let sections = found(&finder);
        let kinds: Vec<_> = sections.iter().map(|s| s.kind.unwrap()).collect();
        use crate::finder::Kind;
        assert_eq!(kinds, [Kind::Track, Kind::Playlist, Kind::Video]);
        let song = sections[0].entries[0].clone();
        assert_eq!(
            (song.title.as_str(), song.subtitle.as_str(), song.opens),
            ("月光", "林夜", false)
        );
        finder.act(&song, Act::Next, super::super::OUTPUT);
        assert_eq!(done.recv_timeout(soon), Ok((Act::Next, 1)));
        until(|| (!finder.acting()).then_some(()));
        let list = sections[1].entries[0].clone();
        assert!(list.opens);
        finder.act(&list, Act::Shuffle, super::super::OUTPUT);
        assert_eq!(done.recv_timeout(soon), Ok((Act::Shuffle, 2)));
        until(|| (!finder.acting()).then_some(()));
        finder.open(&list, super::super::OUTPUT);
        let songs = opened(&finder);
        assert_eq!(songs.len(), 2);
        finder.act(&songs[1], Act::Now, super::super::OUTPUT);
        assert_eq!(done.recv_timeout(soon), Ok((Act::Now, 1)));
    }

    #[test]
    fn an_address_and_the_own_lists_are_found() {
        let (finder, _done) = test();
        finder.search(
            "https://music.youtube.com/playlist?list=PL1",
            super::super::OUTPUT,
        );
        let sections = found(&finder);
        assert_eq!(sections.len(), 1);
        assert_eq!(sections[0].entries[0].subtitle, "2 首");
        assert!(sections[0].entries[0].opens);
        finder.library(super::super::OUTPUT);
        let lists = opened(&finder);
        assert_eq!((lists.len(), lists[0].title.as_str()), (1, "夜里听"));
        finder.open(&lists[0], super::super::OUTPUT);
        assert_eq!(opened(&finder).len(), 2);
    }

    fn tile(id: &str) -> Value {
        json!({"musicTwoRowItemRenderer": {
            "title": {"runs": [{"text": id}]},
            "navigationEndpoint": {"browseEndpoint": {"browseId": id}}}})
    }

    /// The own lists are those `lists` has by now, and there is nothing in any that is not among them.
    fn changing(lists: Arc<Mutex<Vec<&'static str>>>) -> Finder {
        let fetch: Fetch = Arc::new(move |ask| {
            let body: Value = serde_json::from_slice(ask.body.as_ref()?).ok()?;
            let lists = lock(&lists);
            let answer = match body["browseId"].as_str()? {
                "FEmusic_liked_playlists" => {
                    json!(lists.iter().copied().map(tile).collect::<Vec<_>>())
                }
                id if lists.contains(&id) => {
                    json!({"musicPlaylistShelfRenderer": [line("aaaaaaaaaaa", "月光", &[("林夜", "")], "3:00")]})
                }
                // So it answers who may not see it.
                _ => json!({"microformat": {"microformatDataRenderer": {}}}),
            };
            Some((200, answer.to_string().into_bytes()))
        });
        browsing(fetch)
    }

    fn browsing(fetch: Fetch) -> Finder {
        let (orders, inputs) = channel();
        let shelf = Shelf::new(Client::new(fetch, None), guess(), channel().0);
        std::thread::spawn(move || {
            for input in inputs {
                if let Input::Call {
                    method,
                    body,
                    answer,
                    opening,
                } = input
                {
                    shelf.call(method, body, answer, opening);
                }
            }
        });
        Finder::new(orders, Arc::new(|| ()))
    }

    fn titles(finder: &Finder) -> Vec<String> {
        opened(finder).iter().map(|e| e.title.clone()).collect()
    }

    #[test]
    fn switching_lists_skips_the_old_continuation_and_keeps_the_parent() {
        use super::super::OUTPUT;

        let (send, asked) = channel();
        let finder = browsing(Arc::new(move |ask| {
            let body: Value = serde_json::from_slice(ask.body.as_ref()?).ok()?;
            let (answer, reply) = channel::<Option<Value>>();
            send.send((body, answer)).ok()?;
            let page = reply.recv_timeout(Duration::from_secs(10)).ok()??;
            Some((200, page.to_string().into_bytes()))
        }));
        let next = |id: &str| {
            let (body, answer) = asked.recv_timeout(Duration::from_secs(10)).unwrap();
            assert_eq!(
                body["browseId"].as_str().or(body["continuation"].as_str()),
                Some(id)
            );
            answer
        };
        let song = |id, title| line(id, title, &[], "3:00");
        let first = json!({"musicPlaylistShelfRenderer": {
            "contents": [song("aaaaaaaaaaa", "First")],
            "nextContinuationData": {"continuation": "more"}
        }});
        finder.library(OUTPUT);
        next("FEmusic_liked_playlists")
            .send(Some(json!([tile("VLA"), tile("VLB")])))
            .unwrap();
        let lists = opened(&finder);
        finder.open(&lists[0], OUTPUT);
        let late = next("VLA");
        assert!(finder.back());
        finder.open(&lists[1], OUTPUT);
        late.send(Some(first.clone())).unwrap();
        next("VLB")
            .send(Some(
                json!({"musicPlaylistShelfRenderer": [song("bbbbbbbbbbb", "Other")]}),
            ))
            .unwrap();
        assert_eq!(titles(&finder), ["Other"]);

        // Neither the cancelled list nor one interrupted by a lost connection is kept.
        assert!(finder.back());
        finder.open(&lists[0], OUTPUT);
        next("VLA").send(Some(first.clone())).unwrap();
        next("more").send(None).unwrap();
        assert_eq!(titles(&finder), ["First"]);
        assert!(finder.back());
        finder.open(&lists[0], OUTPUT);
        next("VLA").send(Some(first)).unwrap();
        next("more")
            .send(Some(json!([song("ccccccccccc", "Last")])))
            .unwrap();
        assert_eq!(titles(&finder), ["First", "Last"]);
        assert!(finder.back());
        finder.open(&lists[0], OUTPUT);
        assert_eq!(titles(&finder), ["First", "Last"]);
    }

    #[test]
    fn the_own_lists_are_asked_for_anew_each_time() {
        let lists = Arc::new(Mutex::new(vec!["VLPL1"]));
        let finder = changing(lists.clone());
        finder.library(super::super::OUTPUT);
        assert_eq!(titles(&finder), ["VLPL1"]);
        // The person made one, and opens the panel again.
        lock(&lists).push("VLPL2");
        finder.clear();
        finder.library(super::super::OUTPUT);
        assert_eq!(titles(&finder), ["VLPL1", "VLPL2"]);
        // Or is another by now.
        *lock(&lists) = vec!["VLPL3"];
        finder.clear();
        finder.library(super::super::OUTPUT);
        assert_eq!(titles(&finder), ["VLPL3"]);
        // While it is looked at, too.
        let mut more = lock(&lists);
        more.push("VLPL4");
        finder.library_again(super::super::OUTPUT);
        // The site cannot answer yet, and what was there stays.
        assert_eq!(finder.opened().unwrap().entries.len(), 1);
        drop(more);
        assert_eq!(titles(&finder), ["VLPL3", "VLPL4"]);
        finder.open(&opened(&finder)[0], super::super::OUTPUT);
        assert_eq!(titles(&finder), ["月光"]);
        // Nothing is done under one that is open.
        finder.library_again(super::super::OUTPUT);
        assert!(!finder.opened().unwrap().busy);
    }

    #[test]
    fn a_list_that_is_not_shown_to_the_person_is_no_empty_one() {
        let lists = Arc::new(Mutex::new(vec!["VLPL1"]));
        let finder = changing(lists.clone());
        finder.library(super::super::OUTPUT);
        let gone = opened(&finder)[0].clone();
        lock(&lists).clear();
        finder.open(&gone, super::super::OUTPUT);
        assert!(until(|| finder.opened().filter(|o| !o.busy)).failed);
        finder.act(&gone, Act::Now, super::super::OUTPUT);
        until(|| (!finder.acting()).then_some(()));
        let told = finder.told();
        assert!(told[0].wrong && !told[0].text.contains("Roon"), "{told:?}");
    }

    #[test]
    fn a_key_is_good_for_its_own_list_only() {
        let (back, _) = channel();
        let fetch: Fetch = Arc::new(site);
        let shelf = Shelf::new(Client::new(fetch, None), guess(), back);
        let ask = |method: &str, mut body: Value| {
            body["multi_session_key"] = json!("a");
            shelf.answer(method, &body, &|| true)
        };
        assert_eq!(
            ask("load", json!({"level": 0, "offset": 0, "count": 1})),
            None
        );
        assert_eq!(
            ask("browse", json!({"input": "x"})).unwrap()["list"]["level"],
            0
        );
        let queued = json!({"multi_session_key": "a", "item_key": "1:0"});
        assert_eq!(
            shelf.answer("browse", &queued, &|| false),
            Some(json!({"action": CANCELLED}))
        );
        assert!(ask("browse", json!({"item_key": "1:0"})).is_some());
        assert_eq!(ask("browse", json!({"item_key": "1:0"})), None);
        assert_eq!(ask("browse", json!({"pop_levels": 9})), None);
        assert_eq!(ask("else", json!({})), None);
    }

    /// A list that is read by its number has the same to play as the one it was opened as.
    #[test]
    fn a_number_tells_what_kind_of_list_it_is() {
        let all = ["MPREb_1", "UC1", "VLPL1"].map(Kind::of);
        assert_eq!(all, [Kind::Album, Kind::Artist, Kind::Playlist]);
    }

    /// The language is one for the process, so that here it is two sites: what the second says is what the first does in English.
    #[test]
    fn what_is_open_stays_open_and_is_read_in_the_other_language() {
        use super::super::OUTPUT;
        use std::sync::atomic::{AtomicUsize, Ordering};
        const NIGHT: (&str, &str) = ("VLPL1", "夜里听");
        const SEA: (&str, &str) = ("VLPL2", "海边");
        let says = |lists: &'static [(&str, &str)], ask: &Ask| {
            let list = |(id, title): &(&str, &str)| {
                json!({"musicTwoRowItemRenderer": {
                    "title": {"runs": [{"text": title}]}, "subtitle": {"runs": [{"text": format!("of {title}")}]},
                    "navigationEndpoint": {"browseEndpoint": {"browseId": id}}}})
            };
            if !ask.url.contains("/search") {
                return site(ask);
            }
            let lists: Vec<Value> = lists.iter().map(list).collect();
            Some((200, json!(lists).to_string().into_bytes()))
        };
        let (orders, inputs) = channel();
        let (say, done) = channel();
        let fetches: [Fetch; 3] = [
            Arc::new(move |ask| says(&[NIGHT, SEA], ask)),
            Arc::new(move |ask| says(&[("VLPL1", "Night")], ask)),
            Arc::new(|_| None),
        ];
        let shelves = fetches.map(|f| Shelf::new(Client::new(f, None), guess(), orders.clone()));
        let now = Arc::new(AtomicUsize::new(0));
        let at = now.clone();
        let shelf = std::thread::spawn(move || {
            for input in inputs {
                match input {
                    Input::Save(_) => break,
                    Input::Call {
                        method,
                        body,
                        answer,
                        opening,
                    } => shelves[at.load(Ordering::SeqCst)].call(method, body, answer, opening),
                    Input::Tube(Heard::Do(act, tracks)) => say.send((act, tracks.len())).unwrap(),
                    _ => {}
                }
            }
        });
        for (id, is, under) in [
            (NIGHT, "Night", "of Night"),
            // It is not found in the other language, and is open all the same.
            (SEA, "海边", "of 海边"),
        ] {
            now.store(0, Ordering::SeqCst);
            let finder = Finder::new(orders.clone(), Arc::new(|| ()));
            let is_read = |finder: &Finder| {
                until(|| finder.opened().filter(|o| !o.busy));
                found(finder);
            };
            finder.search("月光", OUTPUT);
            let before = found(&finder);
            let lists = before.iter().flat_map(|s| &s.entries);
            let list = lists.into_iter().find(|e| e.title == id.1).unwrap().clone();
            finder.open(&list, OUTPUT);
            let songs = opened(&finder);
            assert_eq!(songs.len(), 2);
            let mut old = songs[1].clone();
            old.anew();
            // Without an answer all of it stays.
            now.store(2, Ordering::SeqCst);
            finder.anew();
            let still = finder.opened().unwrap().entries;
            assert!(still.iter().zip(songs.iter()).all(|(a, b)| a.is(b)));
            is_read(&finder);
            let same = finder.opened().unwrap();
            assert_eq!((same.entries, same.failed), (still, false));
            assert!(!finder.found().unwrap().failed);
            assert_eq!(finder.found().unwrap().sections, before);
            now.store(1, Ordering::SeqCst);
            finder.anew();
            is_read(&finder);
            let there = finder.opened().unwrap();
            let of = there.of.unwrap();
            assert_eq!((&*of.title, &*of.subtitle, finder.depth()), (is, under, 1));
            assert!(of.is(&list) && of.title == is);
            let pairs = there.entries.iter().zip(songs.iter());
            assert!(pairs.clone().all(|(now, before)| now.is(before)));
            assert!(!there.entries[0].is(&songs[1]));
            // One from before is as good as one that was read since.
            for song in [&old, &there.entries[1]] {
                finder.act(song, Act::Now, OUTPUT);
                let soon = Duration::from_secs(10);
                assert_eq!(done.recv_timeout(soon).unwrap(), (Act::Now, 1));
                until(|| (!finder.acting()).then_some(()));
            }
            assert!(finder.back());
            let lists = finder.found().unwrap().sections;
            assert_eq!(lists.len(), 1);
            assert_eq!(lists[0].entries[0].title, "Night");
        }
        orders.send(Input::Save(channel().0)).unwrap();
        shelf.join().unwrap();
    }

    #[test]
    fn what_is_known_is_told_in_english_too() {
        let musician = |heard, loved| Musician {
            name: "Miles".into(),
            id: Some("m".into()),
            image: None,
            weight: 1.0,
            heard,
            loved,
            best: Default::default(),
        };
        let about = About {
            hearts: vec![Track::default()],
            musicians: vec![musician(1, 0), musician(12, 3)],
            genres: vec![("j".into(), "Jazz".into(), vec![Track::default()])],
            nevers: vec![Track::default()],
        };
        lang::with(lang::Lang::En, || {
            let all = known(about).into_iter().map(|n| n.told("1:0".into()));
            let all: Vec<Value> = all.collect();
            let subtitles = [
                &all[1]["subtitle"],
                &all[2]["subtitle"],
                &all[3]["subtitle"],
            ];
            assert_eq!(
                subtitles,
                ["1 song played", "12 songs played · 3 favorites", "1 Tracks"]
            );
            let own = all.iter().map(|n| n["under"].as_str().unwrap());
            let sorts = Sort::ALL.map(Sort::heading);
            for under in own.chain(sorts).chain([CLAUDE]) {
                let words = heading(under);
                assert!(words != under && !lang::has_chinese(words), "{under}");
            }
        });
    }
}
