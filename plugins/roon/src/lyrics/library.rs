//! FinalLyrics, the library of who makes this program: words with their times, what they mean and how they are read, for the
//! songs it has. It is asked before all others, and nobody else is when it has the words with their times. It is told a song's
//! title, artist, album and length, and a second time only its title, as it is written in either Chinese script.

use std::time::{Duration, Instant};

use serde::Deserialize;

use super::amll::{read, title, OTHER, SAME};
use super::sheet::{plain, Sheet, Site};
use super::{shorn, written, Get, Silent, Song, NEAR};
use crate::chinese;

pub const AT: &str = "https://lyrics.finalseries.app/api/";
/// When it did not answer it is let be for so long.
const RESTS: Duration = Duration::from_secs(600);
/// Once each, what lines mean and how they are said is in the lines. How letters are read is there only when it is asked for.
const HOW: &str = "style=amll&ruby=true";
/// Songs that have a title in their own.
const MOST: usize = 10;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    track_name: String,
    artist_name: String,
    duration: f64,
    #[serde(default)]
    ttml_lyrics: String,
}

/// The words of a file of its. None when they have no times: another may have those.
fn sheet(text: &str) -> Option<Sheet> {
    read(text, crate::win::is_traditional(), Site::Library)
}

/// Those who play a song. A stroke or an ampersand within a name is part of it: AC/DC is not DC.
fn artists(text: &str) -> Vec<String> {
    let mut all = text.replace(" / ", ";").replace(" & ", ";");
    all.retain(|c| !c.is_control());
    // One language: what stands between names.
    let several = all.split([',', ';', '、', '，']);
    several.map(plain).filter(|a| !a.is_empty()).collect()
}

#[derive(Default)]
pub struct Library {
    /// Since when it is let be.
    pub silent: Option<Instant>,
}

impl Library {
    /// The status and what came with it: 200, that there is none, or that it does not take this question. The last says nothing
    /// of other songs.
    fn ask(&mut self, what: &str, get: &Get) -> Result<(u32, Vec<u8>), Silent> {
        if self.silent.is_some_and(|at| at.elapsed() < RESTS) {
            return Err(Silent);
        }
        let answer = get(&format!("{AT}{what}"));
        let answer = answer.filter(|a| matches!(a.0, 200 | 400 | 404 | 413 | 414 | 422 | 431));
        self.silent = answer.is_none().then(Instant::now);
        answer.ok_or(Silent)
    }

    /// It answered, but not as it does: something else is at its address.
    fn odd(&mut self) -> Silent {
        self.silent = Some(Instant::now());
        Silent
    }

