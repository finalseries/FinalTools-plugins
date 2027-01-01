//! The short way to a song: YouTube is asked for its address right here, as yt-dlp would ask it, and the first seconds of it
//! are here a moment later. yt-dlp itself takes some seconds to start, and then waits for as long as an ad would take where
//! it was given one. It stays for all that this way does not lead to.
//!
//! What is asked is one of the players yt-dlp asks by default, which needs no riddle solved, is told of no ads, and is not
//! told who asks. Songs that are not for everybody it does not have.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::api::{Ask, Fetch};
use super::tape::Get;
use crate::lock;
use crate::net::Line;

/// See `visionos` in yt-dlp's `extractor/youtube/_base.py`.
const NAME: &str = "VISIONOS";
const NUMBER: &str = "101";
const VERSION: &str = "1.02";
const AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15";
const PLAYER: &str = "https://www.youtube.com/youtubei/v1/player?prettyPrint=false";
/// Gives whoever comes a number to say from then on. Without one many songs are only for who signs in.
const VISITOR: &str = "https://www.youtube.com/youtubei/v1/visitor_id?prettyPrint=false";
/// Where songs and films are.
const HOST: &str = ".googlevideo.com";
/// An address is good for six hours. It is asked for anew before that.
const GOOD: Duration = Duration::from_secs(60 * 60);
const NEW: Duration = Duration::from_secs(10 * 60);
/// So many are remembered.
const KEPT: usize = 32;
/// A site that is asked too much is left alone this way for so long.
const RESTS: Duration = Duration::from_secs(60);
/// The film is not larger than its place.
const HIGH: u64 = 720;

/// Where a file is, and how large it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    url: String,
    /// The visitor who was told of it.
    by: String,
    pub size: usize,
}

/// Where the song with an id is, and its film.
#[derive(Clone, Debug, PartialEq)]
pub struct Places {
    pub song: Place,
    pub film: Option<Place>,
    /// What to make the song quieter by, as a part, so that it is no louder than others.
    pub evens: f64,
}

/// Gets a part of what is at an address.
type Part =
    Arc<dyn Fn(&str, (usize, usize), &mut dyn FnMut(&[u8]) -> bool) -> Option<u32> + Send + Sync>;

/// The number YouTube gave this program. It says nothing of the person or the account. Of about one visitor in three it wants
/// more proof than there is here, and gives them only the beginnings of songs; whoever was given a whole one is given all.
/// So such a one is kept, as a browser does.
struct Visitor {
    /// With whether it is known to be good.
    own: Mutex<Option<(String, bool)>>,
    file: Option<PathBuf>,
}

impl Visitor {
    fn new(file: Option<PathBuf>) -> Visitor {
        let kept = file.as_ref().and_then(|f| std::fs::read_to_string(f).ok());
        let is_one =
            |v: &String| (1..=1024).contains(&v.len()) && v.bytes().all(|b| b.is_ascii_graphic());
        Visitor {
            own: Mutex::new(kept.filter(is_one).map(|v| (v, true))),
            file,
        }
    }

    /// This one was given more than the beginning of a song.
    fn is_good(&self, visitor: &str) {
        let mut own = lock(&self.own);
        if let Some((_, good)) = own.as_mut().filter(|(v, good)| v == visitor && !good) {
            *good = true;
            if let Some(file) = &self.file {
                let _ = std::fs::write(file, visitor);
            }
        }
    }

    /// This one is not. The next song is asked for by another.
    fn is_refused(&self, visitor: &str) {
        let mut own = lock(&self.own);
        if own.as_ref().is_some_and(|(v, _)| v == visitor) {
            *own = None;
            if let Some(file) = &self.file {
                let _ = std::fs::remove_file(file);
            }
        }
    }
}

pub struct Quick {
    ask: Fetch,
    part: Part,
    kept: Mutex<Vec<(String, Instant, Option<Places>)>>,
    rests: Mutex<Option<Instant>>,
    visitor: Arc<Visitor>,
}

impl Quick {
    /// `file` is for the visitor's number.
    pub fn new(line: Arc<Line>, file: Option<PathBuf>) -> Quick {
        let own = line.clone();
        Quick::by(
            Arc::new(move |a| own.ask(&a.url, &a.headers, a.body.as_deref())),
            Arc::new(move |url, of, on| line.part(url, of, on)),
            file,
        )
    }

