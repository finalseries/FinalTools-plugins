//! What YouTube Music is asked, and how its answers are read: searches, lists of songs, what is like a song, and the lists
//! of the person who signed in. It is what the site's own page asks. Nobody wrote down what it answers, so an answer is
//! searched for the things that are known, and all else is passed over.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

use super::deck::Track;
use crate::link::Side;
use crate::lock;
use crate::zones::clean;

const SITE: &str = "https://music.youtube.com";
/// Songs of one list. The window shows no more.
const MOST: usize = 500;
/// And parts it comes in. There are a hundred songs in each.
const PARTS: usize = 20;
/// Between the parts of a line.
const DOT: &str = " • ";
/// Who asks much is told to go away for a while, and for longer when they go on asking.
const REST: Duration = Duration::from_secs(60);
/// To open or play something that was found is to walk to it again, for which nobody has to be asked. So much is kept, for so
/// long.
const KEPT: usize = 32;
const FRESH: Duration = Duration::from_secs(300);

pub struct Ask {
    pub url: String,
    pub headers: Vec<(&'static str, String)>,
    /// With one it is sent there, and else something is fetched.
    pub body: Option<Vec<u8>>,
}

/// Asks for it: the answer's status and body, or nothing.
pub type Fetch = Arc<dyn Fn(&Ask) -> Option<(u32, Vec<u8>)> + Send + Sync>;

/// The site's cookies of the person who signed in. Whoever has them can use YouTube as that person.
#[derive(Clone, PartialEq)]
pub struct Account(pub Vec<(String, String)>);

impl Account {
    fn cookie(&self, name: &str) -> Option<&str> {
        let own = self.0.iter().find(|c| c.0 == name);
        own.map(|c| c.1.as_str()).filter(|v| !v.is_empty())
    }

    /// What proves to the site that the cookies are the asker's own. None when these are nobody's.
    fn proof(&self, now: u64) -> Option<String> {
        let own = self
            .cookie("SAPISID")
            .or(self.cookie("__Secure-3PAPISID"))?;
        let hash = crate::win::sha1(format!("{now} {own} {SITE}").as_bytes())?;
        let hash: String = hash.iter().map(|b| format!("{b:02x}")).collect();
        Some(format!("SAPISIDHASH {now}_{hash}"))
    }

    /// Somebody is signed in with them.
    pub fn is_somebody(&self) -> bool {
        self.proof(0).is_some()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Song,
    Video,
    Album,
    Artist,
    Playlist,
}

impl Kind {
    /// What the page sends to be told of one kind only.
    fn filter(self) -> &'static str {
        match self {
            Kind::Song => "EgWKAQIIAWoMEA4QChADEAQQCRAF",
            Kind::Video => "EgWKAQIQAWoMEA4QChADEAQQCRAF",
            Kind::Album => "EgWKAQIYAWoMEA4QChADEAQQCRAF",
            Kind::Artist => "EgWKAQIgAWoMEA4QChADEAQQCRAF",
            Kind::Playlist => "EgeKAQQoAEABagoQAxAEEAoQCRAF",
        }
    }
}

/// A list that can be asked for.
#[derive(Clone, Debug, PartialEq)]
pub struct List {
    pub kind: Kind,
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub image: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Found {
    Track(Track),
    List(List),
}

#[derive(Debug, PartialEq, Eq)]
pub enum Wrong {
    /// No answer, or one that says no.
    Silent,
    /// The site does not know the person any more.
    SignedOut,
    /// The site was asked too much, by whoever is at this address.
    Busy,
}

/// What a pasted address leads to.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Link {
    pub song: Option<String>,
    pub list: Option<String>,
}

impl Link {
    /// None for what is no address of YouTube's.
    pub fn read(text: &str) -> Option<Link> {
        let text = text.trim().split('#').next()?;
        let rest = text
            .strip_prefix("https://")
            .or(text.strip_prefix("http://"));
        let (host, path) = rest.unwrap_or(text).split_once('/')?;
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        let part = |name: &str| {
            let mut all = query.split('&');
            let own = all.find_map(|p| p.strip_prefix(name)?.strip_prefix('='))?;
            is_id(own).then(|| own.to_string())
        };
        let short = |of: &str| Some(of.split('/').next()?.to_string()).filter(|i| is_song(i));
        let song = match host {
            "youtu.be" => short(path),
            "youtube.com" | "www.youtube.com" | "m.youtube.com" | "music.youtube.com" => {
                let other = ["shorts/", "live/"];
                let other = other.iter().find_map(|o| path.strip_prefix(o));
                part("v").filter(|i| is_song(i)).or(other.and_then(short))
            }
            _ => return None,
        };
        // A mix is made for whoever opens it, and is no list that could be asked for.
        let list = part("list").filter(|l| !l.starts_with("RD"));
        (song.is_some() || list.is_some()).then_some(Link { song, list })
    }
}

/// Whether nothing but an id is in it, so that it can be put into an address.
fn is_id(text: &str) -> bool {
    let fits = |b: u8| b.is_ascii_alphanumeric() || b == b'-' || b == b'_';
    (1..=128).contains(&text.len()) && text.bytes().all(fits)
}

pub fn is_song(id: &str) -> bool {
    id.len() == 11 && is_id(id)
}

/// What it is called, and what is in it.
type Content = (String, Vec<Found>);

struct Kept {
    of: String,
    when: Instant,
    content: Content,
}

#[derive(Default)]
struct About {
    account: Option<Account>,
    /// Counts the accounts. What was asked for one is not for the next.
    accounts: u64,
    /// It asks for nothing before this.
    rests: Option<Instant>,
    /// The latest is the last.
    kept: Vec<Kept>,
}

#[derive(Clone)]
pub struct Client {
    fetch: Fetch,
    about: Arc<Mutex<About>>,
}

impl Client {
    pub fn new(fetch: Fetch, account: Option<Account>) -> Client {
        Client {
            fetch,
            about: Arc::new(Mutex::new(About {
                account,
                ..About::default()
            })),
        }
    }

