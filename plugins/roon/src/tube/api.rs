//! What YouTube Music is asked, and how its answers are read: searches, lists of songs, what is like a song, and the lists
//! of the person who signed in. It is what the site's own page asks. Nobody wrote down what it answers, so an answer is
//! searched for the things that are known, and all else is passed over.

use std::collections::HashMap;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

use super::deck::Track;
use super::Heard;
use crate::link::{Input, Side};
use crate::lock;
use crate::zones::clean;

const SITE: &str = "https://music.youtube.com";
/// The language that songs are asked for in, whatever the interface is in. In another one many have another title and their
/// musicians another name: 「愛愛愛」 of 方大同 is "Love Love Love" of Khalil Fong then. By those names words are found for them,
/// and films, and it is known again what was heard or has a heart.
const SONGS: &str = "zh-CN";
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
/// The browser is not asked for who signed in more often than this: what it said a moment ago is all it knows.
const AGAIN: Duration = Duration::from_secs(60);
/// What changes something of the person's.
const ADD: &str = "browse/edit_playlist";
const CREATE: &str = "playlist/create";
const WRITES: [&str; 2] = [ADD, CREATE];

pub struct Ask {
    pub url: String,
    pub headers: Vec<(&'static str, String)>,
    /// With one it is sent there, and else something is fetched.
    pub body: Option<Vec<u8>>,
    /// It does something that is not to be done twice, whatever becomes of the connection.
    pub once: bool,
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

    /// The one that stays the same as long as the person is signed in. The site changes others all the time.
    fn own(&self) -> Option<&str> {
        self.cookie("SAPISID").or(self.cookie("__Secure-3PAPISID"))
    }

    /// What proves to the site that the cookies are the asker's own. None when these are nobody's.
    fn proof(&self, now: u64) -> Option<String> {
        let own = self.own()?;
        let hash = crate::win::sha1(format!("{now} {own} {SITE}").as_bytes())?;
        let hash: String = hash.iter().map(|b| format!("{b:02x}")).collect();
        Some(format!("SAPISIDHASH {now}_{hash}"))
    }

    /// Somebody is signed in with them.
    pub fn is_somebody(&self) -> bool {
        self.proof(0).is_some()
    }
}

/// The person who signed in, as others see them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Who {
    pub name: String,
    pub image: Option<String>,
    /// None for who pays for none, and where that is not known.
    pub plan: Option<Plan>,
}

/// What a person pays YouTube for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plan {
    Premium,
    /// Without music, which has ads all the same.
    Lite,
    /// Music alone.
    Music,
}

impl Plan {
    /// As the site calls it.
    pub fn name(self) -> &'static str {
        match self {
            Plan::Premium => "Premium",
            Plan::Lite => "Premium Lite",
            Plan::Music => "Music Premium",
        }
    }

    /// From what is written on the site's own sign, in English.
    fn on_sign(answer: &Value) -> Option<Plan> {
        let sign = first(answer, "topbarLogoRenderer");
        let words = text(&sign["tooltipText"]).to_lowercase();
        if words.contains("premium lite") {
            Some(Plan::Lite)
        } else if words.contains("premium")
            || sign["iconImage"]["iconType"] == "YOUTUBE_PREMIUM_LOGO"
        {
            Some(Plan::Premium)
        } else {
            None
        }
    }

    /// Lite has the sign of what has everything, and no word on it tells them apart. Music does: it is a part of the whole, and
    /// who has Lite is still offered it.
    fn of(sign: Option<Plan>, music: Music) -> Option<Plan> {
        match (sign, music) {
            (Some(Plan::Premium), Music::Offered) => Some(Plan::Lite),
            (None, Music::Paid) => Some(Plan::Music),
            (sign, _) => sign,
        }
    }
}

/// What the menu of music's page says of paying for music.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Music {
    Offered,
    Paid,
    Unknown,
}

impl Music {
    /// Who has it is offered it no more, and has a page of what they pay for. A channel may be on that as well, so neither is
    /// enough alone.
    fn in_menu(answer: &Value) -> Music {
        let has = |icon: &str, page: &str| {
            let is = |of: &Value| of["iconType"] == icon || of["browseId"] == page;
            any(answer, &is)
        };
        if has("UNLIMITED", "SPunlimited") {
            Music::Offered
        } else if has("MONETIZATION_ON", "SPmemberships") {
            Music::Paid
        } else {
            Music::Unknown
        }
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
    /// What the list with this number is.
    pub fn of(id: &str) -> Kind {
        match id {
            _ if id.starts_with("MPRE") => Kind::Album,
            _ if id.starts_with("UC") => Kind::Artist,
            _ => Kind::Playlist,
        }
    }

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

/// A list of the person's own, which songs can be added to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Own {
    pub id: String,
    pub title: String,
    pub image: Option<String>,
    /// The song is in it already, as far as that is told.
    pub has: bool,
}

/// What became of a song that was to be in a list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Added {
    Yes,
    /// It was in it before.
    There,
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

/// Why there are no better cookies for who signed in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unrenewed {
    /// Google wants the person to sign in there as well.
    Nobody,
    /// No WebView2.
    NoWeb,
    Late,
    /// They came, and the site does not know the person by them either.
    Useless,
}

/// Asks the browser that the person signed in with for its cookies. The site gave it others since, and does not take the old
/// ones for ever.
pub type Renew = Arc<dyn Fn() -> Result<Account, Unrenewed> + Send + Sync>;

struct Renewal {
    renew: Renew,
    /// What became of it is told here.
    back: Sender<Input>,
    /// Held while the browser is asked: whoever else needs it waits, and has what came then.
    asked: Mutex<Option<Asked>>,
}

/// When the browser was asked last.
struct Asked {
    /// For which sign-in.
    person: u64,
    when: Instant,
    /// What it had, until the site does not know that either.
    came: Option<Account>,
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
/// Names, and what to ask for each with.
type Names = Vec<(String, String)>;
/// The same, and the language each name is in.
type Genres<'a> = Vec<(String, String, &'a str)>;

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
    renewal: Option<Arc<Renewal>>,
}

impl Client {
    pub fn new(fetch: Fetch, account: Option<Account>) -> Client {
        Client {
            fetch,
            about: Arc::new(Mutex::new(About {
                account,
                ..About::default()
            })),
            renewal: None,
        }
    }

