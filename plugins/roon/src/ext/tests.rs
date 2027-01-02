use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};

use super::kit::Backend;
use super::{
    Ext, Fail, Found, Heard, Kind, List, Listed, Meta, Resolved, Sound, Tools, Voice, Why, OUTPUT,
};
use crate::kept::{Kept, Source};
use crate::keys::Keys;
use crate::link::{Desk, Input, News, Order, Way};
use crate::lock;
use crate::sood::Server;
use crate::tube::deck::Track;
use crate::zones::State;

struct FakeBackend {
    tracks: Vec<Track>,
    lists: Vec<List>,
    resolved: Option<Resolved>,
    fail: Option<Fail>,
}

impl FakeBackend {
    fn good() -> FakeBackend {
        FakeBackend {
            tracks: vec![
                Track {
                    id: "t1".into(),
                    title: "Morning Rain".into(),
                    artist: "Local Band".into(),
                    album: "First Album".into(),
                    length: Some(210.0),
                    image: Some("https://example.com/1.jpg".into()),
                    ..Track::default()
                },
                Track {
                    id: "t2".into(),
                    title: "Evening Light".into(),
                    artist: "Local Band".into(),
                    album: "First Album".into(),
                    length: Some(180.0),
                    image: None,
                    ..Track::default()
                },
            ],
            lists: vec![List {
                kind: Kind::Album,
                id: "al1".into(),
                title: "First Album".into(),
                subtitle: "Local Band".into(),
                image: None,
            }],
            resolved: Some(Resolved::Track(Track {
                id: "t9".into(),
                title: "Direct Track".into(),
                artist: "Self Hosted".into(),
                album: "Singles".into(),
                length: Some(120.0),
                image: None,
                ..Track::default()
            })),
            fail: None,
        }
    }
}

impl Backend for FakeBackend {
    fn source_name(&self) -> String {
        "Local Library".into()
    }

    fn search(&self, _query: &str, kind: Option<Kind>, _limit: usize) -> Result<Found, Fail> {
        if let Some(fail) = &self.fail {
            return Err(fail.clone());
        }
        Ok(match kind {
            Some(Kind::Track) => Found {
                tracks: self.tracks.clone(),
                ..Found::default()
            },
            Some(Kind::Album) => Found {
                albums: self.lists.clone(),
                ..Found::default()
            },
            _ => Found {
                tracks: self.tracks.clone(),
                albums: self.lists.clone(),
                ..Found::default()
            },
        })
    }

    fn resolve(&self, _query: &str) -> Result<Option<Resolved>, Fail> {
        if let Some(fail) = &self.fail {
            return Err(fail.clone());
        }
        Ok(self.resolved.clone())
    }

    fn list(&self, _kind: Kind, _id: &str) -> Result<Listed, Fail> {
        if let Some(fail) = &self.fail {
            return Err(fail.clone());
        }
        Ok(Listed {
            title: "First Album".into(),
            subtitle: "Local Band".into(),
            image: None,
            tracks: self.tracks.clone(),
        })
    }

    fn meta(&self, _kind: Kind, _id: &str) -> Result<Meta, Fail> {
        Ok(Meta {
            title: "First Album".into(),
            subtitle: "Local Band".into(),
            image: None,
        })
    }

    fn track(&self, _id: &str) -> Result<Track, Fail> {
        self.tracks
            .first()
            .cloned()
            .ok_or_else(|| Fail::plain(Why::Gone))
    }

    fn bytes(&self, _id: &str) -> Result<Vec<u8>, Fail> {
        Ok(vec![1, 2, 3])
    }

    fn picture(&self, _url: &str) -> Option<Vec<u8>> {
        Some(vec![9, 8, 7])
    }
}

#[derive(Default)]
struct VoiceLog {
    started: Vec<(u64, String, f64)>,
    paused: Vec<bool>,
    sought: Vec<f64>,
    volume: Vec<(f64, bool)>,
}

struct FakeVoice {
    log: Arc<Mutex<VoiceLog>>,
}

impl Voice for FakeVoice {
    fn start(&mut self, run: u64, track: &Track, from: f64) {
        lock(&self.log).started.push((run, track.id.clone(), from));
    }

    fn pause(&mut self, on: bool) {
        lock(&self.log).paused.push(on);
    }

    fn seek(&mut self, to: f64) {
        lock(&self.log).sought.push(to);
    }

