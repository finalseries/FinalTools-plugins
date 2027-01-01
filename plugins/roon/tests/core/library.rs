//! The music of the tests' Roon Server, and its browser: lists that are opened one after the other, in each session by
//! itself. An item's key is good only while the list it came with is the open one, which is the least the server promises.

use std::collections::HashMap;

use serde_json::{json, Value};

/// Title, artist, album, seconds, and the key of the cover.
pub type Song = (&'static str, &'static str, &'static str, u32, &'static str);

#[derive(Clone)]
struct Item {
    title: String,
    subtitle: String,
    image: Option<String>,
    hint: &'static str,
    /// None for what does something, which is this.
    list: Option<Vec<Item>>,
    does: String,
    /// The heading it is under. Only YouTube's lists have some.
    under: Option<&'static str>,
    /// Why it is offered.
    why: Option<&'static str>,
}

#[derive(Default)]
struct Session {
    /// Each with a number that no other list has.
    open: Vec<(String, Vec<Item>, u64)>,
}

pub struct Library {
    songs: Vec<Song>,
    sessions: HashMap<String, Session>,
    lists: u64,
    /// What was searched for, and what was done: `Play Now: a song`.
    pub searched: Vec<String>,
    pub done: Vec<String>,
    /// Record a track by its cover when titles are ambiguous.
    pub identify_by_cover: bool,
    /// The most it gives of a list at once.
    pub part: usize,
    /// So many songs come before the kinds.
    pub direct: usize,
    /// So many headers come before what was found of a kind.
    pub headers: usize,
    /// The kinds do not open.
    pub shut: bool,
    /// An album has its songs and nothing else.
    pub plain: bool,
    /// The person's own lists: what each is called, how many there are in it, and its cover. All songs are in each.
    pub own: Vec<(&'static str, &'static str, &'static str)>,
}

/// Searched for, it is those. See `roon::tube::shelf::LIBRARY`.
const OWN: &str = "\u{0}library";
/// And with this before a number, songs that may be liked, each time from another one on. See `roon::tube::shelf::GUESS`.
const GUESS: &str = "\u{0}guess ";
/// The one that Claude chose, with a reason for each that is long.
pub const CLAUDES: u64 = 77;
/// What is known of the person. See `roon::tube::shelf::TASTE`.
const TASTE: &str = "\u{0}taste";

fn list(
    title: &str,
    subtitle: &str,
    image: Option<&str>,
    hint: &'static str,
    items: Vec<Item>,
) -> Item {
    Item {
        title: title.into(),
        subtitle: subtitle.into(),
        image: image.map(Into::into),
        hint,
        list: Some(items),
        does: String::new(),
        under: None,
        why: None,
    }
}

fn act(title: &str, of: &str) -> Item {
    Item {
        title: title.into(),
        subtitle: String::new(),
        image: None,
        hint: "action",
        list: None,
        does: format!("{title}: {of}"),
        under: None,
        why: None,
    }
}

fn acts(of: &str) -> Vec<Item> {
    [
        "Play Now",
        "Add Next",
        "Queue",
        "Shuffle",
        "Start Radio",
        "Love",
        "Unlove",
        "Never Offer",
        "Offer Again",
        "Save To",
    ]
    .map(|title| act(title, of))
    .into()
}

impl Library {
    pub fn new(songs: &[Song]) -> Library {
        Library {
            songs: songs.into(),
            sessions: HashMap::new(),
            lists: 0,
            searched: Vec::new(),
            done: Vec::new(),
            identify_by_cover: false,
            part: usize::MAX,
            direct: 0,
            headers: 0,
            shut: false,
            plain: false,
            own: Vec::new(),
        }
    }

    fn song(&self, song: &Song) -> Item {
        // A song leads to a list of itself, and that one to what can be done with it.
        let target = if self.identify_by_cover {
            song.4
        } else {
            song.0
        };
        let own = list(song.0, song.1, Some(song.4), "action_list", acts(target));
        list(song.0, song.1, Some(song.4), "action_list", vec![own])
    }

    fn album(&self, name: &str) -> Item {
        let songs: Vec<&Song> = self.songs.iter().filter(|s| s.2 == name).collect();
        let mut items = vec![
            list("Play Album", "", None, "action_list", acts(name)),
            // Nobody knows what a later server can do.
            act("Something New", name),
        ];
        items.retain(|_| !self.plain);
        items.extend(songs.iter().map(|s| self.song(s)));
        list(name, songs[0].1, Some(songs[0].4), "list", items)
    }

    fn albums<'a>(&self, of: impl Iterator<Item = &'a Song>) -> Vec<Item> {
        let mut names: Vec<&str> = Vec::new();
        for song in of {
            if !names.contains(&song.2) {
                names.push(song.2);
            }
        }
        names.into_iter().map(|n| self.album(n)).collect()
    }

    fn artist(&self, name: &str) -> Item {
        let albums = self.albums(self.songs.iter().filter(|s| s.1 == name));
        let count = albums.len();
        let mut items = vec![list("Play Artist", "", None, "action_list", acts(name))];
        items.extend(albums);
        let word = if count == 1 { "Album" } else { "Albums" };
        list(name, &format!("{count} {word}"), None, "list", items)
    }

