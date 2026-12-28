//! The thread against a site and a voice that are made up here.

use super::*;
use crate::kept::{Kept, Source};
use crate::keys::{Keys, Press};
use crate::sood::Server;
use crate::tests::Folder;
use api::tests::line;
use serde_json::json;
use std::thread::JoinHandle;

const SOON: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, PartialEq)]
enum Told {
    Start(u64, String, f64),
    Ahead(Option<String>),
    Pause(bool),
    Seek(f64),
    Volume(f64, bool),
    Skip,
    Gone,
    SignIn,
    /// Opened in the person's browser.
    Page(String),
    Forget,
    /// The voice that comes is for the TV of this name.
    Tv(String),
}

/// Says what it was told, and that it is the web's.
struct Fake(bool, Sender<(bool, Told)>);

impl Fake {
    fn say(&self, told: Told) {
        let _ = self.1.send((self.0, told));
    }
}

impl Voice for Fake {
    fn start(&mut self, run: u64, track: &Track, from: f64) {
        self.say(Told::Start(run, track.id.clone(), from));
    }

    fn ahead(&mut self, track: Option<&Track>) {
        self.say(Told::Ahead(track.map(|t| t.id.clone())));
    }

    fn pause(&mut self, on: bool) {
        self.say(Told::Pause(on));
    }

    fn seek(&mut self, to: f64) {
        self.say(Told::Seek(to));
    }

    fn volume(&mut self, part: f64, muted: bool) {
        self.say(Told::Volume(part, muted));
    }

    fn skip(&mut self) {
        self.say(Told::Skip);
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        self.say(Told::Gone);
    }
}

struct Out(Sender<News>, Arc<Mutex<Vec<Kept>>>);

impl Way for Out {
    fn tell(&mut self, news: News) {
        let _ = self.0.send(news);
    }

    fn save(&mut self, kept: &Kept) -> bool {
        lock(&self.1).push(kept.clone());
        true
    }

    fn keys(&mut self, _: &Keys) -> Vec<Press> {
        vec![]
    }

    fn find(&mut self, _: Option<&str>) -> Vec<Server> {
        panic!("no server is looked for")
    }
}

struct Run {
    orders: Sender<Input>,
    news: Receiver<News>,
    voice: Receiver<(bool, Told)>,
    saved: Arc<Mutex<Vec<Kept>>>,
    file: PathBuf,
    /// The number of the song it was given last.
    run: u64,
    work: Option<JoinHandle<bool>>,
    _folder: Folder,
}

/// One without its thread, to be told what comes late.
fn made(folder: &Folder) -> Tube<Out> {
    let silent = || -> Make { Box::new(|_| Box::new(Fake(false, channel().0))) };
    let tools = Tools {
        fetch: Arc::new(films),
        native: silent(),
        web: silent(),
        tv: Box::new(|_, _| Box::new(Fake(false, channel().0))),
        link: Arc::new(linked),
        tvs: folder.0.join("tvs.bin"),
        sign_in: Box::new(|_, _| ()),
        google: None,
        browse: Box::new(|_| false),
        forget: Box::new(|| true),
        patience: (NATIVE, WEB),
        file: folder.0.join("account.bin"),
    };
    let (orders, inputs) = channel();
    let desk = Desk::new(Out(channel().0, Arc::default()), Kept::default());
    Tube::new(desk, tools, orders, inputs)
}

/// There are two TVs with such codes, and nobody there with the others.
fn linked(code: &str) -> Result<Screen, Unlinked> {
    match code {
        "1" | "2" | "3" => Ok(Screen {
            id: code.parse().unwrap(),
            // The third is the first once more.
            key: if code == "2" { "two" } else { "one" }.into(),
            name: "小米 电视".into(),
        }),
        _ => Err(Unlinked::Code),
    }
}

fn track(id: &str) -> Track {
    Track {
        id: id.repeat(11),
        title: id.into(),
        artist: "林夜".into(),
        length: Some(100.0),
        ..Track::default()
    }
}

/// There is a film to 「f」 only.
fn films(ask: &api::Ask) -> Option<(u32, Vec<u8>)> {
    if !ask.url.starts_with("https://www.youtube.com/") {
        return site(ask);
    }
    let badge = "BADGE_STYLE_TYPE_VERIFIED_ARTIST";
    let film = api::tests::video("m", "f Official MV", "林夜", badge, "1:50");
    Some((200, json!([film]).to_string().into_bytes()))
}

/// Two songs are like any other.
fn site(ask: &api::Ask) -> Option<(u32, Vec<u8>)> {
    if ask.url.starts_with("https://i.ytimg.com/") {
        return Some((200, b"a cover".to_vec()));
    }
    let song = |id: &str| line(&id.repeat(11), id, &[("林夜", "")], "3:00");
    let answer = json!([song("y"), song("z")]);
    Some((200, answer.to_string().into_bytes()))
}

impl Run {
    fn new(kept: Kept) -> Run {
        Run::at_site(kept, Arc::new(site))
    }

    fn at_site(kept: Kept, fetch: Fetch) -> Run {
        Run::patient(kept, fetch, (NATIVE, WEB))
    }

    fn patient(kept: Kept, fetch: Fetch, patience: (Duration, Duration)) -> Run {
        Run::asking(kept, fetch, patience, None)
    }