    pub(super) fn by(ask: Fetch, part: Part, file: Option<PathBuf>) -> Quick {
        Quick {
            ask,
            part,
            kept: Mutex::default(),
            rests: Mutex::default(),
            visitor: Arc::new(Visitor::new(file)),
        }
    }

    /// Asked for once, and whoever comes meanwhile waits for it. To ask early makes the connection too.
    pub fn visitor(&self) -> Option<String> {
        let mut own = lock(&self.visitor.own);
        if let Some((visitor, _)) = own.as_ref() {
            return Some(visitor.clone());
        }
        let (200, answer) = (self.ask)(&asking(VISITOR, "", None))? else {
            return None;
        };
        let answer: Value = serde_json::from_slice(&answer).ok()?;
        let visitor = answer["responseContext"]["visitorData"].as_str()?;
        *own = Some((visitor.into(), false));
        Some(visitor.into())
    }

    /// Where the song with this id is. None when this way does not lead there. A film may take `most` bytes.
    pub fn find(&self, id: &str, most: usize) -> Option<Places> {
        {
            let mut kept = lock(&self.kept);
            // That there is none may be another a while later.
            kept.retain(|(_, at, of)| at.elapsed() < if of.is_some() { GOOD } else { RESTS });
            if let Some((.., places)) = kept.iter().find(|k| k.0 == id) {
                return places.clone();
            }
        }
        if lock(&self.rests).is_some_and(|until| Instant::now() < until) {
            return None;
        }
        let visitor = self.visitor()?;
        let answer = match (self.ask)(&asking(PLAYER, id, Some(&visitor))) {
            Some((200, answer)) => serde_json::from_slice::<Value>(&answer).ok()?,
            Some((403 | 429, _)) => {
                *lock(&self.rests) = Some(Instant::now() + RESTS);
                return None;
            }
            // Of what went wrong on the way nothing is kept.
            _ => return None,
        };
        let places = places(&answer, id, most, &visitor);
        // Others are to sign in for their age, which is about the song.
        let why = answer["playabilityStatus"]["reason"].as_str();
        if why.is_some_and(|why| why.contains("not a bot")) {
            self.visitor.is_refused(&visitor);
        }
        let mut kept = lock(&self.kept);
        kept.retain(|k| k.0 != id);
        if kept.len() >= KEPT {
            kept.remove(0);
        }
        kept.push((id.into(), Instant::now(), places.clone()));
        places
    }

    /// What was found of this id is not good any more, or never was.
    pub fn forget(&self, id: &str) {
        lock(&self.kept).retain(|k| k.0 != id);
    }

    /// It broke. An address from long ago is asked for anew, and one from just now was no good.
    pub fn lose(&self, id: &str) {
        let is_new = |k: &(String, Instant, _)| k.0 == id && k.1.elapsed() < NEW;
        let is_new = lock(&self.kept).iter().any(is_new);
        match is_new {
            true => self.give_up(id),
            false => self.forget(id),
        }
    }

    /// This way does not lead to the song with this id for a while.
    pub fn give_up(&self, id: &str) {
        self.forget(id);
        lock(&self.kept).push((id.into(), Instant::now(), None));
    }

    pub fn get(&self, place: &Place) -> Get {
        let (part, place) = (self.part.clone(), place.clone());
        let (visitor, since) = (self.visitor.clone(), Instant::now());
        Arc::new(move |of, on| {
            let status = part(&place.url, of, on);
            match status {
                Some(206) if of.0 > 0 => visitor.is_good(&place.by),
                // One from long ago is good for nobody.
                Some(403) if since.elapsed() < NEW => visitor.is_refused(&place.by),
                _ => {}
            }
            status
        })
    }
}

fn asking(url: &str, id: &str, visitor: Option<&str>) -> Ask {
    let mut client = json!({
        "clientName": NAME, "clientVersion": VERSION, "deviceMake": "Apple",
        "deviceModel": "RealityDevice17,1", "userAgent": AGENT, "osName": "visionOS",
        "osVersion": "26.5.23O471", "hl": "en", "timeZone": "UTC", "utcOffsetMinutes": 0,
    });
    let mut headers = vec![
        ("Content-Type", "application/json".into()),
        ("User-Agent", AGENT.into()),
        ("X-YouTube-Client-Name", NUMBER.into()),
        ("X-YouTube-Client-Version", VERSION.into()),
    ];
    if let Some(visitor) = visitor {
        client["visitorData"] = visitor.into();
        headers.push(("X-Goog-Visitor-Id", visitor.into()));
    }
    let body = json!({
        "context": {"client": client}, "videoId": id, "contentCheckOk": true, "racyCheckOk": true,
        "playbackContext": {"contentPlaybackContext": {"html5Preference": "HTML5_PREF_WANTS"}},
    });
    Ask {
        once: false,
        url: url.into(),
        headers,
        body: Some(body.to_string().into_bytes()),
    }
}