    /// As it is written, and no other way.
    fn find(&self, text: &str) -> Vec<Item> {
        if text == OWN {
            let songs = || self.songs.iter().map(|s| self.song(s));
            let one = |(name, count, image): &(&str, &str, &str)| {
                let whole = list("Play Playlist", "", None, "action_list", acts(name));
                let items = std::iter::once(whole).chain(songs()).collect();
                list(name, count, Some(image), "list", items)
            };
            return self.own.iter().map(one).collect();
        }
        if let Some(number) = text.strip_prefix(GUESS) {
            let whole = list("Play Playlist", "", None, "action_list", acts("guess"));
            let mut songs = self.songs.clone();
            let count = songs.len().max(1);
            songs.rotate_left((number.parse::<u64>().unwrap_or(0) % count as u64) as usize);
            let why = ["和《晴天》相似", "大家在听", "你听过 3 次"];
            let sorts = ["near", "bridge", "new"];
            let claudes = number.parse() == Ok(CLAUDES);
            let one = |(n, (song, why)): (usize, (&Song, &&'static str))| Item {
                under: Some(match claudes {
                    true => "claude",
                    false => sorts[n * sorts.len() / count],
                }),
                why: Some(match claudes {
                    true => {
                        "你常听《晴天》，这首也是木吉他慢慢推进，副歌才把情绪放出来，夜里听很合适"
                    }
                    false => why,
                }),
                ..self.song(song)
            };
            let songs = songs.iter().zip(why.iter().cycle()).enumerate().map(one);
            return std::iter::once(whole).chain(songs).collect();
        }
        if text == TASTE {
            let under = |under, item: Item| Item {
                under: Some(under),
                ..item
            };
            let last = self.songs.len().saturating_sub(1);
            let loved = self.songs[..last]
                .iter()
                .map(|s| under("hearts", self.song(s)));
            let musician = |s: &Song| under("musicians", self.artist(s.1));
            let never = |s: &Song| under("nevers", self.song(s));
            let musicians = self.songs.first().map(musician);
            let nevers = self.songs[last..].iter().map(never);
            return loved.chain(musicians).chain(nevers).collect();
        }
        let text = text.to_lowercase();
        let has = |t: &str| t.to_lowercase().contains(&text);
        let tracks = || {
            self.songs
                .iter()
                .filter(|s| has(s.0) || has(s.1))
                .map(|s| self.song(s))
        };
        let mut artists: Vec<&str> = Vec::new();
        for song in self.songs.iter().filter(|s| has(s.1)) {
            if !artists.contains(&song.1) {
                artists.push(song.1);
            }
        }
        let groups = [
            (
                "Artists",
                artists
                    .into_iter()
                    .map(|a| self.artist(a))
                    .collect::<Vec<_>>(),
            ),
            (
                "Albums",
                self.albums(self.songs.iter().filter(|s| has(s.2) || has(s.1))),
            ),
            ("Tracks", tracks().collect()),
        ];
        let group = |(name, items): (&str, Vec<Item>)| {
            let word = if items.len() == 1 {
                "Result"
            } else {
                "Results"
            };
            (!items.is_empty()).then(|| {
                let count = format!("{} {word}", items.len());
                let header = |_| Item {
                    hint: "header",
                    ..act("Header", name)
                };
                let items = (0..self.headers).map(header).chain(items).collect();
                list(name, &count, None, "list", items)
            })
        };
        let direct = tracks().take(self.direct);
        direct.chain(groups.into_iter().filter_map(group)).collect()
    }

    /// The answer's body to a request to the browser; none for one it refuses.
    pub fn answer(&mut self, method: &str, body: &Value) -> Option<Value> {
        let name = body["multi_session_key"].as_str()?.to_string();
        let mut session = self.sessions.remove(&name).unwrap_or_default();
        let answer = match method {
            "browse" => self.browse(&mut session, body),
            "load" => load(&session, body, self.part),
            _ => None,
        };
        self.sessions.insert(name, session);
        answer
    }

    fn browse(&mut self, session: &mut Session, body: &Value) -> Option<Value> {
        let mut enter = |session: &mut Session, title: &str, items: Vec<Item>| {
            self.lists += 1;
            session.open.push((title.into(), items, self.lists));
        };
        if let Some(text) = body["input"].as_str() {
            session.open.clear();
            self.searched.push(text.into());
            let found = self.find(text);
            self.lists += 1;
            session.open.push(("Search".into(), found, self.lists));
        } else if let Some(levels) = body["pop_levels"].as_u64() {
            let left = session.open.len().checked_sub(levels as usize)?;
            session.open.truncate(left);
            // It is another list than before, though it has the same in it.
            let (title, items, _) = session.open.pop()?;
            enter(session, &title, items);
        } else {
            let (_, items, number) = session.open.last()?;
            let (of, at) = body["item_key"].as_str()?.split_once(':')?;
            if of.parse() != Ok(*number) {
                return None;
            }
            let item = items.get(at.parse::<usize>().ok()?)?.clone();
            if self.shut && item.subtitle.contains(" Result") {
                return None;
            }
            let Some(items) = item.list else {
                self.done.push(item.does);
                return Some(json!({"action": "none"}));
            };
            enter(session, &item.title, items);
        }
        Some(json!({"action": "list", "list": about(session)?}))
    }
}

fn about(session: &Session) -> Option<Value> {
    let (title, items, _) = session.open.last()?;
    Some(json!({"title": title, "level": session.open.len() - 1, "count": items.len()}))
}

fn load(session: &Session, body: &Value, most: usize) -> Option<Value> {
    let (_, items, number) = session.open.last()?;
    if body["level"].as_u64()? as usize + 1 != session.open.len() {
        return None;
    }
    let (from, count) = (
        body["offset"].as_u64()? as usize,
        body["count"].as_u64()? as usize,
    );
    let item = |(n, i): (usize, &Item)| {
        json!({
            "title": i.title, "subtitle": i.subtitle, "image_key": i.image, "hint": i.hint,
            "item_key": format!("{number}:{n}"), "under": i.under, "why": i.why,
        })
    };
    let items: Vec<Value> = items
        .iter()
        .enumerate()
        .skip(from)
        .take(count.min(most))
        .map(item)
        .collect();
    Some(json!({"list": about(session)?, "offset": from, "items": items}))
}