    /// One that has somebody to ask Google as.
    fn asking(
        mut kept: Kept,
        fetch: Fetch,
        patience: (Duration, Duration),
        google: Option<google::App>,
    ) -> Run {
        // Most of these are not about films. The others ask for them.
        kept.tube.film = false;
        let folder = Folder::new();
        let file = folder.0.join("account.bin");
        let ((orders, inputs), (tell, news), (say, voice)) = (channel(), channel(), channel());
        let saved: Arc<Mutex<Vec<Kept>>> = Arc::default();
        let make = |web: bool| -> Make {
            let say = say.clone();
            Box::new(move |_| Box::new(Fake(web, say.clone())))
        };
        let (signs, forgets, tvs) = (say.clone(), say.clone(), say.clone());
        let pages = say.clone();
        // With this in the folder the browser cannot forget.
        let stuck = folder.0.join("stuck");
        let tools = Tools {
            fetch,
            native: make(false),
            web: make(true),
            tv: Box::new(move |screen, _| {
                let _ = tvs.send((false, Told::Tv(screen.name.clone())));
                Box::new(Fake(false, tvs.clone()))
            }),
            link: Arc::new(linked),
            tvs: folder.0.join("tvs.bin"),
            sign_in: Box::new(move |_, _| drop(signs.send((true, Told::SignIn)))),
            google,
            browse: Box::new(move |page| pages.send((true, Told::Page(page.into()))).is_ok()),
            forget: Box::new(move || {
                let _ = forgets.send((true, Told::Forget));
                !stuck.exists()
            }),
            patience,
            file: file.clone(),
        };
        let desk = Desk::new(Out(tell, saved.clone()), kept);
        let tube = Tube::new(desk, tools, orders.clone(), inputs);
        let work = Some(std::thread::spawn(move || tube.work().is_some()));
        Run {
            orders,
            news,
            voice,
            saved,
            file,
            run: 0,
            work,
            _folder: folder,
        }
    }

    /// Without music like it, which most of these are not about.
    fn plain() -> Run {
        let mut kept = Kept::default();
        kept.tube.radio = false;
        Run::new(kept)
    }

    fn order(&self, order: Order) {
        self.orders.send(Input::Order(order)).unwrap();
    }

    fn control(&self, what: &'static str) {
        let zone = OUTPUT.into();
        self.order(Order::Control { zone, what });
    }

    fn does(&self, act: Act, ids: &[&str]) {
        let tracks = ids.iter().map(|i| track(i)).collect();
        self.hears(Heard::Do(act, Arc::new(tracks)));
    }

    fn hears(&self, heard: Heard) {
        self.orders.send(Input::Tube(heard)).unwrap();
    }

    fn sound(&self, sound: Sound) {
        self.hears(Heard::Sound(self.run, sound));
    }

    fn at(&self, at: f64, plays: bool) {
        let of = Some(100.0);
        self.sound(Sound::At { at, of, plays });
    }

    /// The next song that is given to a voice: the web's or not, which, and from where.
    fn started(&mut self) -> (bool, String, f64) {
        loop {
            let (web, told) = self.voice.recv_timeout(SOON).unwrap();
            if let Told::Start(run, id, from) = told {
                assert!(run > self.run);
                self.run = run;
                return (web, id[..1].into(), from);
            }
        }
    }

    fn told(&self, what: Told) {
        while self.voice.recv_timeout(SOON).unwrap().1 != what {}
    }

    fn news<T>(&self, is: impl Fn(News) -> Option<T>) -> T {
        loop {
            if let Some(is) = is(self.news.recv_timeout(SOON).unwrap()) {
                return is;
            }
        }
    }

    fn zone(&self, is: impl Fn(&Zone) -> bool) -> Zone {
        self.news(|news| match news {
            News::Zones(mut zones) => Some(zones.all.remove(0)).filter(&is),
            _ => None,
        })
    }

    fn stands(&self, is: impl Fn(&Standing) -> bool) -> Standing {
        self.news(|news| match news {
            News::Tube(standing) => Some(standing).filter(&is),
            _ => None,
        })
    }

    fn end(&mut self) {
        self.order(Order::Stop);
        assert!(!self.work.take().unwrap().join().unwrap());
    }
}

#[test]
fn songs_are_played_one_after_the_other() {
    let mut run = Run::plain();
    let empty = run.zone(|_| true);
    assert_eq!((empty.playing, empty.state), (None, State::Stopped));
    assert!(!empty.play && !empty.next && !empty.previous);
    run.order(Order::Queue {
        zone: OUTPUT.into(),
        ask: 4,
    });
    run.does(Act::Now, &["a", "b", "c"]);
    assert_eq!(run.started(), (false, "a".into(), 0.0));
    run.told(Told::Ahead(Some("b".repeat(11))));
    let loads = run.zone(|z| z.playing.is_some());
    assert_eq!((loads.state, loads.queue), (State::Loading, Some(3)));
    let queue = run.news(|n| match n {
        News::Queue { ask: 4, items } => items.filter(|i| i.len() == 3),
        _ => None,
    });
    assert!(queue[0].first && !queue[1].first);
    run.at(10.7, true);
    let plays = run.zone(|z| z.state == State::Playing);
    assert_eq!(plays.playing.unwrap().position, Some(10.0));
    assert_eq!(plays.left, Some(290.0));
    run.sound(Sound::Over);
    assert_eq!(run.started().1, "b");
    // What the song before still says is not for this one.
    run.hears(Heard::Sound(run.run - 1, Sound::Over));
    run.order(Order::PlayFrom {
        zone: OUTPUT.into(),
        item: queue[2].id,
    });
    assert_eq!(run.started().1, "c");
    run.control("previous");
    assert_eq!(run.started().1, "b");
    // Some seconds in it is this one again.
    run.at(20.0, true);
    run.control("previous");
    run.told(Told::Seek(0.0));
    run.control("next");
    assert_eq!(run.started().1, "c");
    run.sound(Sound::Over);
    let over = run.zone(|z| z.state == State::Stopped);
    assert!(over.play && !over.next);
    run.control("play");
    assert_eq!(run.started(), (false, "c".into(), 0.0));
    run.end();
    run.told(Told::Gone);
}