    pub fn sign(&self, account: Option<Account>) {
        let mut about = lock(&self.about);
        about.account = account;
        about.accounts += 1;
        about.kept.clear();
    }

    pub fn is_signed_in(&self) -> bool {
        lock(&self.about).account.is_some()
    }

    /// What is kept of this, or else what `ask` gets, which also tells whether that is all of it.
    fn keeps(
        &self,
        of: String,
        ask: impl FnOnce() -> Result<(Content, bool), Wrong>,
    ) -> Result<Content, Wrong> {
        let accounts = {
            let mut about = lock(&self.about);
            about.kept.retain(|k| k.when.elapsed() < FRESH);
            if let Some(kept) = about.kept.iter().find(|k| k.of == of) {
                return Ok(kept.content.clone());
            }
            about.accounts
        };
        let (content, whole) = ask()?;
        let mut about = lock(&self.about);
        if whole && about.accounts == accounts {
            about.kept.retain(|k| k.of != of);
            if about.kept.len() >= KEPT {
                about.kept.remove(0);
            }
            let (when, content) = (Instant::now(), content.clone());
            about.kept.push(Kept { of, when, content });
        }
        Ok(content)
    }

    fn ask(&self, what: &str, mut body: Value) -> Result<Value, Wrong> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let now = now.map_or(0, |n| n.as_secs());
        body["context"] = json!({"client": {
            "clientName": "WEB_REMIX", "clientVersion": version(now), "hl": "zh-CN",
        }});
        let mut headers = vec![
            ("Content-Type", "application/json".into()),
            ("Origin", SITE.into()),
        ];
        let account = {
            let about = lock(&self.about);
            if about.rests.is_some_and(|until| Instant::now() < until) {
                return Err(Wrong::Busy);
            }
            about.account.clone()
        };
        if let Some((account, proof)) = account.as_ref().and_then(|a| Some((a, a.proof(now)?))) {
            let cookies: Vec<String> = account
                .0
                .iter()
                .map(|c| format!("{}={}", c.0, c.1))
                .collect();
            headers.extend([
                ("Cookie", cookies.join("; ")),
                ("Authorization", proof),
                ("X-Goog-AuthUser", "0".into()),
                ("X-Origin", SITE.into()),
            ]);
        }
        let ask = Ask {
            url: format!("{SITE}/youtubei/v1/{what}?prettyPrint=false"),
            headers,
            body: Some(body.to_string().into_bytes()),
        };
        match (self.fetch)(&ask) {
            Some((200, answer)) => serde_json::from_slice(&answer).map_err(|_| Wrong::Silent),
            Some((401, _)) if account.is_some() => Err(Wrong::SignedOut),
            // It says so to those who signed in as well, and knows them all the same.
            Some((403 | 429, _)) => {
                lock(&self.about).rests = Some(Instant::now() + REST);
                Err(Wrong::Busy)
            }
            _ => Err(Wrong::Silent),
        }
    }

    /// The best that was found of a kind.
    pub fn search(&self, kind: Kind, text: &str) -> Result<Vec<Found>, Wrong> {
        let ask = || {
            let body = json!({"query": text, "params": kind.filter()});
            let mut found = read(&self.ask("search", body)?);
            found.retain(|f| match f {
                Found::Track(_) => matches!(kind, Kind::Song | Kind::Video),
                Found::List(l) => l.kind == kind,
            });
            Ok(((String::new(), found), true))
        };
        Ok(self.keeps(format!("{kind:?} {text}"), ask)?.1)
    }

    /// What is in a list, and what it is called. Of an artist it is the songs heard most, and the albums.
    pub fn list(&self, id: &str) -> Result<Content, Wrong> {
        self.keeps(format!("list {id}"), || self.read_list(id))
    }