    /// It gets better cookies this way once the site does not know the person any more, before it says so.
    pub fn renewing(self, renew: Renew, back: Sender<Input>) -> Client {
        let asked = Mutex::default();
        let renewal = Renewal { renew, back, asked };
        Client {
            renewal: Some(Arc::new(renewal)),
            ..self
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

    pub fn account(&self) -> Option<Account> {
        lock(&self.about).account.clone()
    }

    /// The browser has these by now. They are taken when they are newer ones of the same person, who may have left or be another
    /// since they were read.
    pub fn freshen(&self, account: &Account) -> bool {
        let mut about = lock(&self.about);
        let is_newer = |own: &Account| own.own() == account.own() && own != account;
        let fits = about.account.as_ref().is_some_and(is_newer);
        if fits {
            about.account = Some(account.clone());
        }
        fits
    }

    /// Whether there is another account now than this one, which the site did not know. Takes as long as the browser does.
    fn renews(&self, was: &Account) -> bool {
        let Some(renewal) = &self.renewal else {
            return false;
        };
        let mut asked = lock(&renewal.asked);
        let person = {
            let about = lock(&self.about);
            match &about.account {
                // The person left.
                None => return false,
                // They signed in anew, the page that plays had newer ones, or somebody else asked the browser before.
                Some(now) if now != was => return true,
                Some(_) => about.accounts,
            }
        };
        let recent = |a: &&mut Asked| a.person == person && a.when.elapsed() < AGAIN;
        if let Some(last) = asked.as_mut().filter(recent) {
            if last.came.take_if(|came| came == was).is_some() {
                self.tell(renewal, Err(Unrenewed::Useless));
            }
            return false;
        }
        let came = (renewal.renew)();
        *asked = Some(Asked {
            person,
            when: Instant::now(),
            came: came.clone().ok(),
        });
        let mut about = lock(&self.about);
        // It took a while, and what the person did meanwhile counts. What the page that plays had meanwhile is not that.
        if about.account.is_none() || about.accounts != person {
            return about.account.is_some();
        }
        let how = came.map(|account| about.account = Some(account));
        self.tell(renewal, how);
        about.account.as_ref() != Some(was)
    }

    fn tell(&self, renewal: &Renewal, how: Result<(), Unrenewed>) {
        let _ = renewal.back.send(Input::Tube(Heard::Renewed(how)));
    }

    /// What is kept of this, or else what `ask` gets, which also tells whether that is all of it. What is kept is good for the
    /// language it came in, which `ask` is told: the interface may be in another one by then.
    fn keeps(
        &self,
        of: String,
        ask: impl FnOnce(&'static str) -> Result<(Content, bool), Wrong>,
    ) -> Result<Content, Wrong> {
        let tongue = lang::tag();
        let of = format!("{of}\n{tongue}");
        let accounts = {
            let mut about = lock(&self.about);
            about.kept.retain(|k| k.when.elapsed() < FRESH);
            if let Some(kept) = about.kept.iter().find(|k| k.of == of) {
                return Ok(kept.content.clone());
            }
            about.accounts
        };
        let (content, whole) = ask(tongue)?;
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

    /// For songs.
    fn ask(&self, what: &str, body: Value) -> Result<Value, Wrong> {
        self.ask_in(SONGS, what, body, false)
    }

    /// In this language, which is that of the interface for what is only to be read. With `own` an answer for nobody is none.
    fn ask_in(&self, tongue: &str, what: &str, body: Value, own: bool) -> Result<Value, Wrong> {
        let once = || {
            if let Err(wrong) = self.may_ask() {
                return (Err(wrong), None);
            }
            let version = version(seconds());
            let client = json!({"clientName": "WEB_REMIX", "clientVersion": version, "hl": tongue});
            let (ask, account) = self.asking(client, what, body.clone());
            let answer = match self.answer(&ask, account.is_some()) {
                Ok(answer) if own && !knows(&answer) => Err(Wrong::SignedOut),
                answer => answer,
            };
            (answer, account)
        };
        // What came is always tried, and only then is the person nobody. This ends: there are others only once the person signed
        // in anew, or from the browser and from the page that plays, and those have some once in a minute.
        loop {
            match once() {
                (Err(Wrong::SignedOut), Some(account)) if self.renews(&account) => {}
                (answer, _) => return answer,
            }
        }
    }

    /// What to send, and who asks it, if somebody does.
    fn asking(&self, client: Value, what: &str, mut body: Value) -> (Ask, Option<Account>) {
        let now = seconds();
        body["context"] = json!({"client": client});
        let mut headers = vec![
            ("Content-Type", "application/json".into()),
            ("Origin", SITE.into()),
        ];
        let account = lock(&self.about).account.clone();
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
            once: WRITES.contains(&what),
        };
        (ask, account)
    }

    fn may_ask(&self) -> Result<(), Wrong> {
        let rests = lock(&self.about).rests;
        match rests.is_some_and(|until| Instant::now() < until) {
            true => Err(Wrong::Busy),
            false => Ok(()),
        }
    }

    fn answer(&self, ask: &Ask, signed: bool) -> Result<Value, Wrong> {
        match (self.fetch)(ask) {
            Some((200, answer)) => serde_json::from_slice(&answer).map_err(|_| Wrong::Silent),
            Some((401, _)) if signed => Err(Wrong::SignedOut),
            // This one list is not theirs to change. All else can be asked.
            Some((403, _)) if ask.once => Err(Wrong::Silent),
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
        let ask = |tongue: &str| {
            let body = json!({"query": text, "params": kind.filter()});
            let mut found = read(&match kind {
                Kind::Song | Kind::Video => self.ask("search", body)?,
                _ => self.ask_in(tongue, "search", body, false)?,
            });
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
        let (mut title, found) = self.list_while(id, &|| true)?;
        let tongue = lang::tag();
        if tongue != SONGS && !id.starts_with("UC") {
            // Those the site made are called something else in each language. An artist's page was read in it already.
            let own = self.ask_in(tongue, "browse", json!({"browseId": id}), false);
            let own = own.map(|page| heading(head(&page))).unwrap_or_default();
            title = Some(own).filter(|t| !t.is_empty()).unwrap_or(title);
        }
        Ok((title, found))
    }

    pub fn list_while(&self, id: &str, wanted: &dyn Fn() -> bool) -> Result<Content, Wrong> {
        let ask = |tongue: &str| self.read_list(id, tongue, wanted);
        self.keeps(format!("list {id}"), ask)
    }

    fn read_list(
        &self,
        id: &str,
        tongue: &str,
        wanted: &dyn Fn() -> bool,
    ) -> Result<(Content, bool), Wrong> {
        // One that is not shown to who asks is a page without anything, and no error. An empty one has its name at least.
        let blank = |answer: &Value| {
            head(answer).is_null() && first(answer, "musicPlaylistShelfRenderer").is_null()
        };
        let mut answer = self.ask("browse", json!({"browseId": id}))?;
        if id.starts_with("VL") && blank(&answer) {
            if self.is_signed_in() && !knows(&answer) {
                answer = self.ask_in(SONGS, "browse", json!({"browseId": id}), true)?;
            }
            if blank(&answer) {
                return Err(Wrong::Silent);
            }
        }
        let top = head(&answer);
        let mut title = heading(top);
        // The page has more than what was asked for: songs and lists that the site thinks of.
        let shelf = match id.starts_with("VL") {
            true => first(&answer, "musicPlaylistShelfRenderer"),
            false => first(&answer, "musicShelfRenderer"),
        };
        let mut found = read(shelf);
        found.retain(|f| matches!(f, Found::Track(_)));
        if id.starts_with("UC") {
            // Under each album is what kind of one it is.
            let own = match tongue {
                SONGS => None,
                _ => Some(self.ask_in(tongue, "browse", json!({"browseId": id}), false)),
            };
            let albums_of = |page: &Value| {
                let mut all = read(page);
                all.retain(|f| matches!(f, Found::List(l) if l.kind == Kind::Album));
                all
            };
            let mut albums = albums_of(&answer);
            let mut whole = own.is_none();
            if let Some(Ok(page)) = own {
                title = Some(heading(head(&page)))
                    .filter(|t| !t.is_empty())
                    .unwrap_or(title);
                let is = |a: &Found, b: &Found| matches!((a, b), (Found::List(a), Found::List(b)) if a.id == b.id);
                let mut here = albums_of(&page);
                // One that is missing there stays as it is.
                albums.retain(|a| !here.iter().any(|h| is(h, a)));
                whole = albums.is_empty();
                here.append(&mut albums);
                albums = here;
            }
            found.extend(albums);
            // Without an answer in this language, or one that lacks the albums, it is asked for again the next time.
            return Ok(((title, found), whole));
        }
        let whole = self.read_on(SONGS, on(shelf), &mut found, wanted)?;
        found.retain(|f| matches!(f, Found::Track(_)));
        if found.is_empty() && !whole {
            return Err(Wrong::Silent);
        }
        found.truncate(MOST);
        if id.starts_with("MPRE") {
            // What all songs of an album have is said once, above them.
            let (artist, image) = (clean(&text(&top["straplineTextOne"])), image(top));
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
    fn read_on(
        &self,
        tongue: &str,
        mut next: Option<String>,
        found: &mut Vec<Found>,
        wanted: &dyn Fn() -> bool,
    ) -> Result<bool, Wrong> {
        let mut asked = Vec::new();
        while let Some(token) = next.take().filter(|_| found.len() < MOST) {
            if asked.len() == PARTS || asked.contains(&token) {
                return Ok(false);
            }
            // Losing interest discards the list. A lost connection can still give us part of it.
            if !wanted() {
                return Err(Wrong::Silent);
            }
            let body = json!({"continuation": token});
            let more = match self.ask_in(tongue, "browse", body, false) {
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
    pub fn library(&self, wanted: &dyn Fn() -> bool) -> Result<Vec<Found>, Wrong> {
        let body = json!({"browseId": "FEmusic_liked_playlists"});
        let tongue = lang::tag();
        let answer = self.ask_in(tongue, "browse", body, true)?;
        let mut found = read(&answer);
        let more = on(first(&answer, "gridRenderer"));
        self.read_on(tongue, more, &mut found, wanted)?;
        found.retain(|f| matches!(f, Found::List(l) if l.kind == Kind::Playlist));
        // There may be other songs in them by now, too.
        let is_playlist = |k: &Kept| k.of.starts_with("list VL");
        lock(&self.about).kept.retain(|k| !is_playlist(k));
        Ok(found)
    }

    /// The lists that this song can be added to.
    pub fn own_lists(&self, song: &str) -> Result<Vec<Own>, Wrong> {
        let body = json!({"videoIds": [song], "excludeWatchLater": true});
        let answer = self.ask_in(lang::tag(), "playlist/get_add_to_playlist", body, false)?;
        let one = |of: &Value| {
            let id = first(of, "playlistId").as_str()?;
            let title = clean(&text(&of["title"]));
            let own = Own {
                id: id.strip_prefix("VL").unwrap_or(id).into(),
                title,
                image: image(of),
                has: of["containsSelectedVideos"] == "ALL",
            };
            (!own.title.is_empty()).then_some(own)
        };
        let told = named(&answer, "playlistAddToOptionRenderer").into_iter();
        let mut own: Vec<Own> = told.filter_map(one).collect();
        if own.is_empty() {
            // Those on the shelf do as well. Which of them the song is in is not known then.
            let lists = self.library(&|| true)?.into_iter();
            own = lists
                .filter_map(|f| match f {
                    Found::List(l) => Some(Own {
                        id: l.id.strip_prefix("VL").unwrap_or(&l.id).into(),
                        title: l.title,
                        image: l.image,
                        has: false,
                    }),
                    Found::Track(_) => None,
                })
                .collect();
        }
        // Songs they like, and what they put off, which the site fills by itself.
        own.retain(|o| !matches!(o.id.as_str(), "LM" | "SE" | "WL"));
        Ok(own)
    }

    /// Adds a song to the end of a list.
    pub fn add(&self, list: &str, song: &str) -> Result<Added, Wrong> {
        let body = json!({"playlistId": list, "actions": [{
            "action": "ACTION_ADD_VIDEO", "addedVideoId": song,
            "dedupeOption": "DEDUPE_OPTION_CHECK",
        }]});
        let answer = self.ask(ADD, body)?;
        let asks = |of: &Value| {
            let names = of.as_object().into_iter().flat_map(|o| o.keys());
            names.into_iter().any(|n| n.starts_with("confirmDialog"))
        };
        if answer["status"] == "STATUS_SUCCEEDED" {
            self.changes();
            Ok(Added::Yes)
        } else if any(&answer, &asks) {
            // The page would ask whether it is to be there twice.
            Ok(Added::There)
        } else {
            Err(Wrong::Silent)
        }
    }

    /// Makes a list with this song in it, which only the person can see.
    pub fn create(&self, title: &str, song: &str) -> Result<(), Wrong> {
        let body = json!({"title": title, "privacyStatus": "PRIVATE", "videoIds": [song]});
        let answer = self.ask(CREATE, body)?;
        first(&answer, "playlistId").as_str().ok_or(Wrong::Silent)?;
        self.changes();
        Ok(())
    }

    /// What is kept of a list is not what is in it any more.
    fn changes(&self) {
        lock(&self.about).kept.clear();
    }

    /// Songs the first page offers: to who signed in, for them, and else what is heard where they are.
    pub fn home(&self) -> Result<Vec<Track>, Wrong> {
        let answer = self.ask("browse", json!({"browseId": "FEmusic_home"}))?;
        Ok(tracks(read(&answer)))
    }

    /// Songs that who signed in said they like, the latest of them.
    pub fn liked(&self) -> Result<Vec<Track>, Wrong> {
        let answer = self.ask_in(SONGS, "browse", json!({"browseId": "VLLM"}), true)?;
        Ok(tracks(read(first(&answer, "musicPlaylistShelfRenderer"))))
    }

    /// The songs of a musician that are heard most, and whom others hear who hear them.
    pub fn musician(&self, id: &str) -> Result<(Vec<Track>, Names), Wrong> {
        let answer = self.ask("browse", json!({"browseId": id}))?;
        let songs = tracks(read(first(&answer, "musicShelfRenderer")));
        let other = |f| match f {
            Found::List(l) if l.kind == Kind::Artist && l.id != id => Some((l.title, l.id)),
            _ => None,
        };
        let others = read(&answer).into_iter().filter_map(other).collect();
        Ok((songs, others))
    }

    /// The genres there are: names, what to ask for each with, which is the same in every language, and the language the name
    /// is in. That is this one, or Chinese where it has none. And whether the site answered in this one.
    pub fn genres<'a>(&self, tongue: &'a str) -> Result<(Genres<'a>, bool), Wrong> {
        let named = |(name, id): (String, String)| Some((genre(&name)?.to_string(), id));
        // Only the Chinese names tell which are languages.
        let all: Names = self
            .genres_in(SONGS)?
            .into_iter()
            .filter_map(named)
            .collect();
        if tongue == SONGS {
            let all = all.into_iter().map(|(name, id)| (name, id, SONGS));
            return Ok((all.collect(), true));
        }
        // Without an answer in this one they are still genres to choose from.
        let own = self.genres_in(tongue);
        let answered = own.is_ok();
        let own: HashMap<String, String> = own
            .unwrap_or_default()
            .into_iter()
            .map(|(name, id)| (id, name))
            .collect();
        let called = |(name, id): (String, String)| match own.get(&id) {
            Some(own) if !own.is_empty() => (own.clone(), id, tongue),
            _ => (name, id, SONGS),
        };
        Ok((all.into_iter().map(called).collect(), answered))
    }

    fn genres_in(&self, tongue: &str) -> Result<Names, Wrong> {
        let body = json!({"browseId": "FEmusic_moods_and_genres"});
        let answer = self.ask_in(tongue, "browse", body, false)?;
        // Before them are the moods, which are no kind of music.
        let grids = named(&answer, "gridRenderer");
        let all = grids
            .last()
            .map(|g| named(g, "musicNavigationButtonRenderer"));
        let one = |of: &Value| {
            let name = clean(&text(&of["buttonText"]));
            let id = of["clickCommand"]["browseEndpoint"]["params"].as_str()?;
            Some((name, id.to_string()))
        };
        Ok(all.into_iter().flatten().filter_map(one).collect())
    }

    /// Songs of a genre, and how often each was heard.
    pub fn genre(&self, id: &str) -> Result<Vec<(Track, f64)>, Wrong> {
        let body = json!({"browseId": "FEmusic_moods_and_genres_category", "params": id});
        let answer = self.ask("browse", body)?;
        let one = |of: &Value| match row(of)? {
            Found::Track(track) => {
                let line = &of["flexColumns"][1]["musicResponsiveListItemFlexColumnRenderer"];
                let line = text(&line["text"]);
                let times = line.split(DOT).find_map(times);
                Some((track, times.unwrap_or(0.0)))
            }
            Found::List(_) => None,
        };
        let all = named(&answer, "musicResponsiveListItemRenderer").into_iter();
        Ok(all.filter_map(one).collect())
    }

    /// The song with this id.
    pub fn song(&self, id: &str) -> Result<Track, Wrong> {
        let ask = |_: &str| {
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

    /// The film to this song: the same song, heard and seen as in that. None when there is none.
    pub fn film(&self, song: &Track) -> Result<Option<Track>, Wrong> {
        self.may_ask()?;
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let version = version(now.map_or(0, |n| n.as_secs())).replacen('1', "2", 1);
        // YouTube itself, which finds films better than its music does. It is not told who asks. Nobody sees what it says, and the
        // song has the names it has in that language.
        let body = json!({
            "context": {"client": {"clientName": "WEB", "clientVersion": version, "hl": SONGS}},
            "query": format!("{} {} MV", song.artist, song.title),
            // Videos only.
            "params": "EgIQAQ==",
        });
        let ask = Ask {
            url: "https://www.youtube.com/youtubei/v1/search?prettyPrint=false".into(),
            headers: vec![("Content-Type", "application/json".into())],
            body: Some(body.to_string().into_bytes()),
            once: false,
        };
        Ok(film(&self.answer(&ask, false)?, song))
    }

    /// Who signed in: the name, and the picture as a key for [`Self::picture`]. What they pay for is [`Self::plan`], which wants
    /// what is said of music here.
    pub fn who(&self) -> Result<(Who, Music), Wrong> {
        let answer = self.ask_in(lang::tag(), "account/account_menu", json!({}), true)?;
        let own = first(&answer, "activeAccountHeaderRenderer");
        let name = clean(&text(&own["accountName"]));
        match name.is_empty() {
            true => Err(Wrong::Silent),
            false => {
                let (image, plan) = (image(&own["accountPhoto"]), None);
                Ok((Who { name, image, plan }, Music::in_menu(&answer)))
            }
        }
    }

    /// What the person pays for, as YouTube's front page has it, which knows more than music's menu. Music's own address has
    /// that page too, so that nobody else is sent who asks. Nothing hangs on it: when it is not told, all else is asked on.
    pub fn plan(&self, music: Music) -> Option<Plan> {
        Plan::of(self.front(), music)
    }

    fn front(&self) -> Option<Plan> {
        self.may_ask().ok()?;
        let version = version(seconds()).replacen("1.", "2.", 1);
        let client = json!({"clientName": "WEB", "clientVersion": version, "hl": "en"});
        let (ask, _) = self.asking(client, "browse", json!({"browseId": "FEwhat_to_watch"}));
        match (self.fetch)(&ask)? {
            (200, answer) => Plan::on_sign(&serde_json::from_slice(&answer).ok()?),
            _ => None,
        }
    }

    /// A cover. `key` is what [`Track::image`] and [`List::image`] have.
    pub fn picture(&self, key: &str, side: Side) -> Option<Vec<u8>> {
        picture(key, side).into_iter().find_map(|url| {
            let (headers, body) = (vec![], None);
            let (status, picture) = (self.fetch)(&Ask {
                url,
                headers,
                body,
                once: false,
            })?;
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
    let (year, month, date) = date(now);
    format!("1.{year:04}{month:02}{date:02}.01.00")
}

/// The year, the month and the day at so many seconds since 1970, in Greenwich.
pub fn date(now: u64) -> (u64, u64, u64) {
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
    (era * 400 + year + next, month, date)
}

/// Whether the site knew who asked.
fn knows(answer: &Value) -> bool {
    let about = &answer["responseContext"]["serviceTrackingParams"];
    let all = about.as_array().into_iter().flatten();
    let mut all = all.flat_map(|s| s["params"].as_array().into_iter().flatten());
    !all.any(|p| p["key"] == "logged_in" && p["value"] == "0")
}

pub fn seconds() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |n| n.as_secs())
}

/// Whether there is such a thing, wherever it is.
fn any(of: &Value, is: &dyn Fn(&Value) -> bool) -> bool {
    match of {
        Value::Object(all) => is(of) || all.values().any(|v| any(v, is)),
        Value::Array(all) => all.iter().any(|v| any(v, is)),
        _ => false,
    }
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

/// All things of this name, in their order, and none that is in another one.
fn named<'a>(of: &'a Value, name: &str) -> Vec<&'a Value> {
    fn look<'a>(of: &'a Value, name: &str, all: &mut Vec<&'a Value>) {
        match of {
            Value::Object(own) => own.iter().for_each(|(key, value)| match key == name {
                true => all.push(value),
                false => look(value, name, all),
            }),
            Value::Array(own) => own.iter().for_each(|v| look(v, name, all)),
            _ => {}
        }
    }
    let mut all = Vec::new();
    look(of, name, &mut all);
    all
}

// One language: what the site calls genres in Chinese.
/// What to call a genre, of which the site leaves some in English. None for what is no kind of music.
fn genre(name: &str) -> Option<&str> {
    match name {
        "" | "Decades" => None,
        // What is heard there is all from the West.
        "Pop" | "流行音乐" => Some("欧美流行音乐"),
        "Taiwan music" => Some("台湾音乐"),
        // All that is sung in a language is no kind of music either.
        "Thai" | "Indonesian" => None,
        name => Some(name).filter(|n| !n.ends_with('语')),
    }
}

// One language: what the site writes in each.
/// `1.2亿次观看` and `120M views` as a number.
fn times(text: &str) -> Option<f64> {
    let text = text.trim();
    let ends = ["次观看", " views", " view", " plays", " play"];
    let number = ends.iter().find_map(|e| text.strip_suffix(e))?.trim();
    let of = [('亿', 1e8), ('万', 1e4), ('K', 1e3), ('M', 1e6), ('B', 1e9)];
    let of = of
        .iter()
        .find_map(|(sign, of)| Some((number.strip_suffix(*sign)?, *of)));
    let (number, of) = of.unwrap_or((number, 1.0));
    let number: f64 = number.trim().replace(',', "").parse().ok()?;
    Some(number * of)
}

/// What to ask for the rest of a list with.
fn on(of: &Value) -> Option<String> {
    let token = &first(first(of, "continuationItemRenderer"), "continuationCommand")["token"];
    let older = &first(of, "nextContinuationData")["continuation"];
    token.as_str().or(older.as_str()).map(String::from)
}

fn text(of: &Value) -> String {
    if let Some(whole) = of["simpleText"].as_str() {
        return whole.into();
    }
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

/// What is at the top of a page.
fn head(page: &Value) -> &Value {
    first(page, "musicResponsiveHeaderRenderer")
}

/// What that page is called.
fn heading(head: &Value) -> String {
    clean(&text(&head["title"]))
}

/// The name of the album among these, which leads to it.
fn album(runs: &Value) -> Option<String> {
    let runs = runs["runs"].as_array()?;
    let album = runs.iter().find(|r| page_type(r).ends_with("_ALBUM"))?;
    Some(clean(album["text"].as_str()?))
}

/// The first musician among these, and the id of their page.
fn by(runs: &Value) -> Option<(String, String)> {
    let runs = runs["runs"].as_array()?;
    let by = runs.iter().find(|r| page_type(r).ends_with("_ARTIST"))?;
    let id = by["navigationEndpoint"]["browseEndpoint"]["browseId"].as_str()?;
    let name = clean(by["text"].as_str()?);
    (is_id(id) && !name.is_empty()).then(|| (name, id.into()))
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
            by: by(column(1)),
            album: album.unwrap_or_default(),
            length: length(&text(fixed)).or(second.split(DOT).find_map(length)),
            image: image(&of["thumbnail"]),
            film: is_film(of),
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
    let line = &of["longBylineText"];
    let id = of["videoId"].as_str().filter(|i| is_song(i))?;
    if of["unplayableText"].is_object() {
        return None;
    }
    Some(Found::Track(Track {
        id: id.into(),
        title: clean(&text(&of["title"])),
        artist: clean(text(line).split(DOT).next().unwrap_or_default()),
        by: by(line),
        album: album(line).unwrap_or_default(),
        length: length(&text(&of["lengthText"])),
        image: image(&of["thumbnail"]),
        film: is_film(of),
    }))
}

/// Whether something to play has a picture that moves. Of one that is not known it is not told.
fn is_film(of: &Value) -> bool {
    let kind = first(of, "musicVideoType").as_str();
    kind.is_some_and(|k| k != "MUSIC_VIDEO_TYPE_ATV")
}

/// The film the musicians made to a song, among what YouTube found for it. None rather than another's.
fn film(answer: &Value, song: &Track) -> Option<Track> {
    fn look<'a>(of: &'a Value, found: &mut Vec<&'a Value>) {
        match of {
            Value::Object(all) => all.iter().for_each(|(name, value)| {
                if name == "videoRenderer" {
                    found.push(value);
                } else {
                    look(value, found);
                }
            }),
            Value::Array(all) => all.iter().for_each(|v| look(v, found)),
            _ => {}
        }
    }
    // One language: brackets in titles of songs.
    // Of 「Lover (Remix)」 and 「晴天 - Live」 what comes before.
    let end = song.title.find(['(', '（', '[', '【']).filter(|n| *n > 0);
    let title = &song.title[..end.unwrap_or(song.title.len())];
    let title = title.split(" - ").next().unwrap_or_default();
    let by = musicians(&song.artist);
    let own = plain(&song.title);
    let mut found = Vec::new();
    look(answer, &mut found);
    let worth = |of: &Value| {
        let (called, owner) = (text(&of["title"]), plain(&text(&of["ownerText"])));
        // Others have songs of the same name, and the same musicians have other songs.
        let theirs = |of: &str| by.iter().any(|b| of.contains(b.as_str()));
        let right = is_named(&called, title, &by) && (theirs(&owner) || theirs(&plain(&called)));
        let called = plain(&called);
        let has = |words: &[&str]| words.iter().any(|w| called.contains(w) && !own.contains(w));
        let badges = of["ownerBadges"].to_string();
        let artists = badges.contains("BADGE_STYLE_TYPE_VERIFIED_ARTIST");
        // One language: words in the titles of films.
        let says = has(&["musicvideo", "mv", "official", "官方", "完整版"]);
        let films = has(&["musicvideo", "mv"]);
        let other = has(&[
            "live",
            "现场",
            "演唱会",
            "cover",
            "翻唱",
            "karaoke",
            "伴奏",
            "卡拉ok",
            "lyric",
            "歌词",
            "动态歌词",
            "teaser",
            "预告",
            "reaction",
            "reacts",
            "dance",
            "舞蹈",
            "practice",
            "behind",
            "花絮",
            "making",
            "audio",
            "音频",
            "sped",
            "slowed",
            "8d",
            "hour",
            "小时",
            "remix",
            "instrumental",
            "tutorial",
            "教学",
            "shorts",
            "visualizer",
            "visualiser",
        ]);
        // What is far longer is a film with the song in it, and what is far shorter a part of one.
        let fits = match (length(&text(&of["lengthText"])), song.length) {
            (Some(film), Some(song)) => (0.7..2.5).contains(&(film / song)),
            (Some(_), None) => true,
            // Live just now.
            (None, _) => false,
        };
        let known = artists || badges.contains("BADGE_STYLE_TYPE_VERIFIED");
        let right = right && fits && !other && (artists || says && known);
        right.then_some(u8::from(films) + u8::from(artists))
    };
    let mut best: Option<(u8, &Value)> = None;
    for of in found {
        // Among those as good, YouTube's own first.
        if let Some(worth) = worth(of).filter(|w| best.is_none_or(|b| *w > b.0)) {
            best = Some((worth, of));
        }
    }
    let of = best?.1;
    Some(Track {
        id: of["videoId"].as_str().filter(|i| is_song(i))?.into(),
        length: length(&text(&of["lengthText"])),
        film: true,
        ..song.clone()
    })
}

/// Only its letters and digits, small and in the simplified writing.
fn plain(text: &str) -> String {
    // One language: a letter in titles of songs.
    // Titles of songs have the letters 「ㄧ」 and 「⼀」 for the number, which look the same.
    let text = text.to_lowercase().replace(['\u{3127}', '\u{2f00}'], "一");
    let text = crate::win::in_script(&text, true);
    text.chars().filter(|c| c.is_alphanumeric()).collect()
}

// One language: words in the titles of films.
/// What tells nothing of which song it is.
const NOISE: [&str; 13] = [
    "official",
    "music",
    "video",
    "mv",
    "m",
    "v",
    "hd",
    "4k",
    "hq",
    "the",
    "官方",
    "完整版",
    "高清",
];

/// What is before and after each word for that somebody else sings along, of a text in small letters. Without anybody after
/// it, it is a word like any other: 「No Small Feat」. `noise` is nobody after one that is not written as short for something.
fn by_guests(text: &str, noise: &[&str]) -> Vec<String> {
    let text = format!(" {text}");
    let text = text.replace(" feat.", " feat. ").replace(" ft.", " ft. ");
    let mut parts = vec![String::new()];
    let words: Vec<&str> = text.split_whitespace().collect();
    for (n, word) in words.iter().enumerate() {
        let is_guests = match *word {
            "feat." | "ft." | "featuring" => n + 1 < words.len(),
            // A letter may be somebody's name.
            "feat" | "ft" => words[n + 1..]
                .iter()
                .map(|w| plain(w))
                .any(|w| w.chars().count() == 1 || !w.is_empty() && !noise.contains(&w.as_str())),
            _ => false,
        };
        if is_guests {
            parts.push(String::new());
        } else if let Some(part) = parts.last_mut() {
            part.push_str(word);
            part.push(' ');
        }
    }
    parts
}

/// Each of 「周杰伦, 费玉清」 and 「A & B feat. C」.
fn musicians(all: &str) -> Vec<String> {
    // One language: what stands between names.
    let all = by_guests(&all.to_lowercase(), &[]).join(",");
    let each = all.split([',', '，', '、', '&', '/', ';', '·']).map(plain);
    each.filter(|m| !m.is_empty()).collect()
}

/// Whether a film that is called this is to a song with this title, and not only to one with that in it: 「Love Story」 is not
/// 「Love」. Titles have the musicians, what kind of film it is and often the name in another language around it.
fn is_named(called: &str, title: &str, by: &[String]) -> bool {
    /// Marks within a title, and none between it and what is around it: 「Hello, Goodbye」 is not 「Hello」.
    // One language: marks in titles of songs.
    const WITHIN: &str = "&.-,!?，！？、…";
    let whole = plain(title);
    if whole.is_empty() {
        return false;
    }
    let called = crate::win::in_script(&called.to_lowercase(), true);
    // The parts of 「don't」 belong together.
    let called = called.replace(['\'', '’'], "");
    // What the title has itself, as 「24/7」 does, does not end it.
    let within = |c: char| WITHIN.contains(c) || title.contains(c);
    let marks = |c: char| !c.is_alphanumeric() && !c.is_whitespace() && !within(c);
    let parts = called.split(marks).flat_map(|p| p.split(" - "));
    // A title may have that word too.
    let mut parts = parts.flat_map(|p| [vec![p.into()], by_guests(p, &NOISE)].concat());
    // A title may have such words too.
    parts.any(|part| is_part(&part, &whole, by, &NOISE) || is_part(&part, &whole, by, &[]))
}

/// Whether this is the title, without who sings and these words, or has it beside the name in another language.
fn is_part(part: &str, title: &str, by: &[String], noise: &[&str]) -> bool {
    // The words of one script that are beside each other, and all of the part.
    let (mut runs, mut whole) = (Vec::<(bool, String)>::new(), String::new());
    for word in part.split_whitespace() {
        let mut word = plain(word);
        // Who sings is often written right before it.
        for own in by.iter().filter(|b| !b.is_ascii()) {
            word = match word.strip_prefix(own.as_str()) {
                Some(rest) if word != title => rest.into(),
                _ => word,
            };
        }
        if word.is_empty() || noise.contains(&word.as_str()) {
            continue;
        }
        whole.push_str(&word);
        match runs.last_mut() {
            // In Chinese a space is between names, and else between the words of one.
            Some((true, run)) if word.is_ascii() => run.push_str(&word),
            _ => runs.push((word.is_ascii(), word)),
        }
    }
    let bare = |run: &str| {
        let mut own = by.iter().filter(|b| b.is_ascii());
        run == title || own.any(|b| run.strip_prefix(b.as_str()) == Some(title))
    };
    bare(&whole) || runs.iter().any(|(_, run)| bare(run))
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
            Side::Screen | Side::Large => &["hq720.jpg", "mqdefault.jpg"][..],
            Side::Middle | Side::Small => &["mqdefault.jpg"],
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
    use lang::Lang;
    use std::sync::mpsc::{channel, Receiver};

    /// What YouTube has of one that was found: `badge` is its owner's.
    pub fn video(id: &str, title: &str, by: &str, badge: &str, length: &str) -> Value {
        json!({"videoRenderer": {
            "videoId": id.repeat(11),
            "title": {"runs": [{"text": title}]},
            "ownerText": {"runs": [{"text": by}]},
            "ownerBadges": [{"metadataBadgeRenderer": {"style": badge}}],
            "lengthText": {"simpleText": length},
        }})
    }

    #[test]
    fn everybody_who_sings_is_known() {
        for all in [
            "A & B feat. C",
            "A, B ft.C",
            "A、B featuring C",
            "A/B feat C",
        ] {
            assert_eq!(musicians(all), ["a", "b", "c"], "{all}");
        }
        assert_eq!(musicians("Little Feat"), ["littlefeat"]);
        for all in ["A & B feat. V", "A & B feat V", "A & B ft.V"] {
            assert_eq!(musicians(all), ["a", "b", "v"], "{all}");
        }
        assert_eq!(musicians("A feat. The Music"), ["a", "themusic"]);
    }

    #[test]
    fn a_film_is_named_after_its_song() {
        let is = |called: &str, title: &str, by: &str| is_named(called, title, &musicians(by));
        for (called, title, by) in [
            ("Taylor Swift - Love Story", "Love Story", "Taylor Swift"),
            (
                "Ed Sheeran Perfect (Official Music Video)",
                "Perfect",
                "Ed Sheeran",
            ),
            (
                "林俊傑 JJ Lin - 修煉愛情 Practice Love (華納official 官方完整版MV)",
                "修煉愛情",
                "林俊傑",
            ),
            ("周杰倫晴天 MV", "晴天", "周杰倫"),
            (
                "周杰倫 Jay Chou【給我一首歌的時間 Give me the Time of One Song】-Official Music Video",
                "給我\u{3127}首歌的時間",
                "周杰倫",
            ),
            ("BTS (방탄소년단) 'Dynamite' Official MV", "Dynamite", "BTS"),
            ("Guns N' Roses - Don't Cry", "Don't Cry", "Guns N' Roses"),
            ("米津玄師 MV「Lemon」", "Lemon", "米津玄師"),
            (
                "Mark Ronson - Uptown Funk (Official Video) ft. Bruno Mars",
                "Uptown Funk",
                "Mark Ronson & Bruno Mars",
            ),
            ("Mark Ronson - Uptown Funk ft Bruno Mars", "Uptown Funk", "Mark Ronson"),
            (
                "Mark Ronson - Uptown Funk featuring Bruno Mars",
                "Uptown Funk",
                "Mark Ronson",
            ),
            (
                "Mark Ronson - Uptown Funk (feat. Bruno Mars)",
                "Uptown Funk",
                "Mark Ronson",
            ),
            ("Mark Ronson - Uptown Funk feat.Bruno Mars", "Uptown Funk", "Mark Ronson"),
            ("Mark Ronson - Uptown Funk ft.Bruno Mars", "Uptown Funk", "Mark Ronson"),
            ("Somebody - One Song feat. V", "One Song", "Somebody"),
            ("Somebody - One Song feat V MV", "One Song", "Somebody"),
            ("Somebody - Real Features", "Real Features", "Somebody"),
            ("Somebody - No Small Feat", "No Small Feat", "Somebody"),
            ("Somebody - No Small Feat MV", "No Small Feat", "Somebody"),
            ("Somebody - Feat of Clay", "Feat of Clay", "Somebody"),
            (
                "The Beatles - Hello, Goodbye (Official Video)",
                "Hello, Goodbye",
                "The Beatles",
            ),
            ("ABBA - Mamma Mia! Official MV", "Mamma Mia", "ABBA"),
            ("Oh, Pretty Woman! | Roy Orbison", "Oh, Pretty Woman", "Roy Orbison"),
            ("Shawn - 24/7 [MV]", "24/7", "Shawn"),
            ("林夜【你好，再見】MV", "你好，再見", "林夜"),
            (
                "Queen - The Show Must Go On",
                "The Show Must Go On",
                "Queen",
            ),
        ] {
            assert!(is(called, title, by), "{called}");
        }
        for (called, title, by) in [
            ("Taylor Swift - Love Story", "Love", "Taylor Swift"),
            ("周杰倫 - 晴天娃娃", "晴天", "周杰倫"),
            ("The Beatles - Hello, Goodbye", "Hello", "The Beatles"),
            ("Somebody - No Small Feat", "No Small", "Somebody"),
            (
                "Somebody - No Small Feat Official Video",
                "No Small",
                "Somebody",
            ),
            ("林夜【你好，再見】MV", "你好", "林夜"),
            ("周杰倫 Jay Chou【稻香 Rice Field】", "晴天", "周杰倫"),
            ("Queen Official Video", "", "Queen"),
        ] {
            assert!(!is(called, title, by), "{called}");
        }
    }

    #[test]
    fn a_song_has_the_film_its_musicians_made() {
        const ARTIST: &str = "BADGE_STYLE_TYPE_VERIFIED_ARTIST";
        const KNOWN: &str = "BADGE_STYLE_TYPE_VERIFIED";
        let song = Track {
            id: "s".repeat(11),
            title: "晴天".into(),
            artist: "周杰伦".into(),
            length: Some(269.0),
            ..Track::default()
        };
        let of = |all: &[Value]| film(&json!({ "contents": all }), &song).map(|f| f.id);
        let own = video(
            "a",
            "周杰倫 Jay Chou【晴天 Sunny Day】-Official Music Video",
            "周杰倫 Jay Chou",
            ARTIST,
            "4:43",
        );
        let found = film(&json!([own]), &song).unwrap();
        // It is shown as the song it is to.
        assert_eq!(
            (found.title, found.film, found.length),
            ("晴天".into(), true, Some(283.0))
        );
        for other in [
            video(
                "b",
                "周杰倫 晴天 Live 演唱会",
                "周杰倫 Jay Chou",
                ARTIST,
                "4:43",
            ),
            video("b", "晴天 MV", "somebody", "", "4:43"),
            video("b", "晴天 MV 歌词", "KKBOX", KNOWN, "4:43"),
            video("b", "晴天 Official MV", "周杰倫 Jay Chou", ARTIST, "59:00"),
            video(
                "b",
                "稻香 Official Lyric Video",
                "周杰倫 Jay Chou",
                ARTIST,
                "3:43",
            ),
        ] {
            assert_eq!(of(std::slice::from_ref(&other)), None, "{other}");
            assert_eq!(of(&[other, own.clone()]), Some("a".repeat(11)));
        }
        let labels = video("c", "周杰倫 晴天 Official MV", "杰威爾音樂", KNOWN, "4:29");
        assert_eq!(of(std::slice::from_ref(&labels)), Some("c".repeat(11)));
        assert_eq!(of(&[labels, own]), Some("a".repeat(11)));
    }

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
            lock(&own).push(Ask {
                url,
                headers,
                body,
                once: ask.once,
            });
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
            by: Some(("陈默".into(), "x".into())),
            album: "潮汐".into(),
            length: Some(3831.0),
            image: Some(format!("{GOOGLE}/abcdefghijk")),
            film: false,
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
    fn a_musician_leads_to_others_and_a_genre_to_what_is_heard_most() {
        let two = |id: &str, title: &str| {
            json!({"musicTwoRowItemRenderer": {"title": runs(&[(title, "")]),
                "navigationEndpoint": {"browseEndpoint": {"browseId": id}}}})
        };
        let shelf = json!([line("aaaaaaaaaaa", "月光", &[("林夜", "P_ARTIST")], "")]);
        let page = json!([
            {"musicShelfRenderer": shelf},
            two("MPREb_1", "潮汐"), two("UC2", "陈默"), two("UC1", "林夜"),
        ]);
        let by = |times| {
            line(
                "bbbbbbbbbbb",
                "潮汐",
                &[("陈默", "P_ARTIST"), (DOT, ""), (times, "")],
                "",
            )
        };
        let button = |name: &str| {
            json!({"musicNavigationButtonRenderer": {"buttonText": runs(&[(name, "")]),
                "clickCommand": {"browseEndpoint": {"params": format!("of {name}")}}}})
        };
        let genres = json!([
            {"gridRenderer": {"items": [button("放松")]}},
            {"gridRenderer": {"items": [button("爵士乐"), button("Decades"), button("Pop")]}},
        ]);
        let songs = json!([by("1.2亿次观看"), by("502万次观看"), by("3:00")]);
        let (client, _) = client(vec![(200, page), (200, genres), (200, songs)]);
        let (songs, others) = client.musician("UC1").unwrap();
        assert_eq!((songs.len(), songs[0].title.as_str()), (1, "月光"));
        assert_eq!(others, [("陈默".to_string(), "UC2".to_string())]);
        let named = |a: &str, b: &str| (a.to_string(), format!("of {b}"), SONGS);
        let expected = [named("爵士乐", "爵士乐"), named("欧美流行音乐", "Pop")];
        assert_eq!(client.genres(SONGS).unwrap().0, expected);
        let songs = client.genre("of Pop").unwrap();
        let heard: Vec<f64> = songs.iter().map(|s| s.1.round()).collect();
        assert_eq!(heard, [1.2e8, 5.02e6, 0.0]);
        assert_eq!(songs[0].0.artist, "陈默");
        assert_eq!(
            (times("1,234次观看"), times("很多次观看")),
            (Some(1234.0), None)
        );
    }

    /// In which language each was asked.
    fn tongues(asked: &Mutex<Vec<Ask>>) -> Vec<String> {
        let tongue = |ask: &Ask| {
            let body: Value = serde_json::from_slice(ask.body.as_ref().unwrap()).unwrap();
            let client = &body["context"]["client"];
            assert!(client["gl"].is_null());
            client["hl"].as_str().unwrap().into()
        };
        lock(asked).iter().map(tongue).collect()
    }

    fn subtitles(found: &[Found]) -> Vec<&str> {
        let lists = found.iter().filter_map(|f| match f {
            Found::List(list) => Some(list.subtitle.as_str()),
            Found::Track(_) => None,
        });
        lists.collect()
    }

    fn english(id: &str, title: &str, under: &[&str]) -> Value {
        let under: Vec<(&str, &str)> = under.iter().map(|u| (*u, "")).collect();
        json!({"musicTwoRowItemRenderer": {
            "title": runs(&[(title, "")]), "subtitle": runs(&under),
            "navigationEndpoint": {"browseEndpoint": {"browseId": id}},
        }})
    }

    #[test]
    fn what_is_read_is_asked_for_in_the_language_of_the_interface_and_songs_are_not() {
        let song = || {
            let by = [("Skeeter Davis", "P_ARTIST"), (DOT, ""), ("47M plays", "")];
            line("aaaaaaaaaaa", "The End of the World", &by, "2:38")
        };
        let album = || {
            english(
                "MPREb_1",
                "Fearless",
                &["Album", DOT, "Taylor Swift", DOT, "2008"],
            )
        };
        let chinese = || json!([{"musicShelfRenderer": [song()]}, square("MPREb_1", "专辑")]);
        let named = |title: &str| {
            json!({"musicResponsiveHeaderRenderer": {"title": runs(&[(title, "")])},
                "musicPlaylistShelfRenderer": [song()]})
        };
        let (client, asked) = client(vec![
            (200, json!([square("MPREb_1", "专辑")])),
            (200, json!([album()])),
            (200, json!([song()])),
            (200, chinese()),
            (200, json!([{"musicShelfRenderer": [song()]}, album()])),
            (200, chinese()),
            (500, json!({})),
            (200, chinese()),
            (
                200,
                json!([{"musicShelfRenderer": [song()]}, english("MPREb_2", "Red", &["Album"])]),
            ),
            (200, chinese()),
            (200, json!([{"musicShelfRenderer": [song()]}, album()])),
            (200, named("乡村音乐金曲")),
            (200, named("Country Gold")),
            (200, named("乡村音乐金曲")),
            (200, chinese()),
            (200, json!([{"musicShelfRenderer": [song()]}, album()])),
        ]);
        let albums = || client.search(Kind::Album, "x").unwrap();
        let found = albums();
        assert_eq!(subtitles(&found), ["专辑 · 2003年"]);
        let under = ["Album · Taylor Swift · 2008"];
        lang::with(Lang::En, || {
            // What was found in the other language is not what is there now.
            for _ in 0..2 {
                assert_eq!(subtitles(&albums()), under);
            }
            let songs = tracks(client.search(Kind::Song, "x").unwrap());
            assert_eq!(
                (songs[0].artist.as_str(), songs[0].length),
                ("Skeeter Davis", Some(158.0))
            );
            // Of an artist both are there, and without the second answer, or for an album that it lacks, the first does.
            // It is not kept as if it were in this language.
            for (id, under) in [
                ("UC1", vec![under[0]]),
                ("UC2", vec!["专辑 · 2003年"]),
                ("UC2", vec!["Album", "专辑 · 2003年"]),
                ("UC2", vec![under[0]]),
                ("UC2", vec![under[0]]),
            ] {
                let (_, found) = client.list_while(id, &|| true).unwrap();
                assert_eq!(tracks(found.clone()).len(), 1);
                assert_eq!(subtitles(&found), under);
            }
        });
        // It is still there for who goes back.
        assert_eq!(albums(), found);
        // What a list that was pasted is called is read as well.
        let called = |client: &Client| client.list("VLPL1").unwrap().0;
        assert_eq!(lang::with(Lang::En, || called(&client)), "Country Gold");
        assert_eq!(called(&client), "乡村音乐金曲");
        // The page of an artist is read once in each language, and not for what it is called alone.
        let all = lang::with(Lang::En, || client.list("UC3").unwrap().1);
        assert_eq!(subtitles(&all), [under[0]]);
        let (zh, en) = ("zh-CN", "en");
        let all = [
            zh, en, zh, zh, en, zh, en, zh, en, zh, en, zh, en, zh, zh, en,
        ];
        assert_eq!(tongues(&asked), all);
    }

    #[test]
    fn genres_are_called_what_the_site_calls_them_in_each_language() {
        let page = |names: &[(&str, &str)]| {
            let button = |(name, id): &(&str, &str)| {
                json!({"musicNavigationButtonRenderer": {"buttonText": runs(&[(name, "")]),
                    "clickCommand": {"browseEndpoint": {"params": id}}}})
            };
            let all: Vec<Value> = names.iter().map(button).collect();
            (
                200,
                json!([{"gridRenderer": {"items": all[..1]}}, {"gridRenderer": {"items": all[1..]}}]),
            )
        };
        let chinese = || {
            page(&[
                ("放松", "0"),
                ("爵士乐", "1"),
                ("印度尼西亚语", "2"),
                ("Pop", "3"),
                ("嘻哈音乐", "4"),
                ("Thai", "5"),
            ])
        };
        let english = page(&[
            ("Chill", "0"),
            ("Jazz", "1"),
            ("Indonesian", "2"),
            ("Pop", "3"),
            ("Thai", "5"),
        ]);
        let (client, asked) = client(vec![chinese(), english, chinese(), (500, json!({}))]);
        // One that is missing keeps the name it has, and it is told that this is the Chinese one.
        let expected = [
            ("Jazz", "1", "en"),
            ("Pop", "3", "en"),
            ("嘻哈音乐", "4", SONGS),
        ];
        let expected = expected.map(|(name, id, tongue)| (name.into(), id.into(), tongue));
        let (all, answered) = client.genres("en").unwrap();
        assert!(answered && all == expected);
        // Without an answer in English all of them are as they are in Chinese.
        let (all, answered) = client.genres("en").unwrap();
        assert!(!answered);
        let all: Vec<_> = all
            .iter()
            .map(|(name, _, in_it)| (&**name, *in_it))
            .collect();
        assert_eq!(
            all,
            ["爵士乐", "欧美流行音乐", "嘻哈音乐"].map(|name| (name, SONGS))
        );
        assert_eq!(tongues(&asked), ["zh-CN", "en", "zh-CN", "en"]);
        for (text, heard) in [
            ("3M views", Some(3e6)),
            ("1.1B plays", Some(1.1e9)),
            ("12K views", Some(1.2e4)),
            ("1,234 views", Some(1234.0)),
            ("1 view", Some(1.0)),
            ("17M monthly audience", None),
            ("No views", None),
            ("3:00", None),
        ] {
            assert_eq!(times(text).map(f64::round), heard, "{text}");
        }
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
            assert_eq!(client.library(&|| true), Err(wrong));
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
    fn a_page_without_the_list_is_not_an_empty_list() {
        let told = |known: &str| {
            let params = json!([{"key": "logged_in", "value": known}]);
            json!({"serviceTrackingParams": [{"params": params}]})
        };
        let blank = |known| json!({"responseContext": told(known), "microformat": {"microformatDataRenderer": {}}});
        let list = client(vec![(200, blank("1"))]).0.list("VLPL1");
        assert_eq!(list.unwrap_err(), Wrong::Silent);
        // It is asked for the person who signed in, whom the site does not know any more.
        let (own, asked) = client(vec![(200, blank("0")), (200, blank("0"))]);
        own.sign(Some(somebody("a", "b")));
        assert_eq!(own.list("VLPL1").unwrap_err(), Wrong::SignedOut);
        assert_eq!(lock(&asked).len(), 2);
        // Nobody put anything into this one yet.
        let head = json!({"musicResponsiveHeaderRenderer": {"title": runs(&[("新的", "")])}});
        let (own, _) = client(vec![(200, json!({ "x": head }))]);
        assert_eq!(own.list("VLPL1"), Ok(("新的".into(), vec![])));
    }

    #[test]
    fn songs_put_into_a_list_since_are_there_once_the_lists_are_asked_for() {
        let has =
            |id| json!({"musicPlaylistShelfRenderer": [line(id, "歌", &[("人", "")], "3:00")]});
        let answers = vec![
            (200, has("aaaaaaaaaaa")),
            (200, json!({})),
            (200, has("bbbbbbbbbbb")),
        ];
        let (client, _) = client(answers);
        let first = |client: &Client| tracks(client.list("VLPL1").unwrap().1)[0].id.clone();
        assert_eq!(first(&client), "aaaaaaaaaaa");
        assert_eq!(first(&client), "aaaaaaaaaaa");
        client.library(&|| true).unwrap();
        assert_eq!(first(&client), "bbbbbbbbbbb");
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
        let lists = client.library(&|| true).unwrap();
        assert!(matches!(&lists[..], [Found::List(l)] if l.id == "VLLM"));
        assert_eq!(client.library(&|| true), Err(Wrong::SignedOut));
        assert_eq!(client.library(&|| true), Err(Wrong::SignedOut));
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

    fn somebody(own: &str, other: &str) -> Account {
        let pair = |name: &str, value: &str| (name.to_string(), value.to_string());
        Account(vec![pair("SAPISID", own), pair("SIDCC", other)])
    }

    /// Knows the person by these cookies only, and says to others what a site says that does not.
    fn knows_only(cookies: &'static str, status: u32) -> Fetch {
        Arc::new(move |ask| {
            let mut own = ask.headers.iter().filter(|h| h.0 == "Cookie");
            let known = own.any(|h| h.1.contains(cookies));
            let params = json!([{"key": "logged_in", "value": if known { "1" } else { "0" }}]);
            let answer = json!({"responseContext": {"serviceTrackingParams": [{"params": params}]}, "gridRenderer": [square("VLLM", "喜欢")]});
            let status = if known { 200 } else { status };
            Some((status, answer.to_string().into_bytes()))
        })
    }

    type Came = Result<Account, Unrenewed>;

    /// One that the site does not know, with a browser that has this. Counts how often that is asked.
    fn outdated(fetch: Fetch, came: Came) -> (Client, Arc<Mutex<usize>>, Receiver<Input>) {
        let (count, (back, told)) = (Arc::new(Mutex::new(0)), channel());
        let own = count.clone();
        let renew: Renew = Arc::new(move || {
            *lock(&own) += 1;
            std::thread::sleep(Duration::from_millis(50));
            came.clone()
        });
        let client = Client::new(fetch, Some(somebody("own", "old"))).renewing(renew, back);
        (client, count, told)
    }

    fn renewed(told: &Receiver<Input>) -> Vec<Result<(), Unrenewed>> {
        let how = |told| match told {
            Input::Tube(Heard::Renewed(how)) => how,
            _ => panic!("nothing else is told"),
        };
        told.try_iter().map(how).collect()
    }

    #[test]
    fn who_is_not_known_any_more_is_asked_of_the_browser_once_for_all() {
        for status in [200, 401] {
            let newer = Ok(somebody("own", "new"));
            let (client, count, told) = outdated(knows_only("SIDCC=new", status), newer);
            std::thread::scope(|s| {
                let all = [(); 4].map(|()| s.spawn(|| client.library(&|| true)));
                for one in all {
                    assert_eq!(one.join().unwrap().unwrap().len(), 1);
                }
            });
            assert_eq!((*lock(&count), renewed(&told)), (1, vec![Ok(())]));
            assert!(client.account() == Some(somebody("own", "new")));
        }
    }

    #[test]
    fn a_browser_with_nothing_better_is_not_asked_again_at_once() {
        // It has nobody, or has what the site does not know either.
        let useless = Err(Unrenewed::Useless);
        let nobody = Err(Unrenewed::Nobody);
        for (came, all) in [
            (Err(Unrenewed::Nobody), vec![nobody]),
            (Ok(somebody("own", "other")), vec![Ok(()), useless]),
        ] {
            let (client, count, told) = outdated(knows_only("SIDCC=new", 401), came);
            for _ in 0..3 {
                assert_eq!(client.library(&|| true), Err(Wrong::SignedOut));
            }
            assert_eq!((*lock(&count), renewed(&told)), (1, all));
        }
        // What needs nobody goes on without a word.
        let nobody = Err(Unrenewed::Nobody);
        let (client, count, _told) = outdated(knows_only("SIDCC=new", 200), nobody);
        assert!(client.search(Kind::Song, "x").is_ok());
        assert_eq!(*lock(&count), 0);
    }

    #[test]
    fn what_the_page_that_plays_has_meanwhile_does_not_stand_in_for_what_the_browser_gets() {
        // While the browser is asked, or before.
        for before in [false, true] {
            let old = somebody("own", "old");
            let (back, told) = channel();
            let client: Arc<Mutex<Option<Client>>> = Arc::default();
            let page = client.clone();
            let freshens = move || {
                let own = lock(&page).clone();
                own.is_some_and(|own| own.freshen(&somebody("own", "outdated too")))
            };
            let (site, pages) = (knows_only("SIDCC=new", 401), freshens.clone());
            let fetch: Fetch = Arc::new(move |ask| {
                if before {
                    pages();
                }
                site(ask)
            });
            let renew: Renew = Arc::new(move || {
                freshens();
                Ok(somebody("own", "new"))
            });
            let own = Client::new(fetch, Some(old)).renewing(renew, back);
            *lock(&client) = Some(own.clone());
            assert_eq!(own.library(&|| true).map(|l| l.len()), Ok(1));
            assert_eq!(renewed(&told), [Ok(())]);
            assert!(own.account() == Some(somebody("own", "new")) || before);
            // They know each other.
            lock(&client).take();
        }
    }

    #[test]
    fn what_the_browser_gets_is_tried_however_often_there_was_something_else() {
        let (back, told) = channel();
        let client: Arc<Mutex<Option<Client>>> = Arc::default();
        let (page, site) = (client.clone(), knows_only("SIDCC=new", 401));
        let others = Mutex::new(["b", "c", "d"].into_iter());
        let fetch: Fetch = Arc::new(move |ask| {
            if let (Some(own), Some(other)) = (&*lock(&page), lock(&others).next()) {
                own.freshen(&somebody("own", other));
            }
            site(ask)
        });
        let renew: Renew = Arc::new(|| Ok(somebody("own", "new")));
        let own = Client::new(fetch, Some(somebody("own", "a"))).renewing(renew, back);
        *lock(&client) = Some(own.clone());
        assert_eq!(own.library(&|| true).map(|l| l.len()), Ok(1));
        assert_eq!(renewed(&told), [Ok(())]);
        lock(&client).take();
    }

    #[test]
    fn who_leaves_while_the_browser_is_asked_stays_away() {
        let (back, told) = channel();
        let client = Client::new(knows_only("SIDCC=new", 401), Some(somebody("own", "old")));
        let own = client.clone();
        let renew: Renew = Arc::new(move || {
            own.sign(None);
            Ok(somebody("own", "new"))
        });
        let client = client.renewing(renew, back);
        assert_eq!(client.library(&|| true), Err(Wrong::SignedOut));
        assert!(!client.is_signed_in() && renewed(&told).is_empty());
        // Nor does what the browser had before bring anybody back.
        assert!(!client.freshen(&somebody("own", "new")));
        client.sign(Some(somebody("another", "old")));
        assert!(!client.freshen(&somebody("own", "new")));
        assert!(!client.freshen(&somebody("another", "old")));
        assert!(client.freshen(&somebody("another", "new")));
        assert!(client.account() == Some(somebody("another", "new")));
    }

    #[test]
    fn what_a_person_pays_for_is_read_from_the_sign_or_the_menu() {
        let menu = |links: &[(&str, &str)]| {
            let link = |(icon, page): &(&str, &str)| json!({"compactLinkRenderer": {"icon": {"iconType": icon}, "navigationEndpoint": {"browseEndpoint": {"browseId": page}}}});
            let links: Vec<Value> = links.iter().map(link).collect();
            let own = json!({"accountName": {"runs": [{"text": "林夜"}]}});
            (
                200,
                json!({"header": {"activeAccountHeaderRenderer": own}, "items": links}),
            )
        };
        let sign = |icon: &str, words: &str| {
            let sign = json!({"iconImage": {"iconType": icon}, "tooltipText": {"runs": [{"text": words}]}});
            (
                200,
                json!({"topbar": {"logo": {"topbarLogoRenderer": sign}}}),
            )
        };
        let (offer, pays) = (
            ("UNLIMITED", "SPunlimited"),
            ("MONETIZATION_ON", "SPmemberships"),
        );
        let none = || sign("YOUTUBE_LOGO", "YouTube Home");
        for (menu, sign, plan) in [
            (menu(&[offer]), none(), None),
            (
                menu(&[pays]),
                sign("YOUTUBE_PREMIUM_LOGO", "YouTube Premium Home"),
                Some(Plan::Premium),
            ),
            (
                menu(&[pays]),
                sign("NEW_LOGO", "YouTube Premium Home"),
                Some(Plan::Premium),
            ),
            // As YouTube has it for Lite, whose sign is the whole one's.
            (
                menu(&[offer]),
                sign("YOUTUBE_PREMIUM_LOGO", "YouTube Home"),
                Some(Plan::Lite),
            ),
            (
                menu(&[offer, pays]),
                sign("YOUTUBE_PREMIUM_LOGO", "YouTube Home"),
                Some(Plan::Lite),
            ),
            (
                menu(&[pays]),
                sign("YOUTUBE_PREMIUM_LOGO", "YouTube Premium Lite Home"),
                Some(Plan::Lite),
            ),
            // Nothing is said of music.
            (
                menu(&[]),
                sign("YOUTUBE_PREMIUM_LOGO", "YouTube Home"),
                Some(Plan::Premium),
            ),
            (menu(&[pays]), none(), Some(Plan::Music)),
            // A channel is paid for, or music cannot be paid for there.
            (menu(&[offer, pays]), none(), None),
            (menu(&[]), none(), None),
            // The name is there all the same.
            (menu(&[offer]), (429, json!({})), None),
            (menu(&[pays]), (403, json!({})), Some(Plan::Music)),
        ] {
            let (client, asked) = client(vec![menu, sign]);
            client.sign(Some(Account(vec![("SAPISID".into(), "own".into())])));
            let (who, music) = client.who().unwrap();
            assert_eq!(who.name, "林夜");
            assert_eq!(client.plan(music), plan);
            assert_eq!(client.may_ask(), Ok(()), "music is asked for on");
            let asked = lock(&asked);
            assert_eq!(asked.len(), 2);
            assert!(asked.iter().all(|a| a.url.starts_with(SITE)));
        }
    }

    #[test]
    fn who_asks_too_much_rests_and_stays_signed_in() {
        for status in [403, 429] {
            let (client, asked) = client(vec![(status, json!({})), (200, json!({}))]);
            client.sign(Some(Account(vec![("SAPISID".into(), "own".into())])));
            assert_eq!(client.library(&|| true), Err(Wrong::Busy));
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
            [format!("{GOOGLE}/x=w144-h144-l90-rj")]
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

    #[test]
    fn a_song_is_added_to_a_list_of_the_persons_own() {
        let runs = |text: &str| json!({"runs": [{"text": text}]});
        let option = |id: &str, title: &str, has: &str| {
            json!({"playlistAddToOptionRenderer": {
                "playlistId": id, "title": runs(title), "containsSelectedVideos": has}})
        };
        let there = json!({"contents": [{"addToPlaylistRenderer": {"playlists": [
            option("PL1", "夜里听", "NONE"), option("LM", "赞过的音乐", "NONE"),
            option("PL2", "海边", "ALL"), option("PL3", "", "NONE"),
        ]}}]});
        let asks = json!({"status": "STATUS_FAILED", "actions": [
            {"confirmDialogEndpoint": {"content": {}}}]});
        let kept = json!({"musicPlaylistShelfRenderer": [line("bbbbbbbbbbb", "歌", &[], "3:00")]});
        let (client, asked) = client(vec![
            (200, there),
            (200, kept.clone()),
            (200, json!({"status": "STATUS_SUCCEEDED"})),
            (200, kept),
            (200, asks),
            (200, json!({"status": "STATUS_FAILED"})),
            (403, json!({})),
            (200, json!({"playlistId": "PLnew"})),
            (200, json!({})),
        ]);
        let own = client.own_lists("aaaaaaaaaaa").unwrap();
        let own: Vec<_> = own.iter().map(|o| (&*o.id, &*o.title, o.has)).collect();
        assert_eq!(own, [("PL1", "夜里听", false), ("PL2", "海边", true)]);
        client.list("VLPL1").unwrap();
        assert_eq!(client.add("PL1", "aaaaaaaaaaa"), Ok(Added::Yes));
        // What is in it by now is asked for again.
        client.list("VLPL1").unwrap();
        assert_eq!(client.add("PL2", "aaaaaaaaaaa"), Ok(Added::There));
        assert_eq!(client.add("PL2", "aaaaaaaaaaa"), Err(Wrong::Silent));
        // That one is somebody else's, which says nothing of all the others.
        assert_eq!(client.add("PLx", "aaaaaaaaaaa"), Err(Wrong::Silent));
        assert_eq!(client.create("新的", "aaaaaaaaaaa"), Ok(()));
        assert_eq!(client.create("新的", "aaaaaaaaaaa"), Err(Wrong::Silent));
        let asked = lock(&asked);
        let what = |ask: &Ask| {
            let url = ask.url.strip_prefix(SITE).unwrap();
            let url = url.trim_start_matches("/youtubei/v1/");
            let url = url.split('?').next().unwrap().to_string();
            let mut body: Value = serde_json::from_slice(ask.body.as_ref().unwrap()).unwrap();
            body.as_object_mut().unwrap().remove("context");
            (url, body, ask.once)
        };
        let add = json!({"playlistId": "PL1", "actions": [{"action": "ACTION_ADD_VIDEO",
            "addedVideoId": "aaaaaaaaaaa", "dedupeOption": "DEDUPE_OPTION_CHECK"}]});
        assert_eq!(what(&asked[2]), ("browse/edit_playlist".into(), add, true));
        let make = json!({"title": "新的", "privacyStatus": "PRIVATE",
            "videoIds": ["aaaaaaaaaaa"]});
        assert_eq!(what(&asked[7]), ("playlist/create".into(), make, true));
        // What only reads may be asked twice.
        assert!(!what(&asked[0]).2 && !what(&asked[1]).2);
    }

    #[test]
    fn the_lists_on_the_shelf_do_where_the_others_are_not_told() {
        let list = |id: &str, title: &str| {
            json!({"musicTwoRowItemRenderer": {"title": {"runs": [{"text": title}]},
                "navigationEndpoint": {"browseEndpoint": {"browseId": id}}}})
        };
        let shelf = json!([list("VLLM", "赞过的音乐"), list("VLPL1", "夜里听")]);
        let (client, _) = client(vec![(200, json!({})), (200, shelf)]);
        let own = client.own_lists("aaaaaaaaaaa").unwrap();
        assert_eq!(own.len(), 1);
        assert_eq!((&*own[0].id, own[0].has), ("PL1", false));
    }
}