#[test]
fn it_rests_and_goes_on_and_obeys_before_it_is_heard() {
    let mut run = Run::plain();
    run.does(Act::Now, &["a"]);
    run.started();
    run.at(1.0, true);
    run.zone(|z| z.state == State::Playing);
    run.control("playpause");
    run.told(Told::Pause(true));
    assert!(run.zone(|z| z.state == State::Paused).play);
    // This was on its way.
    run.at(2.0, true);
    run.order(Order::Seek {
        zone: OUTPUT.into(),
        to: 50,
    });
    run.told(Told::Seek(50.0));
    let sought = run.zone(|z| z.playing.as_ref().unwrap().position != Some(1.0));
    assert_eq!(sought.state, State::Paused);
    assert_eq!(sought.playing.unwrap().position, Some(50.0));
    run.at(2.5, false);
    run.at(50.0, false);
    run.control("play");
    run.told(Told::Pause(false));
    let goes_on = run.zone(|_| true);
    assert_eq!(goes_on.playing.unwrap().position, Some(50.0));
    // Orders for a server that was left do nothing.
    run.order(Order::Control {
        zone: "z1".into(),
        what: "next",
    });
    run.end();
}

#[test]
fn songs_that_cannot_be_played_are_passed_over_and_all_else_is_told() {
    let mut run = Run::plain();
    run.does(Act::Now, &["a", "b"]);
    run.started();
    run.sound(Sound::Wrong(Why::Gone));
    let said = run.news(|n| match n {
        News::Said { text, wrong: true } => Some(text),
        _ => None,
    });
    assert_eq!(said, "已跳过「a」：这首歌现在不能播放");
    assert_eq!(run.started().1, "b");
    // It is the last.
    run.sound(Sound::Wrong(Why::Gone));
    let standing = run.stands(|s| s.trouble.is_some());
    assert_eq!(standing.trouble, Some(Why::Gone));
    run.does(Act::Now, &["c", "d"]);
    run.started();
    run.at(30.0, true);
    run.sound(Sound::Wrong(Why::NoProgram));
    run.told(Told::Gone);
    let standing = run.stands(|s| s.trouble.is_some());
    assert_eq!(standing.trouble, Some(Why::NoProgram));
    run.order(Order::Retry);
    assert_eq!(run.started(), (false, "c".into(), 30.0));
    assert_eq!(run.stands(|_| true).trouble, None);
    // The person goes to the other way.
    run.sound(Sound::Wrong(Why::Refused));
    run.order(Order::Compat(true));
    assert_eq!(run.started(), (true, "c".into(), 30.0));
    assert!(lock(&run.saved).last().unwrap().tube.compat);
    run.sound(Sound::Ad { skips: false });
    assert!(!run.stands(|s| s.ad).skips);
    run.sound(Sound::Ad { skips: true });
    assert!(run.stands(|s| s.skips).compat);
    run.order(Order::Skip);
    run.told(Told::Skip);
    run.at(30.0, true);
    assert_eq!(run.stands(|s| !s.ad).trouble, None);
    run.end();
}

#[test]
fn a_paused_song_waits_for_the_person_when_the_way_is_another() {
    let mut run = Run::plain();
    run.does(Act::Now, &["a"]);
    run.started();
    run.at(12.0, true);
    run.control("pause");
    run.told(Told::Pause(true));
    run.order(Order::Compat(true));
    run.told(Told::Gone);
    run.stands(|s| s.compat);
    assert!(run.voice.try_recv().is_err());
    run.control("play");
    assert_eq!(run.started(), (true, "a".into(), 12.0));
    run.end();
}

#[test]
fn music_like_it_goes_on_after_the_last() {
    let mut run = Run::new(Kept::default());
    run.does(Act::Now, &["a"]);
    run.started();
    run.zone(|z| z.queue == Some(3));
    run.sound(Sound::Over);
    assert_eq!(run.started().1, "y");
    let off = Order::Setting {
        zone: OUTPUT.into(),
        name: "auto_radio",
        to: false.into(),
    };
    run.order(off);
    run.zone(|z| !z.settings.unwrap().radio);
    run.sound(Sound::Over);
    assert_eq!(run.started().1, "z");
    run.sound(Sound::Over);
    run.zone(|z| z.state == State::Stopped);
    run.end();
}

