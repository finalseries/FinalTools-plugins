//! The words of what plays, from lrclib.net, until the person switches them off: Roon tells an extension none. It is told a song's
//! title, artist, album and length, and nothing about the person.

use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::lock;
use crate::net;
use crate::player::Player;
use crate::zones::Playing;

const AT: &str = "https://lrclib.net/api/";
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
    /// Each with the milliseconds from the song's start.
    Timed(Arc<Vec<(u32, String)>>),
    Plain(Arc<Vec<String>>),
    /// Nobody has written them down, or there are none.
    None,
}

/// Asks for an address: the answer's status and body, or nothing.
pub type Get = Arc<dyn Fn(&str) -> Option<(u32, Vec<u8>)> + Send + Sync>;

pub fn internet() -> Get {
    Arc::new(net::get)
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Record {
    duration: Option<f64>,
    synced_lyrics: Option<String>,
    plain_lyrics: Option<String>,
}

impl Record {
    fn words(&self) -> Words {
        let timed = self.synced_lyrics.as_deref().map(timed).unwrap_or_default();
        if !timed.is_empty() {
            return Words::Timed(timed.into());
        }
        let plain = self.plain_lyrics.as_deref().unwrap_or_default();
        let plain: Vec<String> = plain.trim().lines().take(LINES).map(line).collect();
        match plain.iter().all(String::is_empty) {
            true => Words::None,
            false => Words::Plain(plain.into()),
        }
    }
}

fn line(text: &str) -> String {
    text.trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(LONG)
        .collect()
}

/// `[01:02.34]`, or with three digits or none after the point, as milliseconds. What comes after it as well.
fn stamp(text: &str) -> Option<(u32, &str)> {
    let (inside, rest) = text.strip_prefix('[')?.split_once(']')?;
    let (minutes, seconds) = inside.split_once(':')?;
    let (seconds, part) = seconds.split_once(['.', ':']).unwrap_or((seconds, ""));
    let digits = |t: &str, most: usize| {
        let good = t.len() <= most && t.bytes().all(|b| b.is_ascii_digit());
        good.then(|| t.parse::<u32>().unwrap_or(0))
    };
    let (minutes, seconds) = (digits(minutes, 3)?, digits(seconds, 2)?);
    let part = digits(part, 3)? * [0, 100, 10, 1][part.len()];
    Some(((minutes * 60 + seconds) * 1000 + part, rest))
}

/// The lines of an LRC file in the order of their times.
fn timed(text: &str) -> Vec<(u32, String)> {
    let mut lines = Vec::new();
    // As much sooner as that says.
    let mut sooner = 0i64;
    for one in text.lines() {
        let mut rest = one.trim();
        if let Some(offset) = rest.strip_prefix("[offset:") {
            let offset = offset.trim_end_matches(']').trim();
            sooner = offset.parse().unwrap_or(0);
            continue;
        }
        let mut at = Vec::new();
        while let Some((stamp, after)) = stamp(rest) {
            at.push(stamp);
            rest = after.trim_start();
        }
        if !at.is_empty() {
            let words = std::iter::repeat_n(line(rest), at.len());
            lines.extend(at.into_iter().zip(words));
        }
    }
    let end = i64::from(ft_plugin_guest::core::strip::MAX_LENGTH);
    for (at, _) in &mut lines {
        *at = i64::from(*at).saturating_sub(sooner).clamp(0, end) as u32;
    }
    lines.sort_by_key(|l| l.0);
    lines.truncate(LINES);
    lines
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

/// Without what a shop adds: `(2011 Remaster)`, ` - Remastered`.
fn bare(title: &str) -> &str {
    let cut = [" (", "（", " [", " - "].iter().filter_map(|b| {
        let at = title.find(b).filter(|at| *at > 0)?;
        let added = title[at..].to_lowercase();
        let known = [
            "remaster", "version", "edition", "mono", "stereo", "feat", "bonus",
        ];
        known.iter().any(|k| added.contains(k)).then_some(at)
    });
    title[..cut.min().unwrap_or(title.len())].trim()
}

/// Asks for a song's words. None when there was no telling: that may be another time.
pub fn find(song: &Song, get: &Get) -> Option<Words> {
    // Several artists are one in the other's list.
    let artist = song
        .artist
        .split([',', '/'])
        .next()
        .unwrap_or_default()
        .trim();
    let exact = format!(
        "{AT}get?track_name={}&artist_name={}&album_name={}&duration={}",
        written(&song.title),
        written(&song.artist),
        written(&song.album),
        song.seconds.round() as u32,
    );
    let mut plain = None;
    if let (200, body) = get(&exact)? {
        match serde_json::from_slice::<Record>(&body).ok()?.words() {
            words @ Words::Timed(_) => return Some(words),
            words => plain = Some(words),
        }
    }
    let near = format!(
        "{AT}search?track_name={}&artist_name={}",
        written(bare(&song.title)),
        written(artist),
    );
    let found: Vec<Record> = match get(&near) {
        Some((200, body)) => serde_json::from_slice(&body).ok()?,
        // What came first is good enough.
        _ => return plain,
    };
    let fits = |r: &&Record| r.duration.is_some_and(|d| (d - song.seconds).abs() <= NEAR);
    let mut best = plain.unwrap_or(Words::None);
    for words in found.iter().filter(fits).map(Record::words) {
        match words {
            Words::Timed(_) => return Some(words),
            Words::Plain(_) if best == Words::None => best = words,
            _ => {}
        }
    }
    Some(best)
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

/// Finds the words of what `player` plays, each time it `rings`, until it is closed.
pub fn follow(player: Arc<Mutex<Player>>, get: Get, rings: Receiver<()>) {
    std::thread::spawn(move || {
        let mut known = Known::default();
        // The song that is next, from when on it is asked for, and how often it was.
        let mut next: Option<(Song, Instant, u32)> = None;
        loop {
            let wanted = {
                let player = lock(&player);
                if player.is_closed() {
                    break;
                }
                player.sung().filter(|_| player.words().is_none())
            };
            let mut wait = None;
            if let Some(song) = wanted {
                if let Some(words) = known.get(&song).cloned() {
                    lock(&player).learn(song, words);
                    continue;
                }
                let now = Instant::now();
                let same = next.take().filter(|n| n.0 == song);
                let (_, at, tries) = same.unwrap_or((song.clone(), now + SETTLES, 0));
                let left = at.saturating_duration_since(now);
                if tries < TRIES && left.is_zero() {
                    match find(&song, &get) {
                        Some(words) => known.learn(song, words),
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
    use std::sync::mpsc::channel;

    fn song() -> Song {
        Song {
            title: "晴天 (2011 Remaster)".into(),
            artist: "A&B, C".into(),
            album: "专辑".into(),
            seconds: 200.4,
        }
    }

    /// Answers in this order, and what was asked.
    fn answers(all: Vec<Option<(u32, Value)>>) -> (Get, Arc<Mutex<Vec<String>>>) {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let (asks, all) = (asked.clone(), Mutex::new(all.into_iter()));
        let get = move |url: &str| {
            asks.lock().unwrap().push(url.to_string());
            let (status, body) = all.lock().unwrap().next().expect("no more questions")?;
            Some((status, body.to_string().into_bytes()))
        };
        (Arc::new(get), asked)
    }

    #[test]
    fn a_file_is_read_with_its_times_in_order() {
        let text = "[ar:A]\n[offset:+500]\n[00:12.50][01:02.5] 副歌 \n[00:01.234]一\n[00:20]\nno time\n[x:1]\n[00:0a]b";
        let own: Vec<(u32, &str)> = vec![
            (734, "一"),
            (12_000, "副歌"),
            (19_500, ""),
            (62_000, "副歌"),
        ];
        let read = timed(text);
        let read: Vec<_> = read.iter().map(|l| (l.0, l.1.as_str())).collect();
        assert_eq!(read, own);
        assert_eq!(timed("[00:00.10]a\n[offset:9999]")[0].0, 0);
        assert_eq!(timed(&"[00:01.00]a\n".repeat(LINES + 5)).len(), LINES);
        assert_eq!(line(&"长".repeat(LONG + 9)).chars().count(), LONG);
    }

    #[test]
    fn repeated_times_keep_the_same_cleaned_characters() {
        let prefix = "x".repeat(LONG - 2);
        let text = format!("[00:02] [00:01][00:02] \u{0} {prefix}\t🟢y \n[00:02]z");
        let cleaned = format!(" {prefix}🟢");
        assert_eq!(
            timed(&text),
            [
                (1000, cleaned.clone()),
                (2000, cleaned.clone()),
                (2000, cleaned),
                (2000, "z".into()),
            ]
        );
    }

    #[test]
    fn earlier_blank_lines_survive_the_limit_after_an_offset() {
        let times = "[00:02]".repeat(LINES);
        let read = timed(&format!("{times}x\n[00:01][00:01]\t\n[offset:1500]"));
        assert_eq!(read.len(), LINES);
        assert_eq!(&read[..2], &[(0, String::new()), (0, String::new())]);
        assert!(read[2..].iter().all(|(at, text)| *at == 500 && text == "x"));
    }

    #[test]
    fn it_asks_for_the_song_and_takes_what_is_timed() {
        let (get, asked) = answers(vec![Some((200, json!({"syncedLyrics": "[00:01.00]一"})))]);
        let words = find(&song(), &get);
        assert_eq!(words, Some(Words::Timed(vec![(1000, "一".into())].into())));
        let asked = asked.lock().unwrap().join("\n");
        assert_eq!(asked, "https://lrclib.net/api/get?track_name=%E6%99%B4%E5%A4%A9%20%282011%20Remaster%29&artist_name=A%26B%2C%20C&album_name=%E4%B8%93%E8%BE%91&duration=200");
    }

    #[test]
    fn otherwise_it_looks_for_one_as_long() {
        let found = json!([
            {"duration": 260.0, "syncedLyrics": "[00:01.00]别的"},
            {"duration": 201.0, "plainLyrics": "一\n\n二"},
            {"duration": 199.0, "syncedLyrics": "[00:02.00]对的"},
        ]);
        let (get, asked) = answers(vec![Some((404, json!({}))), Some((200, found))]);
        assert_eq!(
            find(&song(), &get),
            Some(Words::Timed(vec![(2000, "对的".into())].into()))
        );
        assert!(asked.lock().unwrap()[1]
            .ends_with("search?track_name=%E6%99%B4%E5%A4%A9&artist_name=A%26B"));
        // Without times is better than nothing, and the right song's before another's.
        let plain = Some((200, json!({"plainLyrics": "自己的"})));
        let other = json!([{"duration": 200.0, "plainLyrics": "别人的"}]);
        for second in [Some((200, other)), Some((500, json!({}))), None] {
            let (get, _) = answers(vec![plain.clone(), second]);
            assert_eq!(
                find(&song(), &get),
                Some(Words::Plain(vec!["自己的".into()].into()))
            );
        }
        let near = json!([
            {"duration": 201.0, "plainLyrics": "A"},
            {"duration": 200.0, "plainLyrics": "B"},
        ]);
        let (get, _) = answers(vec![Some((200, json!({}))), Some((200, near))]);
        assert_eq!(
            find(&song(), &get),
            Some(Words::Plain(vec!["A".into()].into()))
        );
        let (get, _) = answers(vec![Some((404, json!({}))), Some((200, json!([])))]);
        assert_eq!(find(&song(), &get), Some(Words::None));
        // No telling is not that there are none.
        for all in [
            vec![None],
            vec![Some((404, json!({}))), None],
            vec![Some((200, json!("?")))],
        ] {
            assert_eq!(find(&song(), &answers(all).0), None);
        }
    }

    #[test]
    fn only_what_a_shop_adds_is_left_out() {
        assert_eq!(bare("Hey Jude - Remastered 2015"), "Hey Jude");
        assert_eq!(bare("歌（Live Version）"), "歌");
        for whole in ["(I Can't Get No) Satisfaction", "Song (Part 2)", "A - B"] {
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
        let show = |lyrics| lock(&player).set_look(Look { lyrics, ..look });
        show(false);
        plays("off");
        let (asks, asked) = channel();
        let get = move |url: &str| {
            asks.send(url.to_string()).unwrap();
            let words = json!({"syncedLyrics": "[00:01.00]一"});
            Some((200, words.to_string().into_bytes()))
        };
        follow(player.clone(), Arc::new(get), rings);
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

    #[test]
    #[ignore = "asks lrclib.net, over the network"]
    fn it_answers() {
        let song = Song {
            title: "Bohemian Rhapsody - Remastered 2011".into(),
            artist: "Queen".into(),
            album: "A Night At The Opera".into(),
            seconds: 354.0,
        };
        let words = find(&song, &internet());
        assert!(matches!(words, Some(Words::Timed(_))), "{words:?}");
    }
}