    fn read_list(&self, id: &str) -> Result<(Content, bool), Wrong> {
        let answer = self.ask("browse", json!({"browseId": id}))?;
        let head = first(&answer, "musicResponsiveHeaderRenderer");
        let title = clean(&text(&head["title"]));
        // The page has more than what was asked for: songs and lists that the site thinks of.
        let shelf = match id.starts_with("VL") {
            true => first(&answer, "musicPlaylistShelfRenderer"),
            false => first(&answer, "musicShelfRenderer"),
        };
        let mut found = read(shelf);
        found.retain(|f| matches!(f, Found::Track(_)));
        if id.starts_with("UC") {
            let albums = read(&answer).into_iter();
            found.extend(albums.filter(|f| matches!(f, Found::List(l) if l.kind == Kind::Album)));
            return Ok(((title, found), true));
        }
        let whole = self.read_on(on(shelf), &mut found)?;
        found.retain(|f| matches!(f, Found::Track(_)));
        found.truncate(MOST);
        if id.starts_with("MPRE") {
            // What all songs of an album have is said once, above them.
            let (artist, image) = (clean(&text(&head["straplineTextOne"])), image(head));
            for found in &mut found {
                let Found::Track(track) = found else { continue };
                if track.artist.is_empty() {
                    track.artist = artist.clone();
                }
                track.album = title.clone();
                track.image = image.clone().or(track.image.take());
            }
        }
        Ok(((title, found), whole))
    }

    /// The parts of a list that come after the first, from this one on. Tells whether that was all; some of it is better than
    /// nothing, but for what the person has to know of.
    fn read_on(&self, mut next: Option<String>, found: &mut Vec<Found>) -> Result<bool, Wrong> {
        let mut asked = Vec::new();
        while let Some(token) = next.take().filter(|_| found.len() < MOST) {
            if asked.len() == PARTS || asked.contains(&token) {
                return Ok(false);
            }
            let more = match self.ask("browse", json!({"continuation": token})) {
                Ok(more) => more,
                Err(Wrong::Silent) => return Ok(false),
                Err(wrong) => return Err(wrong),
            };
            // There may be nothing in one that can be played, and something in the next.
            found.extend(read(&more));
            next = on(&more);
            asked.push(token);
        }
        Ok(true)
    }

    /// The lists of the person who signed in.
    pub fn library(&self) -> Result<Vec<Found>, Wrong> {
        let answer = self.ask("browse", json!({"browseId": "FEmusic_liked_playlists"}))?;
        if !knows(&answer) {
            return Err(Wrong::SignedOut);
        }
        let mut found = read(&answer);
        self.read_on(on(first(&answer, "gridRenderer")), &mut found)?;
        found.retain(|f| matches!(f, Found::List(l) if l.kind == Kind::Playlist));
        Ok(found)
    }

    /// The song with this id.
    pub fn song(&self, id: &str) -> Result<Track, Wrong> {
        let ask = || {
            let mut found = read(&self.ask("next", json!({"videoId": id}))?);
            found.retain(|f| matches!(f, Found::Track(track) if track.id == id));
            let whole = !found.is_empty();
            Ok(((String::new(), found), whole))
        };
        let (_, found) = self.keeps(format!("song {id}"), ask)?;
        tracks(found).into_iter().next().ok_or(Wrong::Silent)
    }

    /// Songs that are like this one, which may be among them.
    pub fn similar(&self, id: &str) -> Result<Vec<Track>, Wrong> {
        let body = json!({
            "videoId": id, "playlistId": format!("RDAMVM{id}"), "isAudioOnly": true,
            "enablePersistentPlaylistPanel": true,
        });
        Ok(tracks(read(&self.ask("next", body)?)))
    }

    /// A cover. `key` is what [`Track::image`] and [`List::image`] have.
    pub fn picture(&self, key: &str, side: Side) -> Option<Vec<u8>> {
        picture(key, side).into_iter().find_map(|url| {
            let (headers, body) = (vec![], None);
            let (status, picture) = (self.fetch)(&Ask { url, headers, body })?;
            (status == 200).then_some(picture)
        })
    }
}

pub fn tracks(found: Vec<Found>) -> Vec<Track> {
    let track = |f| match f {
        Found::Track(track) => Some(track),
        Found::List(_) => None,
    };
    found.into_iter().filter_map(track).collect()
}

/// The page's own version, which has its day in it. An old one is refused at some time.
fn version(now: u64) -> String {
    // Days since the first of March of the year 0, which leaves the odd day of a leap year at the end.
    let days = now / 86_400 + 719_468;
    let (era, day) = (days / 146_097, days % 146_097);
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let date = day - (153 * month + 2) / 5 + 1;
    let (month, next) = if month < 10 {
        (month + 3, 0)
    } else {
        (month - 9, 1)
    };
    format!("1.{:04}{month:02}{date:02}.01.00", era * 400 + year + next)
}