#[test]
fn a_site_that_wants_a_rest_is_told_once_and_the_account_stays() {
    let mut run = Run::at_site(Kept::default(), Arc::new(|_| Some((429, vec![]))));
    let account = Account::Cookies(vec![("SAPISID".into(), "x".into())]);
    run.hears(Heard::Account(Some(account)));
    run.stands(|s| s.signed);
    run.does(Act::Now, &["a"]);
    run.started();
    let busy = |n| match n {
        News::Said { text, .. } if text.contains("过几分钟") => Some(()),
        _ => None,
    };
    run.news(busy);
    run.at(1.0, true);
    run.zone(|z| z.state == State::Playing);
    // Nothing like it is had, so it ends and does not wait for ever.
    run.sound(Sound::Over);
    run.zone(|z| z.state == State::Stopped && z.play);
    run.end();
    assert!(run.news.try_iter().all(|n| busy(n).is_none()));
    assert!(run.file.exists());
}

#[test]
fn music_like_it_that_is_late_is_not_played_once_it_is_not_wanted() {
    let (go, gone) = channel::<()>();
    let gone = Mutex::new(gone);
    let slow = move |ask: &api::Ask| {
        let _ = lock(&gone).recv();
        site(ask)
    };
    let mut run = Run::at_site(Kept::default(), Arc::new(slow));
    run.does(Act::Now, &["a"]);
    run.started();
    run.at(1.0, true);
    run.zone(|z| z.state == State::Playing);
    run.sound(Sound::Over);
    run.zone(|z| z.state == State::Loading);
    run.order(Order::Setting {
        zone: OUTPUT.into(),
        name: "auto_radio",
        to: false.into(),
    });
    run.zone(|z| z.state == State::Stopped);
    drop(go);
    std::thread::sleep(Duration::from_millis(200));
    run.control("play");
    let zone = run.zone(|z| z.state == State::Loading);
    assert_eq!((run.started().1.as_str(), zone.queue), ("a", Some(1)));
    run.end();
}

#[test]
fn a_voice_that_falls_silent_while_it_plays_is_told() {
    let mut kept = Kept::default();
    kept.tube.radio = false;
    let short = Duration::from_millis(500);
    let mut run = Run::patient(kept, Arc::new(site), (SOON, short));
    run.does(Act::Now, &["a"]);
    run.started();
    run.at(7.0, true);
    let standing = run.stands(|s| s.trouble.is_some());
    assert_eq!(standing.trouble, Some(Why::Silent));
    run.order(Order::Retry);
    assert_eq!(run.started(), (false, "a".into(), 7.0));
    // Who paused it may stay away for long.
    run.at(7.0, true);
    run.control("pause");
    run.zone(|z| z.state == State::Paused);
    std::thread::sleep(short * 3);
    run.control("play");
    run.told(Told::Pause(false));
    run.end();
}

#[test]
fn the_volume_is_remembered_once_it_rests() {
    let mut run = Run::plain();
    for to in [30.0, 20.0] {
        let output = OUTPUT.into();
        run.order(Order::Volume { output, to, ask: 3 });
        run.news(|n| (n == News::Volume { ask: 3, done: true }).then_some(()));
    }
    let on = true;
    run.order(Order::Mute {
        output: OUTPUT.into(),
        on,
    });
    let zone = run.zone(|z| z.muted() == Some(true));
    let volume = zone.outputs[0].volume.clone().unwrap();
    assert_eq!(
        (volume.part(), volume.shown()),
        (Some(0.2), Some("20".into()))
    );
    assert!(lock(&run.saved).is_empty());
    run.does(Act::Now, &["a"]);
    run.told(Told::Volume(0.2, true));
    run.end();
    let saved = lock(&run.saved);
    assert_eq!(saved.len(), 1);
    assert_eq!((saved[0].tube.volume, saved[0].tube.muted), (20.0, true));
}

#[test]
fn an_account_is_kept_sealed_until_the_person_leaves() {
    let mut run = Run::plain();
    run.order(Order::SignIn(None));
    run.order(Order::SignIn(None));
    run.told(Told::SignIn);
    run.stands(|s| s.signing);
    let secret = "a secret of the person";
    let account = Account::Cookies(vec![("SAPISID".into(), secret.into())]);
    run.hears(Heard::Account(Some(account.clone())));
    let standing = run.stands(|s| !s.signing);
    assert!(standing.signed);
    let bytes = std::fs::read(&run.file).unwrap();
    assert!(!bytes.windows(8).any(|w| w == &secret.as_bytes()[..8]));
    assert!(read(&run.file).unwrap() == account);
    // Closed without it, all is as it was.
    run.order(Order::SignIn(None));
    run.told(Told::SignIn);
    run.hears(Heard::Account(None));
    assert!(run.stands(|s| !s.signing).signed);
    // Nobody is told to be signed out who may not be.
    let stuck = run.file.with_file_name("stuck");
    std::fs::write(&stuck, "").unwrap();
    run.order(Order::SignOut);
    run.told(Told::Forget);
    run.news(|n| matches!(n, News::Said { wrong: true, .. }).then_some(()));
    assert!(run.stands(|_| true).signed && run.file.exists());
    std::fs::remove_file(&stuck).unwrap();
    run.order(Order::SignOut);
    run.told(Told::Forget);
    assert!(!run.stands(|s| !s.signed).signing);
    assert!(!run.file.exists());
    run.end();
    // Nowhere else is there anything of it.
    let saved = lock(&run.saved).clone();
    assert!(!saved.iter().any(|k| format!("{k:?}").contains(secret)));
}

const APP: &str = "a-program";
const LIST: &str = "PLown";

