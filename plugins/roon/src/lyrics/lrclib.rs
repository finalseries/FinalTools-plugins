//! What lrclib.net has: when each line is sung of many songs, and of some also when each word is.

use serde::Deserialize;

use super::sheet::{Sheet, Site};
use super::{file, line, shorn, written, Get, Song, Words, LINES, NEAR};

const AT: &str = "https://lrclib.net/api/";
/// What a shop adds to a title.
const ADDED: &[&str] = &[
    "remaster", "version", "edition", "mono", "stereo", "feat", "bonus",
];

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Record {
    duration: Option<f64>,
    synced_lyrics: Option<String>,
    plain_lyrics: Option<String>,
    /// It has the times of words. It says so also where a line is one.
    has_word_sync: bool,
    lyricsfile: Option<String>,
}

impl Record {
    fn by_word(&self) -> Option<Sheet> {
        let verses = file::read(self.lyricsfile.as_deref()?)?;
        Some(Sheet::new(verses, Site::Lrclib)).filter(Sheet::is_by_word)
    }

    fn words(&self) -> Words {
        if let Some(sheet) = self.by_word().filter(|_| self.has_word_sync) {
            return Words::Timed(sheet.into());
        }
        let timed = self.synced_lyrics.as_deref().map(timed).unwrap_or_default();
        if !timed.is_empty() {
            return Words::timed(timed);
        }
        let plain = self.plain_lyrics.as_deref().unwrap_or_default();
        let plain: Vec<String> = plain.trim().lines().take(LINES).map(line).collect();
        match plain.iter().all(String::is_empty) {
            true => Words::None,
            false => Words::Plain(plain.into()),
        }
    }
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

/// What it has of a song.
#[derive(Default)]
pub struct Found {
    /// None when there was no telling: that may be another time.
    pub words: Option<Words>,
    /// All of about that name and as long, if they were asked for.
    near: Option<Vec<Record>>,
}

/// All of about that name and as long as the song.
fn near(song: &Song, get: &Get) -> Option<Vec<Record>> {
    // Several artists are one in the other's list.
    let artist = song.artist.split([',', '/']).next().unwrap_or_default();
    let near = format!(
        "{AT}search?track_name={}&artist_name={}",
        written(shorn(&song.title, ADDED, &[])),
        written(artist.trim()),
    );
    let (200, body) = get(&near)? else {
        return None;
    };
    let mut found: Vec<Record> = serde_json::from_slice(&body).ok()?;
    let fits = |r: &Record| r.duration.is_some_and(|d| (d - song.seconds).abs() <= NEAR);
    found.retain(fits);
    Some(found)
}

pub fn find(song: &Song, get: &Get) -> Found {
    let exact = format!(
        "{AT}get?track_name={}&artist_name={}&album_name={}&duration={}",
        written(&song.title),
        written(&song.artist),
        written(&song.album),
        song.seconds.round() as u32,
    );
    let mut own = None;
    match get(&exact) {
        None => return Found::default(),
        Some((200, body)) => match serde_json::from_slice::<Record>(&body) {
            Ok(record) => own = Some(record.words()),
            Err(_) => return Found::default(),
        },
        Some(_) => {}
    }
    if matches!(own, Some(Words::Timed(_))) {
        return Found {
            words: own,
            near: None,
        };
    }
    // What came first is good enough when that is not answered.
    let near = near(song, get);
    for words in near.iter().flatten().map(Record::words) {
        match words {
            Words::Timed(_) => {
                own = Some(words);
                break;
            }
            Words::Plain(_) if matches!(own, None | Some(Words::None)) => own = Some(words),
            _ => {}
        }
    }
    let nothing = near.is_some().then_some(Words::None);
    Found {
        words: own.or(nothing),
        near,
    }
}

impl Found {
    /// The same lines with when each of their words is sung, if it has them of the same recording.
    pub fn by_word(self, own: &Sheet, song: &Song, get: &Get) -> Option<Sheet> {
        let near = self.near.or_else(|| near(song, get))?;
        let known = near.iter().filter(|r| r.has_word_sync);
        let mut known = known.filter_map(Record::by_word);
        let better = known.find(|sheet| own.agrees(sheet))?;
        Some(better.meaning(own))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lyrics::LONG;
    use serde_json::{json, Value};
    use std::sync::{Arc, Mutex};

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
        let words = find(&song(), &get).words;
        assert_eq!(words, Some(Words::timed(vec![(1000, "一".into())])));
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
            find(&song(), &get).words,
            Some(Words::timed(vec![(2000, "对的".into())]))
        );
        assert!(asked.lock().unwrap()[1]
            .ends_with("search?track_name=%E6%99%B4%E5%A4%A9&artist_name=A%26B"));
        // Without times is better than nothing, and the right song's before another's.
        let plain = Some((200, json!({"plainLyrics": "自己的"})));
        let other = json!([{"duration": 200.0, "plainLyrics": "别人的"}]);
        for second in [Some((200, other)), Some((500, json!({}))), None] {
            let (get, _) = answers(vec![plain.clone(), second]);
            assert_eq!(
                find(&song(), &get).words,
                Some(Words::Plain(vec!["自己的".into()].into()))
            );
        }
        let near = json!([
            {"duration": 201.0, "plainLyrics": "A"},
            {"duration": 200.0, "plainLyrics": "B"},
        ]);
        let (get, _) = answers(vec![Some((200, json!({}))), Some((200, near))]);
        assert_eq!(
            find(&song(), &get).words,
            Some(Words::Plain(vec!["A".into()].into()))
        );
        let (get, _) = answers(vec![Some((404, json!({}))), Some((200, json!([])))]);
        assert_eq!(find(&song(), &get).words, Some(Words::None));
        // No telling is not that there are none.
        for all in [
            vec![None],
            vec![Some((404, json!({}))), None],
            vec![Some((200, json!("?")))],
        ] {
            assert_eq!(find(&song(), &answers(all).0).words, None);
        }
    }
}