/// What brings a song that is so many decibels over what YouTube plays all of them at down to that. One under it stays as it
/// is: made louder, its peaks would be cut off. More than any song is over it is a mistake.
fn evens(over: Option<f64>) -> f64 {
    let over = over.unwrap_or_default().clamp(0.0, 20.0);
    10f64.powf(-over / 20.0)
}

/// What Windows can play of all there is: the song as its musicians made it, and the largest film that has room.
fn places(answer: &Value, id: &str, most: usize, by: &str) -> Option<Places> {
    let about = &answer["videoDetails"];
    // Another one is sometimes sent instead of what is not to be had.
    let right = answer["playabilityStatus"]["status"] == "OK" && about["videoId"] == id;
    // One that still goes on has no end to be fetched.
    let live = about["isLive"] == true;
    let all = answer["streamingData"]["adaptiveFormats"].as_array()?;
    let is = |of: &Value, kind: &str, codec: &str| {
        let called = of["mimeType"].as_str().unwrap_or_default();
        called.starts_with(kind) && called.contains(codec)
    };
    let place = |of: &Value| {
        let url = of["url"].as_str()?;
        let (host, _) = url.strip_prefix("https://")?.split_once('/')?;
        let size = of["contentLength"].as_str()?.parse().ok()?;
        (host.ends_with(HOST) && size > 0).then(|| Place {
            url: url.into(),
            by: by.into(),
            size,
        })
    };
    let songs = all.iter().filter(|f| is(f, "audio/mp4", "mp4a"));
    let songs = songs.filter_map(|f| {
        let track = &f["audioTrack"];
        // Some are spoken or sung in other languages too, by a machine.
        let own = f["url"]
            .as_str()
            .is_some_and(|u| u.contains("acont%3Doriginal"));
        let worth = (
            own,
            track.is_null() || track["audioIsDefault"] == true,
            // Loud and quiet are as they were.
            f["isDrc"] != true,
            f["bitrate"].as_u64(),
        );
        Some((worth, (place(f)?, evens(f["loudnessDb"].as_f64()))))
    });
    let films = all.iter().filter(|f| is(f, "video/mp4", "avc1"));
    let films = films.filter_map(|f| {
        let high = f["height"].as_u64().filter(|h| *h <= HIGH)?;
        let place = place(f).filter(|p| p.size <= most)?;
        Some(((high, f["fps"].as_u64(), f["bitrate"].as_u64()), place))
    });
    let (song, evens) = songs.max_by_key(|s| s.0)?.1;
    let film = films.max_by_key(|f| f.0).map(|f| f.1);
    (right && !live).then_some(Places { song, film, evens })
}

#[cfg(test)]
pub mod tests {
    use super::*;

    const ID: &str = "aaaaaaaaaaa";

    /// One that leads nowhere.
    pub fn none() -> Arc<Quick> {
        Arc::new(Quick::by(
            Arc::new(|_| None),
            Arc::new(|_, _, _| None),
            None,
        ))
    }

    /// One that leads to a song of this size, whatever its id is, and twice as loud as others are.
    pub fn some(size: usize) -> Arc<Quick> {
        let ask: Fetch = Arc::new(move |a| {
            let body: Value = serde_json::from_slice(a.body.as_ref()?).ok()?;
            let loud = json!({"loudnessDb": 20.0 * 2f64.log10()});
            let mut song = answer(&[format("song", M4A, size, loud)]);
            song["videoDetails"]["videoId"] = body["videoId"].clone();
            song["responseContext"]["visitorData"] = "me".into();
            Some((200, song.to_string().into_bytes()))
        });
        let part: Part = Arc::new(|_, (from, to), on| {
            on(&vec![7; to - from]);
            Some(206)
        });
        Arc::new(Quick::by(ask, part, None))
    }