/// Google, and YouTube for programs. What it was asked is kept.
fn google_site(asked: Arc<Mutex<Vec<String>>>) -> Fetch {
    Arc::new(move |ask| {
        let body = String::from_utf8(ask.body.clone().unwrap_or_default()).unwrap();
        lock(&asked).push(format!("{} {body}", ask.url));
        let answer = |status, of: Value| Some((status, of.to_string().into_bytes()));
        if ask.url.starts_with("https://oauth2.googleapis.com/token") {
            assert!(body.contains(&format!("client_id={APP}")));
            if body.contains("code=wrong") {
                return answer(400, json!({"error": "invalid_grant"}));
            }
            return answer(
                200,
                json!({
                    "access_token": "opens", "expires_in": 3599, "refresh_token": "1//lasts",
                    "scope": "https://www.googleapis.com/auth/youtube.readonly",
                }),
            );
        }
        if ask.url.starts_with("https://oauth2.googleapis.com/revoke") {
            return answer(200, json!({}));
        }
        let Some(what) = ask
            .url
            .strip_prefix("https://www.googleapis.com/youtube/v3/")
        else {
            // The site itself is not told who asks.
            assert!(ask
                .headers
                .iter()
                .all(|h| h.0 != "Authorization" && h.0 != "Cookie"));
            return site(ask);
        };
        assert!(ask
            .headers
            .contains(&("Authorization", "Bearer opens".into())));
        let picture =
            json!({"medium": {"url": "https://i.ytimg.com/vi/aaaaaaaaaaa/mqdefault.jpg"}});
        let of = |title: &str| json!({"title": title, "thumbnails": picture});
        let song = |id: &str, title: &str, by: Option<&str>| {
            json!({"snippet": {
                "title": title, "resourceId": {"videoId": id.repeat(11)}, "videoOwnerChannelTitle": by,
            }})
        };
        let (name, about) = what.split_once('?').unwrap();
        match name {
            "channels" => answer(
                200,
                json!({"items": [{
                    "snippet": of("林夜"), "contentDetails": {"relatedPlaylists": {"likes": "LL"}},
                }]}),
            ),
            "playlists" => answer(
                200,
                json!({"items": [{
                    "id": LIST, "snippet": of("夜里听"), "contentDetails": {"itemCount": 3},
                }]}),
            ),
            _ if about.contains("pageToken=more") => answer(
                200,
                json!({"items": [
                    song("c", "Deleted video", None), song("d", "一段录像", Some("林夜")),
                ]}),
            ),
            _ => answer(
                200,
                json!({
                    "items": [song("a", "月光码头", Some("林夜 - Topic"))], "nextPageToken": "more",
                }),
            ),
        }
    })
}

fn at_google() -> (Run, Arc<Mutex<Vec<String>>>) {
    let asked: Arc<Mutex<Vec<String>>> = Arc::default();
    let app = google::App {
        id: APP.into(),
        secret: None,
    };
    let mut kept = Kept::default();
    kept.tube.radio = false;
    let fetch = google_site(asked.clone());
    (Run::asking(kept, fetch, (NATIVE, WEB), Some(app)), asked)
}

/// The person's browser at an address of this computer.
fn visit(url: &str) -> String {
    use std::io::{Read, Write};
    let (place, path) = url
        .strip_prefix("http://")
        .unwrap()
        .split_once('/')
        .unwrap();
    let mut stream = std::net::TcpStream::connect(place).unwrap();
    write!(stream, "GET /{path} HTTP/1.1\r\nHost: {place}\r\n\r\n").unwrap();
    let mut page = String::new();
    stream.read_to_string(&mut page).unwrap();
    page
}

/// Where Google sends the browser from this page.
fn back(page: &str, with: &str) -> String {
    let part = |name: &str| {
        let mut all = page.split_once('?').unwrap().1.split('&');
        all.find_map(|p| p.strip_prefix(name)?.strip_prefix('='))
            .unwrap()
    };
    let place = part("redirect_uri").replace("%3A", ":").replace("%2F", "/");
    format!("{place}/?state={}&{with}", part("state"))
}

impl Run {
    fn page(&mut self) -> String {
        loop {
            if let (_, Told::Page(page)) = self.voice.recv_timeout(SOON).unwrap() {
                return page;
            }
        }
    }
}