/// Whether the site knew who asked.
fn knows(answer: &Value) -> bool {
    let about = &answer["responseContext"]["serviceTrackingParams"];
    let all = about.as_array().into_iter().flatten();
    let mut all = all.flat_map(|s| s["params"].as_array().into_iter().flatten());
    !all.any(|p| p["key"] == "logged_in" && p["value"] == "0")
}

/// The first thing of this name, wherever it is.
fn first<'a>(of: &'a Value, name: &str) -> &'a Value {
    fn look<'a>(of: &'a Value, name: &str) -> Option<&'a Value> {
        match of {
            Value::Object(all) => all
                .get(name)
                .or_else(|| all.values().find_map(|v| look(v, name))),
            Value::Array(all) => all.iter().find_map(|v| look(v, name)),
            _ => None,
        }
    }
    look(of, name).unwrap_or(&Value::Null)
}

/// What to ask for the rest of a list with.
fn on(of: &Value) -> Option<String> {
    let token = &first(first(of, "continuationItemRenderer"), "continuationCommand")["token"];
    let older = &first(of, "nextContinuationData")["continuation"];
    token.as_str().or(older.as_str()).map(String::from)
}

fn text(of: &Value) -> String {
    let runs = of["runs"].as_array().into_iter().flatten();
    runs.filter_map(|r| r["text"].as_str()).collect()
}

/// All songs and lists in it, in their order.
fn read(answer: &Value) -> Vec<Found> {
    fn look(of: &Value, found: &mut Vec<Found>) {
        match of {
            Value::Object(all) => {
                for (name, value) in all {
                    match name.as_str() {
                        "musicResponsiveListItemRenderer" => found.extend(row(value)),
                        "musicTwoRowItemRenderer" => found.extend(tile(value)),
                        "playlistPanelVideoRenderer" => found.extend(next(value)),
                        _ => look(value, found),
                    }
                }
            }
            Value::Array(all) => all.iter().for_each(|v| look(v, found)),
            _ => {}
        }
    }
    let mut found = Vec::new();
    look(answer, &mut found);
    found
}

/// `4:18` and `1:06:32` in seconds.
fn length(text: &str) -> Option<f64> {
    let parts: Vec<&str> = text.trim().split(':').collect();
    let digits = |p: &&str| (1..=3).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit());
    if !(2..=3).contains(&parts.len()) || !parts.iter().all(digits) {
        return None;
    }
    let all = parts.iter().filter_map(|p| p.parse::<u32>().ok());
    Some(f64::from(all.fold(0, |sum, p| sum * 60 + p))).filter(|l| *l > 0.0)
}

fn page_type(run: &Value) -> &str {
    let browse = &run["navigationEndpoint"]["browseEndpoint"];
    let of = &browse["browseEndpointContextSupportedConfigs"]["browseEndpointContextMusicConfig"];
    of["pageType"].as_str().unwrap_or_default()
}

/// The name of the album among these, which leads to it.
fn album(runs: &Value) -> Option<String> {
    let runs = runs["runs"].as_array()?;
    let album = runs.iter().find(|r| page_type(r).ends_with("_ALBUM"))?;
    Some(clean(album["text"].as_str()?))
}

/// A line of a list.
fn row(of: &Value) -> Option<Found> {
    let column =
        |n: usize| &of["flexColumns"][n]["musicResponsiveListItemFlexColumnRenderer"]["text"];
    let title = clean(&text(column(0)));
    let second = text(column(1));
    let song = of["playlistItemData"]["videoId"].as_str();
    let song = song.or(first(column(0), "watchEndpoint")["videoId"].as_str());
    if let Some(id) = song.filter(|i| is_song(i)) {
        let fixed = &of["fixedColumns"][0]["musicResponsiveListItemFixedColumnRenderer"]["text"];
        let columns = of["flexColumns"].as_array().map_or(0, Vec::len);
        let album = (1..columns).find_map(|n| album(column(n)));
        return Some(Found::Track(Track {
            id: id.into(),
            title,
            artist: clean(second.split(DOT).next().unwrap_or_default()),
            album: album.unwrap_or_default(),
            length: length(&text(fixed)).or(second.split(DOT).find_map(length)),
            image: image(&of["thumbnail"]),
        }));
    }
    list(
        &of["navigationEndpoint"],
        title,
        &second,
        image(&of["thumbnail"]),
    )
    .map(Found::List)
}

/// One of the squares of a page.
fn tile(of: &Value) -> Option<Found> {
    let (title, second) = (clean(&text(&of["title"])), text(&of["subtitle"]));
    let image = image(&of["thumbnailRenderer"]);
    list(&of["navigationEndpoint"], title, &second, image).map(Found::List)
}

/// One of the songs that come next.
fn next(of: &Value) -> Option<Found> {
    let by = &of["longBylineText"];
    let id = of["videoId"].as_str().filter(|i| is_song(i))?;
    if of["unplayableText"].is_object() {
        return None;
    }
    Some(Found::Track(Track {
        id: id.into(),
        title: clean(&text(&of["title"])),
        artist: clean(text(by).split(DOT).next().unwrap_or_default()),
        album: album(by).unwrap_or_default(),
        length: length(&text(&of["lengthText"])),
        image: image(&of["thumbnail"]),
    }))
}

