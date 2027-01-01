//! The words of what plays, until the person switches them off: Roon tells an extension none. FinalLyrics is asked first
//! ([`library`]), and the others only when it has none: AMLL's collection knows when each word is sung and what many lines mean
//! ([`amll`]); lrclib.net has more songs ([`lrclib`]). Each can be switched off by itself. FinalLyrics and lrclib.net are told a
//! song's title, artist, album and length, GitHub only which file of AMLL's is taken, and nobody anything about the person.
//! Only the words of what plays are asked for, they stay on this computer, and none are in this program.
//! What a song means where nobody has written it down is asked of Claude Code when the person wants that ([`translate`]).

mod amll;
mod file;
mod library;
mod lrclib;
pub mod sheet;
pub mod translate;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use lang::{tr, trf};

use amll::Amll;
use library::Library;
use sheet::{Sheet, Site};
use translate::Shelf;

use crate::lock;
use crate::net;
use crate::player::Player;
use crate::zones::Playing;

/// Two of the same song differ by no more, in seconds.
const NEAR: f64 = 3.0;
/// Somebody who goes through songs is not after the words of each.
const SETTLES: Duration = Duration::from_secs(1);
/// When there was no telling, it asks once more after this, and so often in all.
const AGAIN: Duration = Duration::from_secs(20);
const TRIES: u32 = 3;
/// Songs whose words are remembered.
const MOST: usize = 60;
/// The longest line, in characters, and how many there are at most: those of the strip.
const LONG: usize = ft_plugin_guest::core::strip::MAX_TEXT;
const LINES: usize = ft_plugin_guest::core::strip::MAX_LINES;

/// What tells a song from others.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Song {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub seconds: f64,
}

impl Song {
    /// None for a stream: there is no telling how far its song is.
    pub fn of(playing: &Playing) -> Option<Song> {
        let own = |l: &Option<String>| l.clone().unwrap_or_default();
        let lines = &playing.lines;
        Some(Song {
            title: lines.line1.clone()?,
            artist: own(&lines.line2),
            album: own(&lines.line3),
            seconds: playing.length.filter(|l| *l > 0.0)?,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Words {
    Timed(Arc<Sheet>),
    Plain(Arc<Vec<String>>),
    /// Nobody has written them down, or there are none.
    None,
}

impl Words {
    /// Each with the milliseconds from the song's start.
    pub fn timed(lines: Vec<(u32, String)>) -> Words {
        Words::Timed(Arc::new(lines.into()))
    }
}

/// It did not answer, or not as it does.
#[derive(Debug, PartialEq)]
pub struct Silent;

/// Asks for an address: the answer's status and body, or nothing.
pub type Get = Arc<dyn Fn(&str) -> Option<(u32, Vec<u8>)> + Send + Sync>;

pub fn internet() -> Get {
    Arc::new(net::get)
}

fn line(text: &str) -> String {
    text.trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(LONG)
        .collect()
}

/// As it goes into an address.
pub fn written(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(byte.into());
            }
            _ => out += &format!("%{byte:02X}"),
        }
    }
    out
}

/// A title without what is added to it, `(2011 Remaster)` or ` - Remastered`, when that has one of the words `known` and none
/// of `other`.
fn shorn<'a>(title: &'a str, known: &[&str], other: &[&str]) -> &'a str {
    // One language: brackets in titles of songs.
    let cut = [" (", "（", " [", " - "].iter().filter_map(|b| {
        let at = title.find(b).filter(|at| *at > 0)?;
        let added = title[at..].to_lowercase();
        let has = |words: &[&str]| words.iter().any(|w| added.contains(w));
        (has(known) && !has(other)).then_some(at)
    });
    title[..cut.min().unwrap_or(title.len())].trim()
}

/// Who is asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sites {
    pub library: bool,
    pub amll: bool,
    pub lrclib: bool,
}

impl Sites {
    pub fn any(self) -> bool {
        self.library || self.amll || self.lrclib
    }