#[test]
fn a_person_signs_in_with_their_own_browser() {
    let (mut run, asked) = at_google();
    assert!(run.stands(|_| true).browser);
    run.order(Order::SignIn(None));
    let page = run.page();
    assert!(page.starts_with("https://accounts.google.com/o/oauth2/v2/auth?"));
    for part in [
        "code_challenge_method=S256",
        "youtube.readonly",
        "client_id=a-program",
    ] {
        assert!(page.contains(part), "{page}");
    }
    run.stands(|s| s.signing);
    // The page they closed is the same one again.
    run.order(Order::SignIn(None));
    assert_eq!(run.page(), page);
    // Others on this computer, and what a browser asks by itself, change nothing.
    let good = back(&page, "code=4%2Fgood");
    assert!(visit(&good.replace("state=", "state=x")).contains("没有登录"));
    assert!(visit(&good.replace("/?", "/favicon.ico?")).contains("404"));
    assert!(visit(&good).contains("已登录"));
    assert!(
        run.stands(|s| s.signed && s.who.is_some())
            .who
            .unwrap()
            .name
            == "林夜"
    );
    assert!(lock(&asked)
        .iter()
        .any(|a| a.contains("code=4%2Fgood") && a.contains("code_verifier=")));
    let account = read(&run.file).unwrap();
    let bytes = std::fs::read(&run.file).unwrap();
    assert!(!bytes.windows(8).any(|w| w == b"1//lasts"));
    run.order(Order::SignOut);
    run.stands(|s| !s.signed);
    assert!(!run.file.exists());
    let end = Instant::now() + SOON;
    while !lock(&asked)
        .iter()
        .any(|a| a.contains("/revoke token=1%2F%2Flasts"))
    {
        assert!(Instant::now() < end);
        std::thread::sleep(Duration::from_millis(10));
    }
    run.end();
    // Their lists, with what is in them.
    let client = Client::new(google_site(asked), Some(account));
    let lists = client.library(&|| true).unwrap();
    let list = |f: &api::Found| match f {
        api::Found::List(l) => (l.id.clone(), l.title.clone()),
        api::Found::Track(_) => panic!(),
    };
    let named: Vec<_> = lists.iter().map(list).collect();
    assert_eq!(named[0], ("own:LL".into(), "赞过的视频".into()));
    assert_eq!(named[1], (format!("own:{LIST}"), "夜里听".into()));
    let (title, songs) = client.list(&named[1].0).unwrap();
    let songs = api::tracks(songs);
    assert_eq!((title.as_str(), songs.len()), ("夜里听", 2));
    assert_eq!((songs[0].artist.as_str(), songs[0].film), ("林夜", false));
    assert_eq!((songs[1].title.as_str(), songs[1].film), ("一段录像", true));
}

#[test]
fn who_has_no_channel_has_no_lists_and_no_name() {
    let site = google_site(Arc::default());
    let bare: Fetch = Arc::new(move |ask| match ask.url.contains("/youtube/v3/") {
        true => Some((200, json!({"kind": "nothing"}).to_string().into_bytes())),
        false => site(ask),
    });
    let app = google::App {
        id: APP.into(),
        secret: None,
    };
    let refresh = "1//lasts".into();
    let account = Account::Google(google::Grant { app, refresh });
    let client = Client::new(bare, Some(account));
    assert_eq!(client.library(&|| true), Ok(vec![]));
    assert_eq!(client.who(), Err(Wrong::Silent));
    assert_eq!(client.list("own:LL"), Ok(("赞过的视频".into(), vec![])));
}

#[test]
fn a_sign_in_in_the_browser_can_be_left_and_can_fail() {
    let (mut run, asked) = at_google();
    run.order(Order::SignIn(None));
    let first = run.page();
    run.stands(|s| s.signing);
    run.order(Order::LeaveSignIn);
    assert!(!run.stands(|s| !s.signing).signed);
    // Nobody is there any more to hear of it.
    let place = back(&first, "code=late");
    let place = place
        .strip_prefix("http://")
        .unwrap()
        .split('/')
        .next()
        .unwrap();
    let end = Instant::now() + SOON;
    while std::net::TcpStream::connect(place).is_ok() {
        assert!(Instant::now() < end);
        std::thread::sleep(Duration::from_millis(10));
    }
    for (with, says) in [
        ("error=access_denied", google::Failed::No),
        ("code=wrong", google::Failed::Refused),
    ] {
        run.order(Order::SignIn(None));
        let page = run.page();
        assert_ne!(page, first);
        assert!(visit(&back(&page, with)).contains(says.says()));
        let said = run.news(|n| match n {
            News::Said { text, wrong: true } => Some(text),
            _ => None,
        });
        assert_eq!(said, says.says());
        assert!(!run.stands(|s| !s.signing).signed);
    }
    // One that comes when it is not wanted any more is given back.
    let app = google::App {
        id: APP.into(),
        secret: None,
    };
    let refresh = "unwanted".into();
    run.hears(Heard::Came(1, Ok(google::Grant { app, refresh })));
    let end = Instant::now() + SOON;
    while !lock(&asked)
        .iter()
        .any(|a| a.contains("/revoke token=unwanted"))
    {
        assert!(Instant::now() < end);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!run.file.exists());
    run.end();
}

#[test]
fn covers_come_and_the_source_can_be_left() {
    let mut run = Run::plain();
    let key = format!("https://i.ytimg.com/vi/{}", "a".repeat(11));
    let side = Side::Small;
    for (key, ask) in [(key, 1), ("a server's".into(), 2)] {
        run.order(Order::Picture { key, side, ask });
        let picture = run.news(|n| match n {
            News::Picture {
                ask: of, picture, ..
            } if of == ask => Some(picture),
            _ => None,
        });
        assert_eq!(picture.is_some(), ask == 1);
    }
    run.order(Order::Source(Source::YouTube));
    run.order(Order::Source(Source::Roon));
    // It gives back what it had.
    assert!(run.work.take().unwrap().join().unwrap());
}