    fn format(name: &str, kind: &str, size: usize, more: Value) -> Value {
        let mut all = json!({
            "mimeType": kind, "contentLength": size.to_string(), "bitrate": size,
            "url": format!("https://rr1.googlevideo.com/{name}"),
        });
        for (key, value) in more.as_object().unwrap() {
            all[key] = value.clone();
        }
        all
    }

    fn answer(formats: &[Value]) -> Value {
        json!({
            "playabilityStatus": {"status": "OK"}, "videoDetails": {"videoId": ID},
            "streamingData": {"adaptiveFormats": formats},
        })
    }

    const M4A: &str = "audio/mp4; codecs=\"mp4a.40.2\"";
    const AVC: &str = "video/mp4; codecs=\"avc1.64001f\"";

    fn names(answer: &Value) -> Option<(String, Option<String>)> {
        let name = |p: Place| p.url.rsplit('/').next().unwrap().to_string();
        places(answer, ID, 1000, "me").map(|p| (name(p.song), p.film.map(name)))
    }

    #[test]
    fn the_best_that_can_be_played_is_taken() {
        let all = [
            format("opus", "audio/webm; codecs=\"opus\"", 900, json!({})),
            format("low", M4A, 50, json!({})),
            format("song", M4A, 130, json!({})),
            format("flat", M4A, 140, json!({"isDrc": true})),
            format(
                "dubbed",
                M4A,
                150,
                json!({"audioTrack": {"audioIsDefault": false}}),
            ),
            format("small", AVC, 300, json!({"height": 360})),
            format("film", AVC, 600, json!({"height": 480})),
            format("heavy", AVC, 1001, json!({"height": 720})),
            format("wide", AVC, 900, json!({"height": 1080})),
            format(
                "vp9",
                "video/mp4; codecs=\"vp9\"",
                800,
                json!({"height": 720}),
            ),
        ];
        let right = Some(("song".into(), Some("film".into())));
        assert_eq!(names(&answer(&all)), right);
        assert_eq!(names(&answer(&all[..4])), Some(("song".into(), None)));
        assert_eq!(names(&answer(&all[5..])), None, "a film without a sound");
        let own = "x?xtags=acont%3Doriginal";
        let own = format(
            own,
            M4A,
            100,
            json!({"audioTrack": {"audioIsDefault": false}}),
        );
        let dubbed = format(
            "d",
            M4A,
            150,
            json!({"audioTrack": {"audioIsDefault": true}}),
        );
        let first = names(&answer(&[dubbed, own])).unwrap().0;
        assert!(first.contains("original"));
    }

    #[test]
    fn a_song_that_is_louder_than_others_is_made_quieter() {
        let evens = |more: Value| {
            let quieter = format("low", M4A, 50, json!({"loudnessDb": 1.0}));
            let all = answer(&[quieter, format("song", M4A, 130, more)]);
            places(&all, ID, 1000, "me").unwrap().evens
        };
        assert!((evens(json!({"loudnessDb": 6.0206})) - 0.5).abs() < 1e-4);
        assert_eq!(evens(json!({"loudnessDb": -7.0})), 1.0, "never louder");
        assert_eq!(evens(json!({})), 1.0, "as it is where nobody knows");
        assert!(evens(json!({"loudnessDb": 900})) >= 0.09, "it is heard");
    }

    #[test]
    fn what_is_not_the_song_is_none() {
        let song = || answer(&[format("song", M4A, 130, json!({}))]);
        assert!(names(&song()).is_some());
        let mut other = song();
        other["videoDetails"]["videoId"] = "bbbbbbbbbbb".into();
        let mut live = song();
        live["videoDetails"]["isLive"] = true.into();
        let mut closed = song();
        closed["playabilityStatus"]["status"] = "LOGIN_REQUIRED".into();
        let away = |url: &str| answer(&[format("song", M4A, 130, json!({"url": url}))]);
        let elsewhere = [
            away("https://example.com/song"),
            away("https://example.com/.googlevideo.com/song"),
            away("http://rr1.googlevideo.com/song"),
        ];
        for none in [other, live, closed, json!({}), json!([])]
            .iter()
            .chain(&elsewhere)
        {
            assert_eq!(names(none), None, "{none}");
        }
    }