    /// The words of a song with their times, if it has them.
    pub fn find(&mut self, song: &Song, get: &Get) -> Result<Option<Sheet>, Silent> {
        let exact = format!(
            "lyrics?format=ttml&{HOW}&track_name={}&artist_name={}&album_name={}&duration={}",
            written(&song.title),
            written(&song.artist),
            written(&song.album),
            song.seconds,
        );
        match self.ask(&exact, get)? {
            (200, body) => {
                let text = String::from_utf8(body).ok().filter(|t| t.contains("<tt"));
                return Ok(sheet(&text.ok_or_else(|| self.odd())?));
            }
            (404, _) => {}
            _ => return Ok(None),
        }
        // It knows a song by all of its artists and in one script; a player may name one of them, or write it in the other.
        let name = title(&song.title);
        let by = artists(&song.artist);
        if name.is_empty() || by.is_empty() {
            return Ok(None);
        }
        for way in chinese::ways(shorn(&song.title, SAME, OTHER)) {
            let search = format!("search?{HOW}&limit={MOST}&track_name={}", written(&way));
            let body = match self.ask(&search, get)? {
                (200, body) => body,
                // It has an answer to each search, if only an empty one.
                (404, _) => return Err(self.odd()),
                _ => return Ok(None),
            };
            let found = serde_json::from_slice::<Vec<Record>>(&body).map_err(|_| self.odd())?;
            let mut found: Vec<Record> = found
                .into_iter()
                .filter(|r| {
                    (r.duration - song.seconds).abs() <= NEAR
                        && title(&r.track_name) == name
                        && artists(&r.artist_name).iter().any(|a| by.contains(a))
                })
                .collect();
            let off = |r: &Record| (r.duration - song.seconds).abs();
            found.sort_by(|a, b| off(a).total_cmp(&off(b)));
            if let Some(sheet) = found.iter().find_map(|r| sheet(&r.ttml_lyrics)) {
                return Ok(Some(sheet));
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    // Made up, as all words here are.
    const FILE: &str = r#"<tt><body><div itunes:song-part="Chorus"><p begin="1.0" end="2.0"><span begin="1.0" end="1.5">灯</span><span begin="1.5" end="2.0">火</span></p></div></body></tt>"#;

    fn song() -> Song {
        Song {
            title: "灯火 (2011 Remaster)".into(),
            artist: "甲, 乙".into(),
            album: "专辑".into(),
            seconds: 200.4,
        }
    }

    type Answer = Option<(u32, String)>;

    /// What it finds when it is answered so, and what it asked.
    fn find(
        library: &mut Library,
        all: Vec<Answer>,
    ) -> (Result<Option<Sheet>, Silent>, Vec<String>) {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let (asks, all) = (asked.clone(), Mutex::new(all.into_iter()));
        let get: Get = Arc::new(move |url: &str| {
            asks.lock().unwrap().push(url.to_string());
            let (status, body) = all.lock().unwrap().next().expect("no more questions")?;
            Some((status, body.into_bytes()))
        });
        let found = library.find(&song(), &get);
        let asked = asked.lock().unwrap().clone();
        (found, asked)
    }

    fn none() -> Answer {
        Some((404, "{}".into()))
    }

    fn listed(name: &str, by: &str, duration: f64, file: &str) -> serde_json::Value {
        json!({"trackName": name, "artistName": by, "duration": duration, "ttmlLyrics": file, "syncedLyrics": null})
    }

    #[test]
    fn a_song_it_knows_by_that_name_is_one_question() {
        let (found, asked) = find(&mut Library::default(), vec![Some((200, FILE.into()))]);
        let sheet = found.unwrap().unwrap();
        assert_eq!((sheet.from, sheet.is_by_word()), (Site::Library, true));
        assert!(sheet.verses[0].chorus);
        assert_eq!(asked.len(), 1);
        assert!(asked[0].starts_with(&format!("{AT}lyrics?")));
        for part in ["&ruby=true", "%282011%20Remaster%29", "&duration=200.4"] {
            assert!(asked[0].contains(part), "{}", asked[0]);
        }
        // Without times they are no better than none.
        let file = "<tt><body><p>灯火</p></body></tt>";
        let (found, asked) = find(&mut Library::default(), vec![Some((200, file.into()))]);
        assert_eq!((found, asked.len()), (Ok(None), 1));
    }

    #[test]
    fn it_is_found_by_one_artist_and_in_the_other_script() {
        let empty = || Some((200, "[]".to_string()));
        let known = json!([
            listed("燈火", "甲", 230.0, FILE),
            listed("燈火 (Live)", "甲", 200.0, FILE),
            listed("燈火", "丙", 200.0, FILE),
            listed("燈火", "甲、丁", 201.5, FILE),
        ]);
        let answers = vec![none(), empty(), Some((200, known.to_string()))];
        let (found, asked) = find(&mut Library::default(), answers);
        assert!(found.unwrap().is_some());
        assert!(asked[1].ends_with(&format!("&track_name={}", written("灯火"))));
        assert!(asked[2].ends_with(&format!("&track_name={}", written("燈火"))));
        // None of the others is this song.
        let others = json!([known[0], known[1], known[2]]).to_string();
        let answers = vec![none(), Some((200, others)), empty()];
        assert_eq!(find(&mut Library::default(), answers).0, Ok(None));
    }

    #[test]
    fn a_name_with_a_stroke_in_it_is_one() {
        for (text, all) in [
            ("AC/DC", &["acdc"][..]),
            ("DC", &["dc"]),
            ("甲 / 乙 & 丙", &["甲", "乙", "丙"]),
            ("甲, 乙、丙;丁", &["甲", "乙", "丙", "丁"]),
            (" / ", &[]),
        ] {
            assert_eq!(artists(text), all, "{text}");
        }
    }

    #[test]
    fn a_question_it_does_not_take_says_nothing_of_the_next_song() {
        for status in [400, 414] {
            let no = || Some((status, String::new()));
            for answers in [vec![no()], vec![none(), no()]] {
                let mut library = Library::default();
                assert_eq!(find(&mut library, answers).0, Ok(None));
                let (found, _) = find(&mut library, vec![Some((200, FILE.into()))]);
                assert!(found.unwrap().is_some());
            }
        }
    }

    #[test]
    fn while_it_does_not_answer_it_is_let_be() {
        let page = || Some((200, "<html>".to_string()));
        for bad in [
            vec![None],
            vec![Some((530, String::new()))],
            vec![Some((429, String::new()))],
            vec![page()],
            // Nothing of its is there.
            vec![none(), none()],
            vec![none(), page()],
        ] {
            let mut library = Library::default();
            assert_eq!(find(&mut library, bad).0, Err(Silent));
            let (found, asked) = find(&mut library, vec![]);
            assert_eq!((found, asked.len()), (Err(Silent), 0));
        }
    }

    /// Over plain HTTP, which only this test does.
    fn local(at: String) -> Get {
        use std::io::{Read, Write};
        Arc::new(move |url: &str| {
            let path = url.strip_prefix(AT)?;
            let mut to = std::net::TcpStream::connect(&at).ok()?;
            write!(to, "GET /api/{path} HTTP/1.0\r\nHost: {at}\r\n\r\n").ok()?;
            let mut all = Vec::new();
            to.read_to_end(&mut all).ok()?;
            let end = all.windows(4).position(|w| w == b"\r\n\r\n")?;
            let status = std::str::from_utf8(&all[..end]).ok()?.split(' ').nth(1)?;
            Some((status.parse().ok()?, all[end + 4..].to_vec()))
        })
    }

    #[test]
    #[ignore = "asks the library, or the one at LIBRARY_AT (127.0.0.1:3300), for the songs in the file LIBRARY_SONGS, which is not here"]
    fn a_real_one_answers() {
        let get = std::env::var("LIBRARY_AT").map_or_else(|_| super::super::internet(), local);
        let songs = std::fs::read(std::env::var("LIBRARY_SONGS").unwrap()).unwrap();
        // Each is its title, artist, album and seconds.
        let songs: Vec<(String, String, String, f64)> = serde_json::from_slice(&songs).unwrap();
        let (mut found, mut by_word, mut slowest) = (0, 0, Duration::ZERO);
        let (mut meant, mut ruby, mut roman, mut chorus) = (0, 0, 0, 0);
        for (title, artist, album, seconds) in &songs {
            let song = Song {
                title: title.clone(),
                artist: artist.clone(),
                album: album.clone(),
                seconds: *seconds,
            };
            let begun = Instant::now();
            let sheet = Library::default().find(&song, &get).unwrap();
            slowest = slowest.max(begun.elapsed());
            let Some(sheet) = sheet else {
                println!("none: {title} / {artist}");
                continue;
            };
            let any = |is: fn(&super::super::sheet::Verse) -> bool| {
                usize::from(sheet.verses.iter().any(is))
            };
            found += 1;
            by_word += usize::from(sheet.is_by_word());
            meant += any(|v| !v.under.is_empty());
            ruby += any(|v| !v.ruby.is_empty());
            roman += any(|v| !v.roman.is_empty());
            chorus += any(|v| v.chorus);
        }
        println!(
            "{found} of {}, {by_word} by word, {meant} meant, {ruby} with readings, {roman} in Latin letters, {chorus} with a chorus, the slowest {slowest:?}",
            songs.len()
        );
    }
}