#[test]
fn a_song_is_played_as_in_its_film_where_it_has_one() {
    let mut kept = Kept::default();
    kept.tube.radio = false;
    let mut run = Run::at_site(kept, Arc::new(films));
    run.does(Act::Now, &["f", "g"]);
    assert_eq!(run.started(), (false, "f".into(), 0.0));
    run.at(20.0, true);
    // It goes on until the film is found, and in it from there.
    run.order(Order::Film(true));
    assert_eq!(run.started(), (false, "m".into(), 20.0));
    run.at(30.0, true);
    // It is still that song.
    let there = run.zone(|z| z.playing.as_ref().is_some_and(|p| p.position == Some(30.0)));
    assert_eq!(there.playing.unwrap().lines.line1, Some("f".into()));
    run.sound(Sound::Film(true));
    let standing = run.stands(|s| s.film);
    assert!(standing.films && !standing.is_film && !standing.looks);
    // There is none to the next, which is heard by itself.
    run.control("next");
    assert_eq!(run.started(), (false, "g".into(), 0.0));
    assert!(!run.stands(|s| !s.film).film);
    run.control("previous");
    assert_eq!(run.started(), (false, "m".into(), 0.0));
    // One that cannot be played is no reason to pass the song over.
    run.at(5.0, true);
    run.sound(Sound::Wrong(Why::Gone));
    assert_eq!(run.started(), (false, "f".into(), 5.0));
    run.end();
    assert!(lock(&run.saved).last().unwrap().tube.film);
}

#[test]
fn a_song_that_waits_for_its_film_can_be_told_to_rest() {
    let (go, wait) = channel::<()>();
    let wait = Mutex::new(wait);
    let slow = move |ask: &api::Ask| {
        if ask.url.starts_with("https://www.youtube.com/") {
            let _ = lock(&wait).recv_timeout(SOON);
        }
        films(ask)
    };
    let mut run = Run::at_site(Kept::default(), Arc::new(slow));
    run.order(Order::Film(true));
    run.does(Act::Now, &["f"]);
    run.zone(|z| z.state == State::Loading);
    run.control("pause");
    go.send(()).unwrap();
    assert_eq!(run.started().1, "m");
    run.told(Told::Pause(true));
    run.end();
}

#[test]
fn the_song_before_is_not_heard_while_a_film_is_looked_for() {
    let (go, wait) = channel::<()>();
    let wait = Mutex::new(wait);
    let slow = move |ask: &api::Ask| {
        if ask.url.starts_with("https://www.youtube.com/") {
            let _ = lock(&wait).recv_timeout(SOON);
        }
        films(ask)
    };
    let mut run = Run::at_site(Kept::default(), Arc::new(slow));
    run.does(Act::Now, &["a"]);
    run.started();
    run.at(3.0, true);
    run.order(Order::Film(true));
    run.does(Act::Now, &["f"]);
    run.told(Told::Pause(true));
    run.control("pause");
    run.control("play");
    run.order(Order::Seek {
        zone: OUTPUT.into(),
        to: 40,
    });
    // One is for the song before, which was asked about first.
    go.send(()).unwrap();
    go.send(()).unwrap();
    loop {
        match run.voice.recv_timeout(SOON).unwrap().1 {
            Told::Start(number, id, from) => {
                assert_eq!((&id[..1], from), ("m", 40.0));
                run.run = number;
                break;
            }
            told => assert!(
                !matches!(told, Told::Pause(false) | Told::Seek(_)),
                "{told:?}"
            ),
        }
    }
    run.end();
}

#[test]
fn a_film_that_could_not_be_asked_for_is_not_taken_for_none() {
    let away = Arc::new(Mutex::new(true));
    let own = away.clone();
    let fetch = move |ask: &api::Ask| match *lock(&own) {
        true if ask.url.starts_with("https://www.youtube.com/") => None,
        _ => films(ask),
    };
    let mut run = Run::at_site(Kept::default(), Arc::new(fetch));
    run.order(Order::Film(true));
    run.does(Act::Now, &["f"]);
    assert_eq!(run.started().1, "f", "it is heard by itself");
    run.end();
    // A while later.
    let folder = Folder::new();
    let mut tube = made(&folder);
    tube.standing.films = true;
    tube.hear(Heard::Film("f".repeat(11), Err(api::Wrong::Silent)));
    assert!(tube.is_unasked(&"f".repeat(11)) && tube.films.is_empty());
    assert!(tube.as_heard(&track("f")).is_some());
    let late = Instant::now().checked_sub(LATER).unwrap();
    tube.unasked.insert("f".repeat(11), late);
    assert!(
        tube.as_heard(&track("f")).is_none(),
        "it is asked for again"
    );
}

#[test]
fn what_comes_late_is_not_taken_for_this_person_or_song() {
    let folder = Folder::new();
    let mut tube = made(&folder);
    let who = |name: &str| Who {
        name: name.into(),
        image: None,
    };
    let account = || {
        Heard::Account(Some(Account::Cookies(vec![(
            "SAPISID".into(),
            "own".into(),
        )])))
    };
    tube.hear(account());
    let first = tube.persons;
    tube.hear(account());
    tube.hear(Heard::Who(first, who("a")));
    assert_eq!(tube.standing.who, None);
    tube.hear(Heard::Who(tube.persons, who("b")));
    assert_eq!(tube.standing.who, Some(who("b")));
    // The film to the next song is known first.
    tube.standing.films = true;
    tube.standing.looks = true;
    tube.hear(Heard::Film("n".repeat(11), Ok(None)));
    assert!(tube.standing.looks);
}

fn tv_said(run: &Run, part: f64, muted: bool) {
    run.sound(Sound::Volume { part, muted });
}

fn loud(zone: &Zone) -> Option<f64> {
    zone.outputs[0].volume.as_ref()?.value
}

