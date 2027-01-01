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
    Soon(String),
    Pause(bool),
    Seek(f64),
    Volume(f64, bool),
    Skip,
    Gone,
    SignIn,
    Forget,
    /// The voice that comes is for the TV of this name.
    Tv(String),
    /// It is heard on the TV that shows it.
    Air(bool),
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

    fn soon(&mut self, track: &Track) {
        self.say(Told::Soon(track.id.clone()));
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

    fn air(&mut self, far: Option<Arc<crate::air::Far>>) {
        self.say(Told::Air(far.is_some()));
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
        forget: Box::new(|| true),
        renew: Arc::new(|| Err(Unrenewed::Nobody)),
        patience: (NATIVE, WEB),
        file: folder.0.join("account.bin"),
        notes: folder.0.join("sign-in.txt"),
        taste: folder.0.join("taste.bin"),
        claude: None,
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
            nameless: Some(false),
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
        Run::with(kept, fetch, patience, None)
    }

    fn with(
        mut kept: Kept,
        fetch: Fetch,
        patience: (Duration, Duration),
        claude: Option<Asker>,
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
        // With this in the folder the browser cannot forget.
        let stuck = folder.0.join("stuck");
        let newer = folder.0.join("newer");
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
            forget: Box::new(move || {
                let _ = forgets.send((true, Told::Forget));
                !stuck.exists()
            }),
            // With this in it there is somebody the site knows.
            renew: Arc::new(move || match newer.exists() {
                true => Ok(cookies("new")),
                false => Err(Unrenewed::Nobody),
            }),
            patience,
            file: file.clone(),
            notes: folder.0.join("sign-in.txt"),
            taste: folder.0.join("taste.bin"),
            claude,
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
fn what_plays_is_liked_until_the_person_says_otherwise() {
    let mut run = Run::plain();
    // Nothing plays, which nobody can like.
    run.order(Order::Love(true));
    run.does(Act::Now, &["a", "b"]);
    assert_eq!(run.started().1, "a");
    run.order(Order::Love(true));
    run.stands(|s| s.loved);
    // It is said of a song, and the next one has nothing of it.
    run.control("next");
    run.stands(|s| !s.loved);
    // In a list it is the same as beside its name.
    run.does(Act::Love, &["b"]);
    run.stands(|s| s.loved);
    run.does(Act::Never, &["b"]);
    run.stands(|s| !s.loved);
    run.control("previous");
    run.stands(|s| s.loved);
    run.order(Order::Forget);
    run.stands(|s| !s.loved);
    run.end();
}

#[test]
fn the_queue_follows_items_even_when_the_song_is_the_same() {
    let folder = Folder::new();
    let mut tube = made(&folder);
    let (send, news) = channel();
    tube.desk.way.0 = send;
    let queue = || match news.try_recv().unwrap() {
        News::Queue {
            ask: 4,
            items: Some(items),
        } => items,
        other => panic!("{other:?}"),
    };
    tube.order(Order::Queue {
        zone: OUTPUT.into(),
        ask: 4,
    });
    assert!(queue().is_empty());
    tube.deck.play_all(vec![track("a"); queue::MOST], false);
    tube.tell_queue(false);
    let first = queue();
    tube.deck.add_last(vec![track("a")]);
    tube.tell_queue(false);
    assert!(news.try_recv().is_err());
    tube.deck.add_next(vec![track("a")]);
    tube.tell_queue(false);
    let next = queue();
    assert_eq!(next.len(), queue::MOST);
    assert_eq!(first[0], next[0]);
    assert_ne!(first[1].id, next[1].id);
    assert_eq!(first[1], next[2]);

    let mut song = track("a");
    song.length = Some(f64::NAN);
    tube.deck.play_all(vec![song], false);
    for _ in 0..2 {
        tube.tell_queue(false);
        assert!(queue()[0].length.unwrap().is_nan());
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
    assert_eq!(&*said, "已跳过「a」：这首歌现在不能播放");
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
    let mut ad = Ad {
        waits: Some(5),
        left: Some(20),
        ..Ad::default()
    };
    run.sound(Sound::Ad(ad));
    assert_eq!(run.stands(|s| s.ad.is_some()).ad, Some(ad));
    // Each second is told.
    (ad.waits, ad.left) = (Some(4), Some(19));
    run.sound(Sound::Ad(ad));
    run.stands(|s| s.ad == Some(ad));
    (ad.skips, ad.waits) = (true, None);
    run.sound(Sound::Ad(ad));
    assert!(run.stands(|s| s.ad == Some(ad)).compat);
    run.order(Order::Skip);
    run.told(Told::Skip);
    run.at(30.0, true);
    assert_eq!(run.stands(|s| s.ad.is_none()).trouble, None);
    run.end();
}

#[test]
fn the_browser_that_helped_out_is_left_when_the_player_is_opened_again() {
    let mut run = Run::plain();
    run.does(Act::Now, &["a"]);
    run.started();
    run.at(12.0, true);
    run.sound(Sound::Wrong(Why::NoProgram));
    run.stands(|s| s.trouble.is_some());
    run.order(Order::CompatOnce);
    assert_eq!(run.started(), (true, "a".into(), 12.0));
    run.at(20.0, true);
    // What plays is not cut off.
    run.order(Order::Now);
    run.control("pause");
    run.told(Told::Pause(true));
    run.order(Order::Now);
    run.told(Told::Gone);
    run.stands(|s| !s.compat);
    assert!(run.voice.try_recv().is_err(), "nobody pressed play");
    run.control("play");
    assert_eq!(run.started(), (false, "a".into(), 20.0));
    // What went wrong with it is not taken for a wish to hear it.
    run.sound(Sound::Wrong(Why::Refused));
    run.order(Order::CompatOnce);
    assert!(run.started().0);
    run.sound(Sound::Wrong(Why::NoSound));
    run.stands(|s| s.compat && s.trouble.is_some());
    run.order(Order::Now);
    assert_eq!(run.stands(|s| !s.compat).trouble, None);
    run.told(Told::Gone);
    assert!(run.voice.try_recv().is_err());
    // Who chose it for good keeps it.
    run.order(Order::Compat(true));
    run.stands(|s| s.compat);
    run.order(Order::Now);
    run.control("play");
    assert!(run.started().0);
    run.end();
    let saved = lock(&run.saved);
    let first = saved.iter().position(|k| k.tube.compat);
    assert_eq!(first, Some(saved.iter().filter(|k| !k.tube.compat).count()));
}

#[test]
fn the_browser_that_helped_out_can_be_chosen_for_good() {
    let mut run = Run::plain();
    run.does(Act::Now, &["a"]);
    run.started();
    run.sound(Sound::Wrong(Why::NoProgram));
    run.stands(|s| s.trouble.is_some());
    run.order(Order::CompatOnce);
    assert!(run.started().0);
    run.at(12.0, true);
    run.order(Order::Compat(true));
    run.control("pause");
    // The song was not begun anew for that.
    let (_, told) = run.voice.recv_timeout(SOON).unwrap();
    let told = match told {
        Told::Volume(..) | Told::Ahead(_) => run.voice.recv_timeout(SOON).unwrap().1,
        told => told,
    };
    assert_eq!(told, Told::Pause(true));
    run.order(Order::Now);
    run.control("play");
    run.told(Told::Pause(false));
    run.end();
    assert!(lock(&run.saved).last().unwrap().tube.compat);
}

#[test]
fn what_is_wrong_with_a_tv_is_still_said_when_the_player_is_opened_again() {
    let mut run = Run::plain();
    run.does(Act::Now, &["a"]);
    run.started();
    run.order(Order::CompatOnce);
    assert!(run.started().0);
    run.order(Order::Link(Some("1".into())));
    run.stands(|s| s.tv.is_some());
    run.started();
    run.sound(Sound::Wrong(Why::Silent));
    run.stands(|s| s.trouble.is_some());
    run.order(Order::Now);
    let standing = run.stands(|s| !s.compat);
    assert!(standing.tv.is_some());
    assert_eq!(standing.trouble, Some(Why::Silent));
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
    let account = Account(vec![("SAPISID".into(), "x".into())]);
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
    // A fifth as the ear has it.
    run.told(Told::Volume(0.2f64.powi(3), true));
    run.end();
    let saved = lock(&run.saved);
    assert_eq!(saved.len(), 1);
    assert_eq!((saved[0].tube.volume, saved[0].tube.muted), (20.0, true));
}

#[test]
fn a_page_that_is_asked_for_meanwhile_has_its_turn() {
    let mut run = Run::plain();
    let nest = |ask| {
        let frame = crate::stage::Frame::default();
        let window = 0;
        Order::SignIn(Some(Nest { window, frame, ask }))
    };
    run.order(nest(1));
    run.told(Told::SignIn);
    run.stands(|s| s.signing && s.page == 1);
    run.order(nest(2));
    run.stands(|s| s.signing && s.page == 2);
    // The first one was closed.
    run.hears(Heard::Account(None));
    run.told(Told::SignIn);
    run.stands(|s| s.signing && s.page == 2);
    // Whoever signed in on the one needs no other.
    run.order(nest(3));
    let account = Account(vec![("SAPISID".into(), "a".into())]);
    run.hears(Heard::Account(Some(account)));
    assert!(run.stands(|s| !s.signing && s.page == 3).signed);
    // Pressed twice, it is forgotten once.
    run.order(Order::SignOut);
    run.order(Order::SignOut);
    run.told(Told::Forget);
    run.stands(|s| !s.signed);
    run.order(Order::SignIn(None));
    run.told(Told::SignIn);
    run.end();
}

#[test]
fn an_account_is_kept_sealed_until_the_person_leaves() {
    let mut run = Run::plain();
    run.order(Order::SignIn(None));
    run.order(Order::SignIn(None));
    run.told(Told::SignIn);
    run.stands(|s| s.signing);
    let secret = "a secret of the person";
    let account = Account(vec![("SAPISID".into(), secret.into())]);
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

fn cookies(other: &str) -> Account {
    let own = ("SAPISID".into(), "a secret of the person".into());
    Account(vec![own, ("SIDCC".into(), other.into())])
}

/// Knows the person by the newer cookies only.
fn strict(ask: &api::Ask) -> Option<(u32, Vec<u8>)> {
    if !ask.url.contains("account_menu") {
        return site(ask);
    }
    let known = |h: &(&str, String)| h.0 == "Cookie" && h.1.contains("SIDCC=new");
    if !ask.headers.iter().any(known) {
        return Some((401, b"{}".to_vec()));
    }
    let name = json!({"simpleText": "林夜"});
    let answer = json!({"activeAccountHeaderRenderer": {"accountName": name}});
    Some((200, answer.to_string().into_bytes()))
}

#[test]
fn newer_cookies_are_kept_and_the_person_need_not_sign_in_again() {
    let mut run = Run::at_site(Kept::default(), Arc::new(strict));
    std::fs::write(run.file.with_file_name("newer"), "").unwrap();
    run.hears(Heard::Account(Some(cookies("old"))));
    let standing = run.stands(|s| s.who.is_some());
    assert!(standing.signed);
    assert_eq!(standing.who.unwrap().name, "林夜");
    assert!(read(&run.file).unwrap() == cookies("new"));
    // The page that plays has newer ones still, and somebody else's are not taken.
    run.hears(Heard::Cookies(cookies("newest")));
    let other = Account(vec![("SAPISID".into(), "another".into())]);
    run.hears(Heard::Cookies(other));
    run.order(Order::SignIn(None));
    run.stands(|s| s.signing);
    assert!(read(&run.file).unwrap() == cookies("newest"));
    // What was on its way when the person left brings nobody back, and says nothing.
    run.order(Order::SignOut);
    run.stands(|s| !s.signed);
    run.hears(Heard::Cookies(cookies("late")));
    run.hears(Heard::Renewed(Ok(())));
    run.hears(Heard::SignedOut);
    run.end();
    assert!(!run.file.exists() && !run.file.with_extension("new").exists());
    let said = |n: News| matches!(n, News::Said { wrong: true, .. });
    assert!(!run.news.try_iter().any(said));
    let notes = std::fs::read_to_string(run.file.with_file_name("sign-in.txt")).unwrap();
    assert!(notes.contains("已从浏览器取得新的") && !notes.contains("secret"));
}

#[test]
fn who_is_known_nowhere_is_asked_to_sign_in_and_the_reason_is_noted() {
    let mut run = Run::at_site(Kept::default(), Arc::new(|_| Some((401, b"{}".to_vec()))));
    run.hears(Heard::Account(Some(cookies("old"))));
    run.stands(|s| s.signed);
    // Music like it is asked for with the account.
    run.does(Act::Now, &["a"]);
    run.news(|n| match n {
        News::Said { text, wrong: true } if text.contains("重新登录") => Some(()),
        _ => None,
    });
    assert!(!run.stands(|_| true).signed && !run.file.exists());
    run.end();
    let notes = std::fs::read_to_string(run.file.with_file_name("sign-in.txt")).unwrap();
    assert!(notes.contains("Google 也要求重新登录"));
}

#[test]
fn few_lines_are_kept_of_what_became_of_the_account() {
    let folder = Folder::new();
    let file = folder.0.join("sign-in.txt");
    for n in 0..LINES + 5 {
        note(&file, &format!("n{n}"));
    }
    let notes = std::fs::read_to_string(&file).unwrap();
    let lines: Vec<&str> = notes.lines().collect();
    assert_eq!(lines.len(), LINES);
    assert!(lines[0].ends_with("UTC  n5") && lines[LINES - 1].ends_with("n24"));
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
fn a_song_that_is_looked_at_is_made_ready_as_it_will_be_heard() {
    let mut kept = Kept::default();
    kept.tube.radio = false;
    let mut run = Run::at_site(kept, Arc::new(films));
    let soon = |id: &str| Told::Soon(id.repeat(11).chars().take(11).collect());
    run.hears(Heard::Soon(track("f")));
    run.told(soon("f"));
    run.order(Order::Film(true));
    run.hears(Heard::Soon(track("f")));
    run.told(Told::Soon("m".repeat(11)));
    // There is none to this one.
    run.hears(Heard::Soon(track("g")));
    run.told(soon("g"));
    // It is known by now, and begins without a word to the site.
    run.does(Act::Now, &["f"]);
    assert_eq!(run.started(), (false, "m".into(), 0.0));
    // What plays by itself in a browser cannot be made ready.
    run.order(Order::Compat(true));
    assert_eq!(run.started(), (true, "m".into(), 0.0));
    run.hears(Heard::Soon(track("g")));
    run.does(Act::Now, &["g"]);
    loop {
        match run.voice.recv_timeout(SOON).unwrap().1 {
            Told::Soon(id) => panic!("{id}"),
            Told::Start(..) => break,
            _ => {}
        }
    }
    run.end();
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
    let mut kept = Kept::default();
    // Those that come after it have films to be looked for too.
    kept.tube.radio = false;
    let mut run = Run::at_site(kept, Arc::new(slow));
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
        plan: None,
    };
    let account = || Heard::Account(Some(Account(vec![("SAPISID".into(), "own".into())])));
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
    run.told(Told::Volume((before.volume / 100.0).powi(3), false));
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

/// From the press to the sound, with all there is between them: the search, the film that is looked for, and the song.
#[test]
#[ignore = "asks YouTube, over the network"]
fn a_real_song_that_was_found_begins_at_once() {
    use crate::finder::{Entry, Finder};
    let folder = Folder::new();
    let (orders, inputs) = channel();
    let (tell, news) = channel();
    let mut kept = Kept::default();
    (kept.tube.film, kept.tube.muted, kept.tube.radio) = (true, true, false);
    let desk = Desk::new(Out(tell, Arc::default()), kept);
    let tube = Tube::new(desk, Tools::new(&folder.0), orders.clone(), inputs);
    let work = std::thread::spawn(move || drop(tube.work()));
    let finder = Finder::new(orders.clone(), Arc::new(|| ()));
    let song = |words: &str| -> Entry {
        finder.search(words, OUTPUT);
        loop {
            std::thread::sleep(Duration::from_millis(20));
            let found = finder.found().filter(|f| !f.busy);
            if let Some(found) = found {
                let mut all = found.sections.iter().flat_map(|s| s.entries.clone());
                return all.find(|e| !e.opens).unwrap();
            }
        }
    };
    let plays = |entry: &Entry| {
        while news.try_recv().is_ok() {}
        let began = Instant::now();
        finder.act(entry, Act::Now, OUTPUT);
        loop {
            match news.recv_timeout(Duration::from_secs(30)).unwrap() {
                News::Zones(z)
                    if z.all[0].state == State::Playing
                        && z.all[0].playing.as_ref().unwrap().lines.line1.as_ref()
                            == Some(&entry.title) =>
                {
                    return began.elapsed();
                }
                News::Tube(s) if s.trouble.is_some() => panic!("{:?}", s.trouble),
                _ => {}
            }
        }
    };
    for (words, waits) in [("杨坤 空城", 0), ("周杰伦 晴天", 0), ("陈奕迅 十年", 700)]
    {
        let entry = song(words);
        if waits > 0 {
            finder.look_at(&entry, OUTPUT);
            std::thread::sleep(Duration::from_millis(waits));
        }
        let took = plays(&entry);
        eprintln!(
            "{} {} after {waits} ms: {took:?}",
            entry.title, entry.subtitle
        );
        std::thread::sleep(Duration::from_secs(1));
    }
    orders.send(Input::Order(Order::Stop)).unwrap();
    work.join().unwrap();
}

/// What is remembered of these songs, by whether they are not to be offered.
fn unwanted(run: &Run, id: &str) -> bool {
    let guess = Guess::new(run.file.with_file_name("taste.bin"));
    guess.unwanted(&track(id))
}

#[test]
fn what_is_left_at_once_is_not_offered_and_what_is_heard_is() {
    let mut run = Run::plain();
    let file = run.file.with_file_name("taste.bin");
    run.does(Act::Now, &["a", "b", "c", "b"]);
    run.started();
    // It is heard to its half, bit by bit. A jump is not that.
    for at in [0.0, 1.0, 60.0, 61.0] {
        run.at(at, true);
    }
    run.zone(|z| z.state == State::Playing && z.playing.as_ref().unwrap().position == Some(61.0));
    assert!(!file.exists());
    for at in 62..=110 {
        run.at(f64::from(at), true);
    }
    run.zone(|z| z.playing.as_ref().unwrap().position == Some(110.0));
    assert!(file.exists());
    run.control("next");
    assert_eq!(run.started().1, "b");
    for next in ["c", "b"] {
        run.at(0.0, true);
        run.at(2.0, true);
        run.control("next");
        assert_eq!(run.started().1, next);
    }
    run.at(0.0, true);
    run.at(2.0, true);
    // Alone it has nothing after it, and is left for another.
    run.does(Act::Queue, &["d"]);
    run.control("next");
    assert_eq!(run.started().1, "d");
    assert!(!unwanted(&run, "a") && unwanted(&run, "b") && !unwanted(&run, "c"));
    // Asked for by hand, or that it never be.
    run.does(Act::Never, &["d"]);
    run.does(Act::Now, &["e"]);
    assert_eq!(run.started().1, "e");
    assert!(unwanted(&run, "d"));
    run.order(Order::Forget);
    run.news(|n| match n {
        News::Said { wrong, .. } => (!wrong).then_some(()),
        _ => None,
    });
    assert!(!file.exists());
    run.end();
}

/// The lists of whoever has the cookie, of which one takes nothing more.
fn with_lists(ask: &api::Ask) -> Option<(u32, Vec<u8>)> {
    let option = |id: &str| {
        json!({"playlistAddToOptionRenderer": {"playlistId": id,
            "title": {"runs": [{"text": format!("歌单 {id}")}]}}})
    };
    let body = String::from_utf8(ask.body.clone().unwrap_or_default()).unwrap();
    let answer = if ask.url.contains("get_add_to_playlist") {
        json!([option("PL2"), option("PL1")])
    } else if ask.url.contains("edit_playlist") {
        match body.contains("PL1") {
            true => json!({"status": "STATUS_SUCCEEDED"}),
            false => json!({"actions": [{"confirmDialogEndpoint": {}}]}),
        }
    } else if ask.url.contains("playlist/create") {
        json!({"playlistId": "PL3"})
    } else {
        return site(ask);
    };
    Some((200, answer.to_string().into_bytes()))
}

fn said(run: &Run) -> (String, bool) {
    run.news(|news| match news {
        News::Said { text, wrong } => Some((text.to_string(), wrong)),
        _ => None,
    })
}

#[test]
fn a_song_goes_into_a_list_of_the_persons_own() {
    let mut run = Run::at_site(Kept::default(), Arc::new(with_lists));
    // Nobody has lists before they signed in, and nothing plays.
    run.order(Order::Save);
    run.does(Act::Save, &["a"]);
    assert!(said(&run).0.contains("先登录 Google"));
    run.hears(Heard::Account(Some(cookies("own"))));
    run.stands(|s| s.signed);
    let there = |s: &Standing| {
        let lists = s.saving.as_ref().map(|s| &s.lists);
        matches!(lists, Some(Lists::There(_)))
    };
    run.does(Act::Save, &["a"]);
    let saving = run.stands(|s| s.saving.is_some()).saving.unwrap();
    assert_eq!((&*saving.title, &saving.lists), ("a", &Lists::Asked));
    let saving = run.stands(there).saving.unwrap();
    let Lists::There(lists) = &saving.lists else {
        panic!()
    };
    assert_eq!((lists.len(), &*lists[0].title), (2, "歌单 PL2"));
    let ask = saving.ask;
    let into = |ask, id: &str| Order::SaveIn {
        ask,
        list: Target::List(id.into(), format!("歌单 {id}")),
    };
    // One that was asked about before is another song.
    run.order(into(ask - 1, "PL1"));
    run.order(into(ask, "PL1"));
    let saved = run.stands(|s| s.saved > 0).saved;
    assert_eq!(said(&run), ("已加到歌单「歌单 PL1」".into(), false));
    assert_eq!(saved, 1);
    // What plays goes there the same way.
    run.does(Act::Now, &["b"]);
    run.started();
    run.order(Order::Save);
    let saving = run.stands(|s| there(s) && s.saving.as_ref().unwrap().ask > ask);
    let saving = saving.saving.unwrap();
    assert_eq!((&*saving.title, &saving.went), ("b", &Went::No));
    run.order(into(saving.ask, "PL2"));
    let there_before = Went::In("歌单 PL2".into(), Added::There);
    let now = run.stands(|s| s.saving.as_ref().unwrap().went == there_before);
    let Lists::There(lists) = now.saving.unwrap().lists else {
        panic!()
    };
    // What took a song last is the first one.
    let has: Vec<_> = lists.iter().map(|l| (&*l.id, l.has)).collect();
    assert_eq!(has, [("PL1", false), ("PL2", true)]);
    assert_eq!(said(&run).0, "歌单「歌单 PL2」里已经有这首歌了");
    run.order(Order::Save);
    let next = run.stands(|s| there(s) && s.saving.as_ref().unwrap().ask > saving.ask);
    let list = Target::New("新的".into());
    let ask = next.saving.unwrap().ask;
    run.order(Order::SaveIn { ask, list });
    assert_eq!(run.stands(|s| s.saved > 1).saved, 2);
    assert_eq!(said(&run).0, "已加到歌单「新的」");
    // It is of whoever signed in.
    run.order(Order::SignOut);
    assert_eq!(run.stands(|s| !s.signed).saving, None);
    // What was on its way for them is not remembered for the next.
    let list = Target::List("PL2".into(), "迟到".into());
    run.hears(Heard::Saved(0, ask, list, Ok(Added::Yes)));
    assert_eq!(said(&run).0, "已加到歌单「迟到」");
    let saved = lock(&run.saved).clone();
    assert!(saved.iter().any(|k| k.lists == ["PL1"]));
    assert!(saved.last().unwrap().lists.is_empty());
    run.end();
}

#[test]
fn claude_is_asked_once_and_what_it_chose_is_the_persons() {
    let (go, waits) = channel::<()>();
    let waits = Mutex::new(waits);
    let asker: Asker = Arc::new(move |_, _| {
        lock(&waits).recv().ok()?;
        Some(r#"[{"n":1,"why":"一"},{"n":2,"why":"二"},{"n":3,"why":"三"}]"#.into())
    });
    // Of a musician each: there are never three of one.
    let songs = |_: &api::Ask| {
        let one = |n: usize| {
            let (id, by) = (format!("song{n:07}"), format!("人{n}"));
            line(&id, &n.to_string(), &[(&by, "")], "3:00")
        };
        let all: Vec<Value> = (0..40).map(one).collect();
        Some((200, json!(all).to_string().into_bytes()))
    };
    let patience = (NATIVE, WEB);
    let mut run = Run::with(Kept::default(), Arc::new(songs), patience, Some(asker));
    assert_eq!(run.stands(|_| true).picks, Picks::Ready);
    run.order(Order::Pick);
    run.stands(|s| s.picks == Picks::Waits);
    run.stands(|s| s.picks == Picks::Not(Unpicked::TooFew));
    for id in ["a", "b", "c"] {
        run.does(Act::Love, &[id]);
    }
    run.order(Order::Pick);
    run.stands(|s| s.picks == Picks::Waits);
    // Pressed twice it is asked once.
    run.order(Order::Pick);
    go.send(()).unwrap();
    let is_there = |s: &Standing| matches!(s.picks, Picks::There(_));
    run.stands(is_there);
    // What comes for what is forgotten meanwhile is not told.
    run.order(Order::Pick);
    run.stands(|s| s.picks == Picks::Waits);
    run.order(Order::Forget);
    run.stands(|s| s.picks == Picks::Ready);
    go.send(()).unwrap();
    run.end();
    assert!(!run
        .news
        .try_iter()
        .any(|n| matches!(n, News::Tube(s) if is_there(&s))));
}

#[test]
fn what_plays_goes_on_on_the_tv_that_shows_it_and_is_as_loud_as_that() {
    let mut run = Run::plain();
    run.does(Act::Now, &["a"]);
    run.started();
    run.at(40.0, true);
    let air = |on, hush| Order::Air { on, hush };
    run.order(air(true, false));
    // The song is not begun anew by this one: the voice has it.
    run.told(Told::Air(true));
    run.stands(|s| s.airs);
    assert_eq!(loud(&run.zone(|z| z.state == State::Playing)), None);
    tv_said(&run, 0.2, false);
    run.zone(|z| loud(z) == Some(20.0));
    run.order(Order::Volume {
        output: OUTPUT.into(),
        to: 30.0,
        ask: 1,
    });
    run.told(Told::Volume(0.3, false));
    // It takes only some steps, and what it is in the end is shown once it is let go of.
    tv_said(&run, 0.28, false);
    tv_said(&run, 0.25, false);
    let all: Vec<_> = std::iter::from_fn(|| {
        let shown = loud(&run.zone(|_| true)).expect("it is known");
        (shown != 25.0).then_some(shown)
    })
    .collect();
    assert!(all.iter().all(|shown| *shown == 30.0), "{all:?}");
    // The next song is not told how loud it is here.
    run.does(Act::Now, &["b"]);
    let all: Vec<Told> = std::iter::from_fn(|| match run.voice.recv_timeout(SOON).unwrap().1 {
        Told::Start(..) => None,
        told => Some(told),
    })
    .collect();
    assert!(
        !all.iter().any(|t| matches!(t, Told::Volume(..))),
        "{all:?}"
    );
    // It went by itself.
    run.order(air(false, true));
    run.told(Told::Pause(true));
    run.told(Told::Air(false));
    let own = Kept::default().tube.volume;
    run.told(Told::Volume((own / 100.0).powi(3), false));
    let zone = run.zone(|z| loud(z) == Some(own));
    assert_eq!(zone.state, State::Paused);
    // A browser cannot, and with one it is heard here at once.
    run.order(air(true, false));
    run.stands(|s| s.airs);
    run.order(Order::Compat(true));
    run.stands(|s| s.compat && !s.airs);
    run.order(air(true, false));
    run.order(Order::Compat(false));
    run.stands(|s| !s.compat && !s.airs);
    run.end();
}

#[test]
fn what_went_wrong_is_told_in_english_too() {
    let all = [
        Why::NoProgram,
        Why::Refused,
        Why::Limited,
        Why::Offline,
        Why::Gone,
        Why::TooLong,
        Why::Unplayable,
        Why::NoWeb,
        Why::NoSound,
        Why::NoScreen,
        Why::Unlinked,
        Why::Silent,
    ];
    lang::with(lang::Lang::En, || {
        for why in all {
            assert!(!lang::has_chinese(why.text()), "{why:?}");
        }
        assert_eq!(HERE, "This PC");
    });
}