    #[test]
    fn it_is_asked_once_and_not_while_it_is_too_much() {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let own = asked.clone();
        let ask: Fetch = Arc::new(move |a| {
            if a.url == VISITOR {
                lock(&own).push("visitor".into());
                let given = br#"{"responseContext": {"visitorData": "me"}}"#;
                return Some((200, given.to_vec()));
            }
            assert!(a.headers.contains(&("X-Goog-Visitor-Id", "me".into())));
            let body: Value = serde_json::from_slice(a.body.as_ref()?).ok()?;
            let id = body["videoId"].as_str()?.to_string();
            lock(&own).push(id.clone());
            // Nobody is told who asks.
            assert!(a
                .headers
                .iter()
                .all(|h| h.0 != "Cookie" && h.0 != "Authorization"));
            match id.as_str() {
                ID => {
                    let song = answer(&[format("song", M4A, 130, json!({}))]);
                    Some((200, song.to_string().into_bytes()))
                }
                "closed" => {
                    let closed = json!({"playabilityStatus": {"status": "LOGIN_REQUIRED",
                        "reason": "Sign in to confirm you’re not a bot"}});
                    Some((200, closed.to_string().into_bytes()))
                }
                "away" => None,
                _ => Some((429, vec![])),
            }
        });
        let quick = Quick::by(ask, Arc::new(|_, _, _| None), None);
        let times = |id: &str| lock(&asked).iter().filter(|a| *a == id).count();
        assert!(quick.find(ID, 9).is_some() && quick.find(ID, 9).is_some());
        assert_eq!(times(ID), 1);
        quick.forget(ID);
        assert!(quick.find(ID, 9).is_some() && times(ID) == 2);
        quick.give_up("other");
        assert!(quick.find("other", 9).is_none() && times("other") == 0);
        assert_eq!(times("visitor"), 1);
        assert!(quick.find("closed", 9).is_none() && quick.find("closed", 9).is_none());
        assert_eq!(times("closed"), 1);
        assert!(quick.find("away", 9).is_none() && quick.find("away", 9).is_none());
        assert_eq!((times("away"), times("visitor")), (2, 2));
        assert!(quick.find("much", 9).is_none() && quick.find("more", 9).is_none());
        assert_eq!(times("more"), 0);
        // What is known needs no asking.
        assert!(quick.find(ID, 9).is_some());
    }

    #[test]
    fn a_visitor_who_is_given_whole_songs_stays() {
        let folder = crate::tests::Folder::new();
        let file = folder.0.join("visitor.txt");
        let given = Arc::new(Mutex::new(0));
        // The first is given beginnings only.
        let quick = |file: &PathBuf| {
            let given = given.clone();
            let ask: Fetch = Arc::new(move |a| {
                let own = if a.url == VISITOR {
                    *lock(&given) += 1;
                    json!({"responseContext": {"visitorData": format!("v{}", lock(&given))}})
                } else {
                    let by = a.headers.last().unwrap().1.clone();
                    answer(&[format(&by, M4A, 130, json!({}))])
                };
                Some((200, own.to_string().into_bytes()))
            });
            let part: Part = Arc::new(|url, of, _| match of.0 > 0 && url.ends_with("v1") {
                true => Some(403),
                false => Some(206),
            });
            Quick::by(ask, part, Some(file.clone()))
        };
        let one = quick(&file);
        let get = |quick: &Quick, of| {
            quick.forget(ID);
            quick.get(&quick.find(ID, 9).unwrap().song)(of, &mut |_| true)
        };
        assert_eq!(get(&one, (0, 9)), Some(206));
        assert!(!file.exists(), "a beginning says nothing yet");
        assert_eq!(get(&one, (9, 20)), Some(403));
        assert_eq!(get(&one, (9, 20)), Some(206));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "v2");
        // It is there the next time, and no other is asked for.
        let two = quick(&file);
        assert_eq!(get(&two, (9, 20)), Some(206));
        assert_eq!(*lock(&given), 2);
        // One that is refused later is gone.
        two.visitor.is_refused("v1");
        assert!(file.exists());
        two.visitor.is_refused("v2");
        assert!(!file.exists() && two.visitor().unwrap() == "v3");
        // What is no number is none.
        std::fs::write(&file, "a\r\nb: c").unwrap();
        assert_eq!(quick(&file).visitor().unwrap(), "v4");
    }
}