#[test]
fn a_tv_is_linked_with_its_code_and_plays_on_from_there() {
    let mut run = Run::plain();
    run.does(Act::Now, &["a"]);
    assert!(!run.started().0);
    run.at(40.0, true);
    run.order(Order::Link(Some("0".into())));
    run.stands(|s| s.linking == Linking::Asks);
    run.stands(|s| s.linking == Linking::Wrong(Unlinked::Code) && s.tv.is_none());
    run.order(Order::Link(None));
    run.stands(|s| s.linking == Linking::No);
    run.order(Order::Link(Some("1".into())));
    run.told(Told::Gone);
    run.told(Told::Tv("小米 电视".into()));
    let (_, told) = run.voice.recv_timeout(SOON).unwrap();
    let Told::Start(number, _, from) = told else {
        panic!("{told:?} before the song: how loud it is here is not for the TV")
    };
    assert_eq!(from, 40.0);
    run.run = number;
    let stands = run.stands(|s| s.linking == Linking::Linked && s.tv.is_some());
    assert_eq!(stands.tvs, [(1, "小米 电视".to_string())]);
    run.at(41.0, true);
    let zone = run.zone(|z| z.state == State::Playing && z.name != HERE);
    assert_eq!(
        (zone.name.as_str(), zone.id.as_str()),
        ("小米 电视", OUTPUT)
    );
    assert_eq!(loud(&zone), None);
    // The same one again is no other, and the next has the same name.
    run.order(Order::Link(Some("3".into())));
    run.stands(|s| s.linking == Linking::Linked && s.tvs.len() == 1);
    run.order(Order::Link(Some("2".into())));
    run.told(Told::Tv("小米 电视 2".into()));
    run.started();
    let stands = run.stands(|s| s.tv == Some(2));
    assert_eq!(stands.tvs.len(), 2);
    // Without the TV it is this computer again.
    run.order(Order::Unlink(2));
    assert_eq!(run.started(), (false, "a".into(), 41.0));
    run.stands(|s| s.tv.is_none() && s.tvs.len() == 1);
    run.order(Order::Place(Some(2)));
    run.order(Order::Place(Some(1)));
    run.told(Told::Tv("小米 电视".into()));
    // They are there the next time, but nothing begins to play on one by itself.
    let file = run.file.with_file_name("tvs.bin");
    let sealed = std::fs::read(&file).unwrap();
    assert!(
        !sealed.windows(3).any(|w| w == b"one"),
        "whoever has it plays on it"
    );
    let mut tube = made(&run._folder);
    assert_eq!((tube.standing.tvs.len(), tube.standing.tv), (1, None));
    tube.linked(Err(Unlinked::Silent));
    assert_eq!(tube.standing.linking, Linking::Wrong(Unlinked::Silent));
    run.end();
}

#[test]
fn how_loud_the_tv_is_has_nothing_to_do_with_this_computer() {
    let mut run = Run::plain();
    run.order(Order::Link(Some("1".into())));
    run.stands(|s| s.tv.is_some());
    run.does(Act::Now, &["a"]);
    run.started();
    let volume = |to| Order::Volume {
        output: OUTPUT.into(),
        to,
        ask: 1,
    };
    // It is not known how loud it is, so that nobody moved it either.
    run.order(volume(90.0));
    tv_said(&run, 0.2, false);
    run.zone(|z| loud(z) == Some(20.0));
    run.order(volume(30.0));
    run.told(Told::Volume(0.3, false));
    // On its way there.
    tv_said(&run, 0.25, false);
    run.order(Order::Mute {
        output: OUTPUT.into(),
        on: true,
    });
    run.told(Told::Volume(0.3, true));
    let zone = run.zone(|z| z.muted() == Some(true));
    assert_eq!(loud(&zone), Some(30.0));
    // Nor is it what the browser is for.
    run.order(Order::Compat(true));
    run.stands(|s| s.compat);
    let before = Kept::default().tube;
    run.order(Order::Place(None));
    run.told(Told::Gone);
    run.told(Told::Volume(before.volume / 100.0, false));
    assert!(run.started().0, "it is for this computer");
    run.end();
    let saved = lock(&run.saved).last().unwrap().tube;
    assert_eq!((saved.volume, saved.muted), (before.volume, before.muted));
}

#[test]
fn a_tv_that_is_off_is_said_and_the_song_goes_on_here() {
    let mut run = Run::plain();
    run.order(Order::Link(Some("1".into())));
    run.stands(|s| s.tv.is_some());
    run.does(Act::Now, &["a", "b"]);
    run.started();
    run.sound(Sound::Wrong(Why::NoScreen));
    run.stands(|s| s.trouble == Some(Why::NoScreen) && s.tv.is_some());
    run.told(Told::Gone);
    run.order(Order::Place(None));
    assert_eq!(run.started(), (false, "a".into(), 0.0));
    run.stands(|s| s.trouble.is_none() && s.tv.is_none());
    run.end();
}

#[test]
fn a_tv_that_cannot_be_taken_off_the_list_stays_on_it() {
    let mut run = Run::plain();
    run.order(Order::Link(Some("1".into())));
    run.stands(|s| s.tv == Some(1));
    // Nothing can be written there.
    let file = run.file.with_file_name("tvs.bin");
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    run.order(Order::Unlink(1));
    run.news(|n| matches!(n, News::Said { wrong: true, .. }).then_some(()));
    run.stands(|s| s.tv == Some(1) && s.tvs.len() == 1);
    std::fs::remove_dir(&file).unwrap();
    run.order(Order::Unlink(1));
    run.stands(|s| s.tv.is_none() && s.tvs.is_empty());
    run.end();
}