    fn volume(&mut self, part: f64, muted: bool) {
        lock(&self.log).volume.push((part, muted));
    }
}

struct TestWay(Sender<News>);

impl Way for TestWay {
    fn tell(&mut self, news: News) {
        let _ = self.0.send(news);
    }

    fn save(&mut self, _kept: &Kept) -> bool {
        true
    }

    fn keys(&mut self, _keys: &Keys) -> Vec<crate::keys::Press> {
        Vec::new()
    }

    fn find(&mut self, _wanted: Option<&str>) -> Vec<Server> {
        Vec::new()
    }
}

fn call(tx: &Sender<Input>, method: &'static str, body: Value) -> Value {
    let (answer, rx) = channel();
    tx.send(Input::Call {
        method,
        body,
        answer,
        opening: None,
    })
    .unwrap();
    rx.recv_timeout(Duration::from_secs(5)).unwrap()
}

fn recv_zone(
    rx: &Receiver<News>,
    predicate: impl Fn(&crate::zones::Zone) -> bool,
) -> crate::zones::Zone {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while std::time::Instant::now() < deadline {
        if let Ok(News::Zones(zones)) = rx.recv_timeout(Duration::from_millis(200)) {
            if let Some(zone) = zones.all.into_iter().find(&predicate) {
                return zone;
            }
        }
    }
    panic!("expected zone update");
}

#[test]
fn searches_resolves_and_plays_tracks_from_external_backend() {
    let (news_tx, news_rx) = channel();
    let (tx, rx) = channel();
    let log = Arc::new(Mutex::new(VoiceLog::default()));
    let voice_log = log.clone();
    let backend = Arc::new(FakeBackend::good());
    let tools = Tools::made(backend, move |_, _| {
        Box::new(FakeVoice {
            log: voice_log.clone(),
        })
    });
    let kept = Kept {
        source: Source::External,
        ..Kept::default()
    };
    let desk = Desk::new(TestWay(news_tx), kept);
    let back = tx.clone();
    let handle = std::thread::spawn(move || Ext::new(desk, tools, back, rx).work());

    let initial = recv_zone(&news_rx, |z| z.id == OUTPUT);
    assert_eq!(initial.state, State::Stopped);

    // Search via direct URI uses resolve()
    let direct = call(
        &tx,
        "browse",
        json!({"multi_session_key": "s1", "input": "https://music.example.com/track/t9"}),
    );
    assert_eq!(direct["action"], "list");
    let loaded = call(
        &tx,
        "load",
        json!({"multi_session_key": "s1", "level": 0, "offset": 0, "count": 10}),
    );
    assert_eq!(loaded["items"][0]["title"], "Direct Track");

    // Enter track actions and play it
    let key = loaded["items"][0]["item_key"].as_str().unwrap().to_string();
    let _ = call(
        &tx,
        "browse",
        json!({"multi_session_key": "s1", "item_key": key}),
    );
    let actions = call(
        &tx,
        "load",
        json!({"multi_session_key": "s1", "level": 1, "offset": 0, "count": 10}),
    );
    let play_key = actions["items"][0]["item_key"]
        .as_str()
        .unwrap()
        .to_string();
    let _ = call(
        &tx,
        "browse",
        json!({"multi_session_key": "s1", "item_key": play_key}),
    );

    let loading = recv_zone(&news_rx, |z| z.state == State::Loading);
    assert_eq!(
        loading
            .playing
            .as_ref()
            .and_then(|p| p.lines.line1.as_deref()),
        Some("Direct Track")
    );
    assert_eq!(lock(&log).started.len(), 1);
    assert_eq!(lock(&log).started[0].1, "t9");

    // Report playing, pause, seek, and stop cleanly
    let run = lock(&log).started[0].0;
    tx.send(Input::Ext(Heard::Sound(
        run,
        Sound::At {
            at: 12.0,
            of: Some(120.0),
            plays: true,
        },
    )))
    .unwrap();
    let playing = recv_zone(&news_rx, |z| z.state == State::Playing);
    assert!(playing.pause);

    tx.send(Input::Order(Order::Control {
        zone: OUTPUT.into(),
        what: "pause",
    }))
    .unwrap();
    let paused = recv_zone(&news_rx, |z| z.state == State::Paused);
    assert!(paused.play);

    tx.send(Input::Order(Order::Stop)).unwrap();
    assert!(handle.join().unwrap().is_none());
}