fn list(to: &Value, title: String, subtitle: &str, image: Option<String>) -> Option<List> {
    let id = to["browseEndpoint"]["browseId"]
        .as_str()
        .filter(|i| is_id(i))?;
    let kind = match id {
        _ if id.starts_with("VL") => Kind::Playlist,
        _ if id.starts_with("MPRE") => Kind::Album,
        _ if id.starts_with("UC") => Kind::Artist,
        _ => return None,
    };
    let parts = subtitle.split(DOT).map(clean).filter(|p| !p.is_empty());
    let parts: Vec<String> = parts.collect();
    Some(List {
        kind,
        id: id.into(),
        title,
        subtitle: parts.join(" · "),
        image,
    })
}

/// The picture of something as one that can be had in any size: without the size it was offered in.
fn image(of: &Value) -> Option<String> {
    let url = first(of, "thumbnails")[0]["url"].as_str()?;
    let key = match url.split_once("/vi/") {
        Some((_, rest)) => {
            let id = rest.split('/').next().filter(|i| is_song(i))?;
            format!("https://i.ytimg.com/vi/{id}")
        }
        None => url.split('=').next()?.into(),
    };
    (!picture(&key, Side::Small).is_empty()).then_some(key)
}

/// Where to have a picture in this size, the best first. Nowhere, for a place that is not YouTube's.
fn picture(key: &str, side: Side) -> Vec<String> {
    let Some((host, path)) = key.strip_prefix("https://").and_then(|r| r.split_once('/')) else {
        return vec![];
    };
    if !path.bytes().all(|b| b.is_ascii_graphic()) {
        return vec![];
    }
    let own = |of: &str| host.strip_suffix(of).is_some_and(|h| h.ends_with('.'));
    if host == "i.ytimg.com" {
        // The others have black bars. Not every film has the large one.
        let sizes = match side {
            Side::Large => &["hq720.jpg", "mqdefault.jpg"][..],
            Side::Small => &["mqdefault.jpg"],
        };
        return sizes.iter().map(|s| format!("{key}/{s}")).collect();
    }
    match own("googleusercontent.com") || own("ggpht.com") {
        // As a JPEG, which the window can read.
        true => vec![format!("{key}=w{0}-h{0}-l90-rj", side.pixels())],
        false => vec![],
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    const GOOGLE: &str = "https://yt3.googleusercontent.com";

    fn runs(parts: &[(&str, &str)]) -> Value {
        let run = |(text, page): &(&str, &str)| {
            let config = json!({"browseEndpointContextMusicConfig": {"pageType": page}});
            json!({"text": text, "navigationEndpoint": {"browseEndpoint": {
                "browseId": "x", "browseEndpointContextSupportedConfigs": config,
            }}})
        };
        json!({"runs": parts.iter().map(run).collect::<Vec<_>>()})
    }

    fn pictured(url: &str) -> Value {
        json!({"musicThumbnailRenderer": {"thumbnail": {"thumbnails": [{"url": url}]}}})
    }

    /// A line as the site has it in a search and, with `fixed`, in a list.
    pub fn line(id: &str, title: &str, by: &[(&str, &str)], fixed: &str) -> Value {
        let column = |t: Value| json!({"musicResponsiveListItemFlexColumnRenderer": {"text": t}});
        json!({"musicResponsiveListItemRenderer": {
            "thumbnail": pictured(&format!("{GOOGLE}/{id}=w60-h60-l90-rj")),
            "flexColumns": [column(runs(&[(title, "")])), column(runs(by))],
            "fixedColumns": [{"musicResponsiveListItemFixedColumnRenderer": {"text": runs(&[(fixed, "")])}}],
            "playlistItemData": {"videoId": id},
        }})
    }

    fn square(id: &str, title: &str) -> Value {
        json!({"musicTwoRowItemRenderer": {
            "title": runs(&[(title, "")]), "subtitle": runs(&[("专辑", ""), (DOT, ""), ("2003年", "")]),
            "thumbnailRenderer": pictured("https://i.ytimg.com/vi/abcdefghijk/hqdefault.jpg?sqp=1"),
            "navigationEndpoint": {"browseEndpoint": {"browseId": id}},
        }})
    }

    /// Notes what it is asked, and answers one after the other.
    fn client(answers: Vec<(u32, Value)>) -> (Client, Arc<Mutex<Vec<Ask>>>) {
        let asked: Arc<Mutex<Vec<Ask>>> = Arc::default();
        let (own, answers) = (asked.clone(), Mutex::new(answers.into_iter()));
        let fetch: Fetch = Arc::new(move |ask| {
            let (url, headers, body) = (ask.url.clone(), ask.headers.clone(), ask.body.clone());
            lock(&own).push(Ask { url, headers, body });
            let (status, answer) = lock(&answers).next()?;
            Some((status, answer.to_string().into_bytes()))
        });
        (Client::new(fetch, None), asked)
    }

    #[test]
    fn a_song_is_read_from_a_line() {
        let by = [
            ("陈默", "P_ARTIST"),
            ("和", ""),
            ("林夜", "P_ARTIST"),
            (DOT, ""),
            ("潮汐", "P_ALBUM"),
            (DOT, ""),
            ("1:03:51", ""),
        ];
        let answer = json!({"a": [{"b": line("abcdefghijk", "月光\n码头", &by, "")}]});
        let expected = Track {
            id: "abcdefghijk".into(),
            title: "月光 码头".into(),
            artist: "陈默和林夜".into(),
            album: "潮汐".into(),
            length: Some(3831.0),
            image: Some(format!("{GOOGLE}/abcdefghijk")),
        };
        assert_eq!(read(&answer), [Found::Track(expected)]);
        // What cannot be played has no id, and what leads nowhere is nothing.
        let mut none = line("", "x", &[], "");
        assert_eq!(read(&none), []);
        none["musicResponsiveListItemRenderer"] = json!({"flexColumns": 7});
        assert_eq!(read(&none), []);
        assert_eq!(read(&Value::Null), []);
    }

    #[test]
    fn only_a_time_is_a_length() {
        assert_eq!(length("4:18"), Some(258.0));
        for no in [
            "",
            "4",
            "4:",
            "播放次数：2059次",
            "0:00",
            "a:10",
            "1:2:3:4",
            "9999999999:00",
        ] {
            assert_eq!(length(no), None, "{no}");
        }
    }

    #[test]
    fn a_search_has_one_kind() {
        let mixed = json!([
            line("abcdefghijk", "歌", &[("人", "")], "3:00"),
            square("MPREb_1", "专辑"),
            square("UC1", "人"),
            square("FEx", "?")
        ]);
        let (client, asked) = client(vec![(200, mixed.clone()), (200, mixed), (500, json!({}))]);
        let songs = client.search(Kind::Song, "海 & 风").unwrap();
        assert_eq!(tracks(songs).len(), 1);
        let albums = client.search(Kind::Album, "x").unwrap();
        let [Found::List(album)] = &albums[..] else {
            panic!("{albums:?}");
        };
        assert_eq!(
            (album.id.as_str(), album.subtitle.as_str()),
            ("MPREb_1", "专辑 · 2003年")
        );
        assert_eq!(
            album.image.as_deref(),
            Some("https://i.ytimg.com/vi/abcdefghijk")
        );
        assert_eq!(client.search(Kind::Song, "x"), Err(Wrong::Silent));
        let asked = lock(&asked);
        assert_eq!(
            asked[0].url,
            "https://music.youtube.com/youtubei/v1/search?prettyPrint=false"
        );
        let body: Value = serde_json::from_slice(asked[0].body.as_ref().unwrap()).unwrap();
        assert_eq!(body["query"], "海 & 风");
        assert!(asked[0]
            .headers
            .iter()
            .all(|h| h.0 != "Cookie" && h.0 != "Authorization"));
    }

    #[test]
    fn a_long_list_is_read_to_its_end() {
        let more = |token: &str| json!({"continuationItemRenderer": {"continuationEndpoint": {"continuationCommand": {"token": token}}}});
        let part = |id: &str, more: Value| json!([line(id, "歌", &[("人", "")], "3:00"), more]);
        let whole = json!({"musicPlaylistShelfRenderer": {"contents": part("aaaaaaaaaaa", more("1"))}, "a": [square("VLx", "别的歌单"), line("xxxxxxxxxxx", "推荐", &[], "")]});
        let next = json!({"onResponseReceivedActions": part("bbbbbbbbbbb", more("2"))});
        // None of these can be played.
        let none = json!({"onResponseReceivedActions": [line("", "x", &[], ""), more("3")]});
        let last = json!({"onResponseReceivedActions": part("ccccccccccc", Value::Null)});
        let (client, asked) = client(vec![
            (200, whole.clone()),
            (200, next.clone()),
            (200, none),
            (200, last),
        ]);
        let ids: Vec<String> = tracks(client.list("VLPL1").unwrap().1)
            .into_iter()
            .map(|t| t.id)
            .collect();
        assert_eq!(ids, ["aaaaaaaaaaa", "bbbbbbbbbbb", "ccccccccccc"]);
        assert_eq!(lock(&asked).len(), 4);
        // One that leads to itself has an end, and is not taken for all there is.
        let (client, asked) = self::client(vec![
            (200, whole.clone()),
            (200, next.clone()),
            (200, next.clone()),
            (200, whole.clone()),
        ]);
        assert_eq!(client.list("VLPL1").unwrap().1.len(), 3);
        assert_eq!(lock(&asked).len(), 3);
        client.list("VLPL1").unwrap();
        assert!(lock(&asked).len() > 3);
        // What the person has to know of is told, and not that there is less.
        for (status, wrong) in [(429, Wrong::Busy), (401, Wrong::SignedOut)] {
            let signed = |answers| {
                let client = self::client(answers).0;
                client.sign(Some(Account(vec![("SAPISID".into(), "own".into())])));
                client
            };
            let client = signed(vec![(200, whole.clone()), (status, json!({}))]);
            assert_eq!(client.list("VLPL1").as_ref(), Err(&wrong));
            let page = json!({"gridRenderer": [square("VLLM", "喜欢"), more("1")]});
            let client = signed(vec![(200, page), (status, json!({}))]);
            assert_eq!(client.library(), Err(wrong));
        }
    }

    #[test]
    fn an_artist_has_the_songs_of_the_shelf_and_the_albums() {
        let page = json!({
            "a": [line("xxxxxxxxxxx", "别的", &[], ""), square("MPREb_1", "专辑"), square("VLx", "歌单"), square("UC2", "人")],
            "musicShelfRenderer": [line("aaaaaaaaaaa", "歌", &[("人", "")], "3:00")],
        });
        let (client, _) = client(vec![(200, page)]);
        let (_, found) = client.list("UC1").unwrap();
        assert!(
            matches!(&found[..], [Found::Track(t), Found::List(l)] if t.id == "aaaaaaaaaaa" && l.id == "MPREb_1")
        );
    }

    #[test]
    fn an_albums_songs_have_what_is_said_above_them() {
        let head = json!({
            "title": runs(&[("潮汐以后", "")]), "straplineTextOne": runs(&[("林夜", "")]),
            "thumbnail": pictured(&format!("{GOOGLE}/cover=w60-h60-s-l90-rj")),
        });
        let page = json!({"head": {"musicResponsiveHeaderRenderer": head}, "x": {"musicShelfRenderer": [line("abcdefghijk", "月光", &[], "3:51")]}, "y": square("MPREb_2", "另一张")});
        let (client, _) = client(vec![(200, page)]);
        let (title, found) = client.list("MPREb_1").unwrap();
        let songs = tracks(found.clone());
        assert_eq!((title.as_str(), found.len()), ("潮汐以后", 1));
        assert_eq!(
            (songs[0].artist.as_str(), songs[0].album.as_str()),
            ("林夜", "潮汐以后")
        );
        assert_eq!(songs[0].image, Some(format!("{GOOGLE}/cover")));
    }

    #[test]
    fn who_signed_in_is_proven_and_nobody_else_is_told() {
        let answer = |known: &str| {
            let params = json!([{"key": "logged_in", "value": known}]);
            json!({"responseContext": {"serviceTrackingParams": [{"params": params}]}, "gridRenderer": [square("VLLM", "喜欢"), square("UC1", "人")]})
        };
        let (client, asked) = client(vec![
            (200, answer("1")),
            (200, answer("0")),
            (401, json!({})),
            (200, json!({})),
        ]);
        let account = Account(vec![
            ("SID".into(), "s".into()),
            ("SAPISID".into(), "own".into()),
        ]);
        client.sign(Some(account));
        let lists = client.library().unwrap();
        assert!(matches!(&lists[..], [Found::List(l)] if l.id == "VLLM"));
        assert_eq!(client.library(), Err(Wrong::SignedOut));
        assert_eq!(client.library(), Err(Wrong::SignedOut));
        client.picture(&format!("{GOOGLE}/x"), Side::Small);
        let asked = lock(&asked);
        let header = |n: usize, name: &str| {
            let own = asked[n].headers.iter().find(|h| h.0 == name);
            own.map(|h| h.1.clone())
        };
        assert_eq!(header(0, "Cookie").unwrap(), "SID=s; SAPISID=own");
        assert!(header(0, "Authorization")
            .unwrap()
            .starts_with("SAPISIDHASH "));
        // The pictures are elsewhere, and are for everybody.
        assert_eq!(asked[3].headers.len(), 0);
        assert!(!Account(vec![("SID".into(), "s".into())]).is_somebody());
        let proof = Account(vec![("SAPISID".into(), "abc".into())]).proof(1_700_000_000);
        // `printf '1700000000 abc https://music.youtube.com' | sha1sum`
        assert_eq!(
            proof.unwrap(),
            "SAPISIDHASH 1700000000_2f3ec011e870f3fbd0238c090c2062c208cead32"
        );
    }

    #[test]
    fn who_asks_too_much_rests_and_stays_signed_in() {
        for status in [403, 429] {
            let (client, asked) = client(vec![(status, json!({})), (200, json!({}))]);
            client.sign(Some(Account(vec![("SAPISID".into(), "own".into())])));
            assert_eq!(client.library(), Err(Wrong::Busy));
            assert!(client.is_signed_in());
            // Nobody is asked meanwhile, whatever it is about.
            assert_eq!(client.search(Kind::Song, "x"), Err(Wrong::Busy));
            assert_eq!(client.similar("abcdefghijk"), Err(Wrong::Busy));
            assert_eq!(lock(&asked).len(), 1);
            lock(&client.about).rests = Some(Instant::now());
            assert_eq!(client.search(Kind::Song, "x"), Ok(vec![]));
        }
    }

    #[test]
    fn what_was_found_is_not_asked_for_again() {
        let one = |id: &str| {
            (
                200,
                json!({"musicPlaylistShelfRenderer": [line(id, "歌", &[("人", "")], "3:00")]}),
            )
        };
        let (client, asked) = client(vec![
            one("aaaaaaaaaaa"),
            one("bbbbbbbbbbb"),
            (500, json!({})),
            one("ccccccccccc"),
            one("ddddddddddd"),
        ]);
        let ids = |found: Vec<Found>| tracks(found).into_iter().map(|t| t.id).collect::<String>();
        for _ in 0..3 {
            assert_eq!(ids(client.search(Kind::Song, "x").unwrap()), "aaaaaaaaaaa");
        }
        assert_eq!(ids(client.search(Kind::Video, "x").unwrap()), "bbbbbbbbbbb");
        // What went wrong is tried again.
        assert_eq!(client.list("VLx"), Err(Wrong::Silent));
        assert_eq!(ids(client.list("VLx").unwrap().1), "ccccccccccc");
        assert_eq!(ids(client.list("VLx").unwrap().1), "ccccccccccc");
        assert_eq!(lock(&asked).len(), 4);
        // Another person has other lists.
        client.sign(None);
        assert_eq!(ids(client.list("VLx").unwrap().1), "ddddddddddd");
    }

    #[test]
    fn not_more_is_kept_than_is_of_use() {
        let answers = (0..KEPT + 2).map(|_| (200, json!([]))).collect();
        let (client, asked) = client(answers);
        for n in 0..=KEPT {
            client.search(Kind::Song, &n.to_string()).unwrap();
        }
        assert_eq!(lock(&client.about).kept.len(), KEPT);
        client.search(Kind::Song, "1").unwrap();
        assert_eq!(lock(&asked).len(), KEPT + 1);
        client.search(Kind::Song, "0").unwrap();
        assert_eq!(lock(&asked).len(), KEPT + 2);
    }

    #[test]
    fn a_picture_is_only_had_from_youtube() {
        let small = |key: &str| picture(key, Side::Small);
        assert_eq!(
            small(&format!("{GOOGLE}/x")),
            [format!("{GOOGLE}/x=w96-h96-l90-rj")]
        );
        assert_eq!(
            picture("https://i.ytimg.com/vi/abcdefghijk", Side::Large).len(),
            2
        );
        for no in [
            "http://yt3.ggpht.com/x",
            "https://evilggpht.com/x",
            "https://ggpht.com.evil.com/x",
            "https://yt3.ggpht.com/a b",
            "x",
        ] {
            assert_eq!(small(no), Vec::<String>::new(), "{no}");
        }
    }

    #[test]
    fn an_address_leads_to_a_song_or_a_list() {
        let read = |text: &str| {
            Link::read(text).map(|l| (l.song.unwrap_or_default(), l.list.unwrap_or_default()))
        };
        let song = |s: &str, l: &str| Some((s.to_string(), l.to_string()));
        assert_eq!(
            read("https://www.youtube.com/watch?v=abcdefghijk&t=3"),
            song("abcdefghijk", "")
        );
        assert_eq!(
            read(" https://youtu.be/abcdefghijk?si=x "),
            song("abcdefghijk", "")
        );
        assert_eq!(
            read("https://youtu.be/abcdefghijk#t=30"),
            song("abcdefghijk", "")
        );
        assert_eq!(
            read("https://youtube.com/live/abcdefghijk#x?list=PL1"),
            song("abcdefghijk", "")
        );
        assert_eq!(
            read("music.youtube.com/playlist?list=PL_1-a"),
            song("", "PL_1-a")
        );
        assert_eq!(
            read("https://youtube.com/watch?v=abcdefghijk&list=RDx"),
            song("abcdefghijk", "")
        );
        assert_eq!(
            read("https://m.youtube.com/shorts/abcdefghijk"),
            song("abcdefghijk", "")
        );
        for no in [
            "AC/DC",
            "https://example.com/watch?v=abcdefghijk",
            "https://youtu.be/",
            "https://youtube.com/watch?v=../../x",
            "晴天",
        ] {
            assert_eq!(read(no), None, "{no}");
        }
    }

    #[test]
    fn the_version_has_the_day() {
        assert_eq!(version(0), "1.19700101.01.00");
        assert_eq!(version(951_782_400), "1.20000229.01.00");
        assert_eq!(version(1_798_243_200), "1.20261226.01.00");
        assert_eq!(version(1_798_761_599), "1.20261231.01.00");
    }
}