    fn of(all: &[(bool, &'static str)]) -> Vec<&'static str> {
        all.iter().filter(|s| s.0).map(|s| s.1).collect()
    }

    /// What is told to whom while they are asked.
    pub fn told(self) -> String {
        let (first, then) = (Site::Library.name(), Site::Lrclib.name());
        let mut told = Vec::new();
        match (self.library, self.lrclib) {
            (true, true) => told.push(trf!(
                "歌名、歌手、专辑和时长会发给 {first}，没有时再发给 {then}",
                "The title, artist, album, and length go to {first}, and then to {then} if it has no lyrics."
            )),
            (true, false) | (false, true) => told.push(trf!(
                "歌名、歌手、专辑和时长会发给 {}",
                "The title, artist, album, and length go to {}.",
                if self.library { first } else { then }
            )),
            (false, false) => {}
        }
        if self.amll {
            let only = tr!(
                "从 AMLL 只下载这首歌的歌词",
                "Only this song’s lyrics are downloaded from AMLL."
            );
            told.push(only.into());
        }
        if told.is_empty() {
            let none = tr!(
                "来源都关掉了，不会去查",
                "All sources are turned off, so lyrics aren’t looked up."
            );
            told.push(none.into());
        }
        match &told[..] {
            [one, other] => trf!("{one}；{other}", "{one} {other}"),
            _ => told.concat(),
        }
    }

    /// Those that are asked, in that order.
    pub fn names(self) -> String {
        listed(&Sites::of(&[
            (self.library, Site::Library.name()),
            (self.amll, Site::Amll.name()),
            (self.lrclib, Site::Lrclib.name()),
        ]))
    }
}

/// `A、B 和 C`, `A, B, and C`.
pub fn listed(names: &[&str]) -> String {
    let Some((last, [first, more @ ..])) = names.split_last() else {
        return names.concat();
    };
    let names = names[..names.len() - 1].join(lang::comma());
    match more {
        [] => trf!("{first} 和 {last}", "{first} and {last}"),
        _ => trf!("{names} 和 {last}", "{names}, and {last}"),
    }
}

/// Asks for a song's words. None when there was no telling: that may be another time. Also whether everybody asked had an
/// answer. What is there before that goes to `soon`.
fn find(
    song: &Song,
    sites: Sites,
    (library, amll): (&mut Library, &mut Amll),
    get: &Get,
    soon: impl FnOnce(&Words),
) -> Option<(Words, bool)> {
    let mut answered = true;
    if sites.library {
        match library.find(song, get) {
            Ok(Some(sheet)) => return Some((Words::Timed(sheet.into()), true)),
            Ok(None) => {}
            Err(Silent) => answered = false,
        }
    }
    let mut own = lrclib::Found::default();
    if sites.lrclib {
        own = lrclib::find(song, get);
        if let Some(words @ Words::Timed(_)) = own.words.as_ref().filter(|_| sites.amll) {
            soon(words);
        }
    }
    let mut all = answered && (own.words.is_some() || !sites.lrclib);
    let mut words = own.words.take();
    if sites.amll {
        let lines = match &words {
            Some(Words::Timed(own)) => Some(&**own),
            _ => None,
        };
        match amll.find(song, lines, get) {
            Ok(Some((sheet, fits))) => {
                words = match words {
                    Some(Words::Timed(own)) => {
                        let own = Arc::unwrap_or_clone(own);
                        Some(Words::Timed(own.with(sheet).into()))
                    }
                    _ if fits => Some(Words::Timed(sheet.into())),
                    words => words,
                };
            }
            Ok(None) => {}
            Err(Silent) => all = false,
        }
    }
    if let Some(Words::Timed(sheet)) = &words {
        if sites.lrclib && sheet.from == Site::Lrclib && !sheet.is_by_word() {
            if let Some(better) = own.by_word(sheet, song, get) {
                words = Some(Words::Timed(better.into()));
            }
        }
    }
    // Everybody answered, and nobody has them of this recording.
    let words = words.or(all.then_some(Words::None))?;
    Some((words, all))
}

/// The words of the songs before, the latest last.
#[derive(Default)]
pub struct Known(Vec<(Song, Words)>);

impl Known {
    pub fn get(&self, song: &Song) -> Option<&Words> {
        self.0.iter().rev().find(|k| k.0 == *song).map(|k| &k.1)
    }

    pub fn learn(&mut self, song: Song, words: Words) {
        self.0.retain(|k| k.0 != song);
        if self.0.len() >= MOST {
            self.0.remove(0);
        }
        self.0.push((song, words));
    }
}

/// Asks what a song means, on a thread of its own, and tells `player`.
fn mean(player: Arc<Mutex<Player>>, shelf: Shelf, song: Song, sheet: Arc<Sheet>) {
    std::thread::spawn(move || {
        let said = translate::ask(&shelf, &song, &sheet);
        let mut player = lock(&player);
        // The words may be better ones by now, or another song's.
        let now = match player.words() {
            Some(Words::Timed(now)) if player.sung().as_ref() == Some(&song) => Some(now.clone()),
            _ => None,
        };
        player.meant(&song, said.err());
        if let Some(mut now) = now.filter(|_| said.is_ok()) {
            shelf.fill(&song, Arc::make_mut(&mut now));
            player.learn(song, Words::Timed(now));
        }
    });
}

/// Finds the words of what `player` plays, each time it `rings`, until it is closed. What is kept is in `folder`.
pub fn follow(player: Arc<Mutex<Player>>, get: Get, folder: PathBuf, rings: Receiver<()>) {
    std::thread::spawn(move || {
        let mut known = Known::default();
        let (mut library, mut amll) = (Library::default(), Amll::new(&folder));
        let shelf = Shelf::new(&folder);
        let tell = |song: &Song, sites: Sites, mut words: Words| {
            if let Words::Timed(sheet) = &mut words {
                shelf.fill(song, Arc::make_mut(sheet));
            }
            let mut player = lock(&player);
            // The person may have switched one off meanwhile.
            if player.sites() == sites {
                player.learn(song.clone(), words);
            }
        };
        let mut asked = lock(&player).sites();
        // The song that is next, from when on it is asked for, and how often it was.
        let mut next: Option<(Song, Instant, u32)> = None;
        loop {
            let (wanted, sites, wish) = {
                let mut player = lock(&player);
                if player.is_closed() {
                    break;
                }
                let wanted = player.sung().filter(|_| player.words().is_none());
                (wanted, player.sites(), player.wish())
            };
            if let Some((song, sheet)) = wish {
                mean(player.clone(), shelf.clone(), song, sheet);
            }
            if asked != sites {
                (asked, known, next) = (sites, Known::default(), None);
            }
            let mut wait = None;
            if let Some(song) = wanted {
                if let Some(words) = known.get(&song).cloned() {
                    tell(&song, sites, words);
                    continue;
                }
                let now = Instant::now();
                let same = next.take().filter(|n| n.0 == song);
                let (_, at, tries) = same.unwrap_or((song.clone(), now + SETTLES, 0));
                let left = at.saturating_duration_since(now);
                if tries < TRIES && left.is_zero() {
                    let soon = |words: &Words| tell(&song, sites, words.clone());
                    // Nobody is asked any more for what is not wanted any more.
                    let (own, get, of) = (player.clone(), get.clone(), song.clone());
                    let over = Arc::new(AtomicBool::new(false));
                    let ends = over.clone();
                    let get: Get = Arc::new(move |url: &str| {
                        let wanted = {
                            let player = lock(&own);
                            let same = player.sung().as_ref() == Some(&of);
                            same && player.sites() == sites && !player.is_closed()
                        };
                        ends.fetch_or(!wanted, Ordering::Relaxed);
                        wanted.then(|| get(url)).flatten()
                    });
                    let silent = (library.silent, amll.silent());
                    let ask = (&mut library, &mut amll);
                    let found = find(&song, sites, ask, &get, soon);
                    if over.load(Ordering::Relaxed) {
                        // Nor is that the site's fault.
                        library.silent = silent.0;
                        amll.set_silent(silent.1);
                        continue;
                    }
                    match found {
                        Some((words, all)) => {
                            tell(&song, sites, words.clone());
                            // Else the rest is asked for when it is played again.
                            if all {
                                known.learn(song, words);
                            }
                        }
                        None => next = Some((song, Instant::now() + AGAIN, tries + 1)),
                    }
                    continue;
                }
                wait = (tries < TRIES).then_some(left);
                next = Some((song, at, tries));
            } else {
                // Asked for again, it is asked anew.
                next = None;
            }
            let rung = match wait {
                Some(left) => rings.recv_timeout(left),
                None => rings.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            if rung == Err(RecvTimeoutError::Disconnected) {
                break;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::zone;
    use crate::kept::Look;
    use crate::link::News;
    use crate::zones::Zones;
    use serde_json::{json, Value};
    use std::path::Path;
    use std::sync::mpsc::channel;

    fn song() -> Song {
        Song {
            title: "晴天 (2011 Remaster)".into(),
            artist: "A&B, C".into(),
            album: "专辑".into(),
            seconds: 200.4,
        }
    }

    #[test]
    fn only_what_a_shop_adds_is_left_out() {
        let bare = |title| shorn(title, &["remaster", "version"], &["live"]);
        assert_eq!(bare("Hey Jude - Remastered 2015"), "Hey Jude");
        assert_eq!(bare("歌（Version 2）"), "歌");
        for whole in [
            "歌（Live Version）",
            "(I Can't Get No) Satisfaction",
            "Song (Part 2)",
            "A - B",
        ] {
            assert_eq!(bare(whole), whole);
        }
    }

    #[test]
    fn the_latest_songs_are_remembered() {
        let mut known = Known::default();
        let one = |n: usize| Song {
            seconds: n as f64,
            ..song()
        };
        for n in 0..MOST + 1 {
            known.learn(one(n), Words::None);
        }
        assert!(known.get(&one(0)).is_none() && known.get(&one(1)).is_some());
        known.learn(one(1), Words::Plain(vec!["a".into()].into()));
        assert_eq!(
            (
                known.0.len(),
                known.get(&one(1)).is_some_and(|w| *w != Words::None)
            ),
            (MOST, true)
        );
    }

    #[test]
    fn only_the_words_of_a_song_that_stays_are_asked_for_and_once() {
        let (orders, _orders) = channel();
        let (ring, rings) = channel();
        let bell = Arc::new(move || ring.send(()).unwrap_or_default());
        let player = Arc::new(Mutex::new(Player::new(orders, bell)));
        let plays = |song: &str| {
            let mut all = Zones::default();
            let zones = json!({"zones": [zone(1, "playing", song, 1)]});
            all.hear("Subscribed", &zones);
            lock(&player).news(News::Zones(all));
        };
        lock(&player).choose(Some("o1".into()));
        let look = lock(&player).look();
        let show = |lyrics| {
            lock(&player).set_look(Look {
                lyrics,
                library: false,
                amll: false,
                ..look
            });
        };
        show(false);
        plays("off");
        let (asks, asked) = channel();
        let get = move |url: &str| {
            if url.contains("/search?") {
                return Some((200, b"[]".to_vec()));
            }
            asks.send(url.to_string()).unwrap();
            let words = json!({"syncedLyrics": "[00:01.00]一"});
            Some((200, words.to_string().into_bytes()))
        };
        let folder = crate::tests::Folder::new();
        follow(player.clone(), Arc::new(get), folder.0.clone(), rings);
        let quiet = SETTLES + Duration::from_millis(300);
        assert!(asked.recv_timeout(quiet).is_err());
        show(true);
        plays("passed");
        assert!(asked.recv_timeout(Duration::from_millis(850)).is_err());
        plays("a");
        let known = || {
            let by = Instant::now() + Duration::from_secs(10);
            while lock(&player).words().is_none() {
                assert!(Instant::now() < by);
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        known();
        assert!(asked.recv().unwrap().contains("track_name=a&"));
        plays("b");
        known();
        assert!(asked.recv().unwrap().contains("track_name=b&"));
        plays("a");
        known();
        assert!(asked.recv_timeout(quiet).is_err());
        lock(&player).close();
    }

    /// What each address gives, and what was asked, by the last part of it.
    fn sites(all: Vec<(&'static str, String)>) -> (Get, Arc<Mutex<Vec<String>>>) {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let asks = asked.clone();
        let get = move |url: &str| {
            if let Some(own) = url.strip_prefix(library::AT) {
                let own = format!("library/{}", own.split('?').next().unwrap());
                let known = all.iter().find(|a| a.0 == own);
                asks.lock().unwrap().push(own);
                return known.map(|a| (200, a.1.clone().into_bytes()));
            }
            let (_, own) = url
                .split_once("/api/")
                .or(url.split_once("/main/"))
                .unwrap();
            let own = own.split('?').next().unwrap();
            asks.lock().unwrap().push(own.to_string());
            let known = all.iter().find(|a| a.0 == own);
            known.map(|a| (200, a.1.clone().into_bytes()))
        };
        (Arc::new(get), asked)
    }

    // Made up, as all words here are.
    const LINES_: &str = "[00:01.00]we count\n[00:03.00]the lights\n[00:05.00]until dawn";
    const INDEX: &str = "metadata/raw-lyrics-index.jsonl";

    fn lights() -> Song {
        Song {
            title: "Lights".into(),
            artist: "Nobody".into(),
            album: String::new(),
            seconds: 60.0,
        }
    }

    fn index() -> String {
        json!({"metadata": [["musicName", ["Lights"]], ["artists", ["Nobody"]]], "rawLyricFile": "1.ttml"}).to_string()
    }

    fn ttml(times: [u32; 3]) -> String {
        let lines = [
            ("we count", "我们数着"),
            ("the lights", "灯火"),
            ("until dawn", "直到天亮"),
        ];
        let line = |(at, (text, under)): (u32, (&str, &str))| {
            let (one, two) = text.split_once(' ').unwrap();
            format!("<p begin=\"{at}.0\" end=\"{0}.0\"><span begin=\"{at}.0\" end=\"{at}.5\">{one} </span><span begin=\"{at}.5\" end=\"{0}.0\">{two}</span><span ttm:role=\"x-translation\" xml:lang=\"zh-CN\">{under}</span></p>", at + 1)
        };
        let lines: String = times.into_iter().zip(lines).map(line).collect();
        format!("<tt><body>{lines}</body></tt>")
    }

    fn by_word(times: [u32; 3]) -> Value {
        let lines = [["we ", "count"], ["the ", "lights"], ["until ", "dawn"]];
        let mut file = "lines:\n".to_string();
        for (at, [one, two]) in times.into_iter().zip(lines) {
            file += &format!("- text: {one}{two}\n  start_ms: {at}000\n  words:\n  - text: '{one}'\n    start_ms: {at}000\n  - text: {two}\n    start_ms: {at}400\n");
        }
        json!({"duration": 60.0, "syncedLyrics": LINES_, "hasWordSync": true, "lyricsfile": file})
    }

    const BOTH: Sites = Sites {
        library: false,
        amll: true,
        lrclib: true,
    };

    fn found(sites: Sites, get: &Get) -> (Option<(Words, bool)>, bool) {
        let folder = crate::tests::Folder::new();
        let mut soon = false;
        let mut amll = Amll::new(&folder.0);
        let ask = (&mut Library::default(), &mut amll);
        let words = find(&lights(), sites, ask, get, |_| soon = true);
        (words, soon)
    }

    fn sheet(words: Option<(Words, bool)>) -> (Arc<Sheet>, bool) {
        match words {
            Some((Words::Timed(sheet), all)) => (sheet, all),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn nobody_is_asked_any_more_once_it_is_switched_off() {
        let (orders, _orders) = channel();
        let (ring, rings) = channel();
        let bell = Arc::new(move || ring.send(()).unwrap_or_default());
        let player = Arc::new(Mutex::new(Player::new(orders, bell)));
        let mut all = Zones::default();
        all.hear(
            "Subscribed",
            &json!({"zones": [zone(1, "playing", "Lights", 1)]}),
        );
        lock(&player).news(News::Zones(all));
        lock(&player).choose(Some("o1".into()));
        let (asks, asked) = channel();
        let own = player.clone();
        let get = move |url: &str| {
            asks.send(url.to_string()).unwrap();
            // It is switched off while the first one answers.
            let look = lock(&own).look();
            lock(&own).set_look(Look {
                lyrics: false,
                ..look
            });
            Some((404, b"{}".to_vec()))
        };
        let folder = crate::tests::Folder::new();
        follow(player.clone(), Arc::new(get), folder.0.clone(), rings);
        assert!(asked
            .recv_timeout(Duration::from_secs(10))
            .unwrap()
            .contains(library::AT));
        assert!(asked.recv_timeout(Duration::from_millis(400)).is_err());
        lock(&player).close();
    }

    #[test]
    fn what_both_sites_have_is_made_into_one() {
        let own = json!({"syncedLyrics": LINES_}).to_string();
        let all = |file| {
            vec![
                ("get", own.clone()),
                (INDEX, index()),
                ("raw-lyrics/1.ttml", file),
            ]
        };
        let (get, asked) = sites(all(ttml([1, 3, 5])));
        let (words, soon) = found(BOTH, &get);
        let (words, whole) = sheet(words);
        assert!(soon && whole && words.is_by_word());
        assert_eq!(
            (words.from, words.verses[1].under.as_str()),
            (Site::Amll, "灯火")
        );
        assert_eq!(
            asked.lock().unwrap()[..],
            ["get", INDEX, "raw-lyrics/1.ttml"]
        );
        // It is slower in another recording: the times stay, and lrclib.net is asked who has them of each word.
        let mut other = all(ttml([2, 9, 20]));
        other.push((
            "search",
            json!([by_word([2, 9, 20]), by_word([1, 3, 5])]).to_string(),
        ));
        let (words, whole) = sheet(found(BOTH, &sites(other).0).0);
        assert!(whole && words.is_by_word());
        assert_eq!(
            (
                words.from,
                words.verses[1].at,
                words.verses[1].under.as_str()
            ),
            (Site::Lrclib, 3_000, "灯火")
        );
    }

    #[test]
    fn each_site_is_asked_only_when_it_is_on() {
        let all = vec![
            ("get", by_word([1, 3, 5]).to_string()),
            (INDEX, index()),
            ("raw-lyrics/1.ttml", ttml([1, 3, 5])),
        ];
        let one = |amll| Sites {
            library: false,
            amll,
            lrclib: !amll,
        };
        let (get, asked) = sites(all.clone());
        let (words, _) = sheet(found(one(true), &get).0);
        assert_eq!(words.from, Site::Amll);
        assert_eq!(asked.lock().unwrap()[..], [INDEX, "raw-lyrics/1.ttml"]);
        let (get, asked) = sites(all);
        let (words, soon) = found(one(false), &get);
        let (words, _) = sheet(words);
        assert!(!soon && words.from == Site::Lrclib && words.is_by_word());
        assert_eq!(asked.lock().unwrap()[..], ["get"]);
    }

    #[test]
    fn the_library_is_asked_first_and_alone_when_it_has_the_words() {
        let all = Sites {
            library: true,
            ..BOTH
        };
        let others = || {
            vec![
                ("get", json!({"syncedLyrics": LINES_}).to_string()),
                (INDEX, index()),
                ("raw-lyrics/1.ttml", ttml([1, 3, 5])),
            ]
        };
        let mut known = others();
        known.push(("library/lyrics", ttml([1, 3, 5])));
        let (get, asked) = sites(known);
        let (words, soon) = found(all, &get);
        let (words, whole) = sheet(words);
        assert!(!soon && whole && words.from == Site::Library && words.is_by_word());
        assert_eq!(words.verses[1].under, "灯火");
        assert_eq!(asked.lock().unwrap()[..], ["library/lyrics"]);
        // It has no times of them: the others have.
        let mut plain = others();
        plain.push(("library/lyrics", "<tt><body><p>we</p></body></tt>".into()));
        let (get, asked) = sites(plain);
        let (words, whole) = sheet(found(all, &get).0);
        assert!(whole && words.from == Site::Amll);
        assert_eq!(asked.lock().unwrap()[..2], ["library/lyrics", "get"]);
        // It does not answer: so have the others, and it is asked again when the song is played again.
        let (words, whole) = sheet(found(all, &sites(others()).0).0);
        assert!(!whole && words.from == Site::Amll);
    }

    #[test]
    fn it_is_said_who_is_told_what() {
        let of = |library, amll, lrclib| Sites {
            library,
            amll,
            lrclib,
        };
        assert_eq!(
            of(true, true, true).names(),
            "FinalLyrics、AMLL 和 lrclib.net"
        );
        assert_eq!(of(true, false, true).names(), "FinalLyrics 和 lrclib.net");
        assert_eq!(of(false, true, false).names(), "AMLL");
        let told = of(true, true, true).told();
        assert_eq!(told, "歌名、歌手、专辑和时长会发给 FinalLyrics，没有时再发给 lrclib.net；从 AMLL 只下载这首歌的歌词");
        assert_eq!(of(false, true, false).told(), "从 AMLL 只下载这首歌的歌词");
        assert!(!of(false, false, false).any());
        assert!(of(false, false, false).told().contains("关掉"));
    }

    #[test]
    fn it_is_said_in_english_too() {
        let all = [false, true].map(|library| {
            [false, true].map(|amll| {
                [false, true].map(|lrclib| Sites {
                    library,
                    amll,
                    lrclib,
                })
            })
        });
        lang::with(lang::Lang::En, || {
            for sites in all.into_iter().flatten().flatten() {
                let told = sites.told();
                assert!(told.ends_with('.') && !lang::has_chinese(&told), "{told}");
            }
            let names = |amll| Sites {
                library: true,
                amll,
                lrclib: true,
            };
            assert_eq!(names(true).names(), "FinalLyrics, AMLL, and lrclib.net");
            assert_eq!(names(false).names(), "FinalLyrics and lrclib.net");
            assert_eq!(names(true).told(), "The title, artist, album, and length go to FinalLyrics, and then to lrclib.net if it has no lyrics. Only this song’s lyrics are downloaded from AMLL.");
        });
    }

    #[test]
    fn one_that_does_not_answer_is_asked_again_with_the_next_time() {
        let own = json!({"syncedLyrics": LINES_}).to_string();
        let (words, whole) = sheet(found(BOTH, &sites(vec![("get", own)]).0).0);
        assert!(!whole && words.verses.len() == 3);
        let (words, whole) = sheet(
            found(
                BOTH,
                &sites(vec![
                    (INDEX, index()),
                    ("raw-lyrics/1.ttml", ttml([1, 3, 5])),
                ])
                .0,
            )
            .0,
        );
        assert!(!whole && words.from == Site::Amll);
        assert_eq!(found(BOTH, &sites(vec![]).0).0, None);
        // None of them has it.
        let nothing = [
            ("get", "{}"),
            ("search", "[]"),
            (INDEX, &index().replace("Lights", "Other")),
        ];
        let nothing = nothing.map(|(at, body)| (at, body.to_string())).to_vec();
        assert_eq!(found(BOTH, &sites(nothing).0).0, Some((Words::None, true)));
    }

    #[test]
    #[ignore = "asks lrclib.net and GitHub, over the network"]
    fn they_answer() {
        let folder = crate::tests::Folder::new();
        let mut amll = Amll::new(&folder.0);
        for (title, artist, seconds) in [
            ("Bohemian Rhapsody - Remastered 2011", "Queen", 354.0),
            ("Blinding Lights", "The Weeknd", 200.0),
            ("Lemon", "米津玄師", 255.0),
            ("晴天", "周杰倫", 269.0),
        ] {
            let song = Song {
                title: title.into(),
                artist: artist.into(),
                album: String::new(),
                seconds,
            };
            for (amll_, lrclib) in [(true, false), (false, true), (true, true)] {
                let begun = Instant::now();
                let sites = Sites {
                    library: false,
                    amll: amll_,
                    lrclib,
                };
                let ask = (&mut Library::default(), &mut amll);
                let words = find(&song, sites, ask, &internet(), |_| ());
                // Not the words themselves.
                let told = match &words {
                    Some((Words::Timed(sheet), _)) => {
                        let meant = sheet.verses.iter().filter(|v| !v.under.is_empty());
                        let (all, by_word) = (sheet.verses.len(), sheet.is_by_word());
                        format!(
                            "{all} lines, {} meant, by word {by_word}, {:?}",
                            meant.count(),
                            sheet.from
                        )
                    }
                    Some((Words::Plain(_), _)) => "without times".into(),
                    Some((Words::None, all)) => format!("nothing, {all}"),
                    None => "no telling".into(),
                };
                println!("{title}: {sites:?} {told} {:?}", begun.elapsed());
                assert!(words.is_some());
            }
        }
    }

    #[test]
    #[ignore = "reads a folder of real files, which is not here"]
    fn real_files_are_read() {
        amll::read_all(Path::new(&std::env::var("AMLL_FILES").unwrap()));
    }
}
