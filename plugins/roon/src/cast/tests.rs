//! With a TV that is part of the test, and not encrypted.

use std::net::TcpListener;
use std::sync::mpsc::channel;

use super::tell::Teller;
use super::*;
use crate::core::zone;
use crate::kept::Look;
use crate::link::{Input, News, Order, Side};
use crate::lyrics::sheet::{Behind, By, Sheet, Verse};
use crate::lyrics::Words;
use crate::zones::Zones;

const NOBODY: u16 = 1;
const JPEG: &[u8] = &[0xff, 0xd8, 1, 2, 3];

fn tell(player: &mut Player, zones: Value) {
    let mut all = Zones::default();
    all.hear("Subscribed", &json!({ "zones": zones }));
    player.news(News::Zones(all));
}

fn at(state: &str, song: &str, seconds: f64) -> Value {
    let mut one = zone(1, state, song, 30);
    one["now_playing"]["seek_position"] = json!(seconds);
    one
}

struct Test {
    player: Arc<Mutex<Player>>,
    orders: Receiver<Input>,
    /// Gone once the thread is.
    over: Receiver<()>,
    listener: TcpListener,
    tv: Tv,
}

/// The TV with somebody who speaks with it, and whether its page listens.
struct Far(Wire, bool);

fn test() -> Test {
    let (tx, orders) = channel();
    let (ring, rings) = channel();
    let mut player = Player::new(
        tx,
        Arc::new(move || {
            let _ = ring.send(());
        }),
    );
    player.choose(Some("o1".into()));
    tell(&mut player, json!([at("playing", "歌", 65.)]));
    let player = Arc::new(Mutex::new(player));
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let tv = Tv {
        id: "abc".into(),
        name: "客厅".into(),
        at: listener.local_addr().unwrap(),
    };
    // Windows takes seconds to say that nobody is at a port.
    let dial: Dial = Arc::new(|at| match at.port() {
        NOBODY => Err(io::ErrorKind::ConnectionRefused.into()),
        _ => Ok(Box::new(wire::plain(at)?)),
    });
    let times = Times {
        asks: Duration::from_millis(300),
        silent: Duration::from_millis(1500),
        opens: Duration::from_millis(900),
        again: Duration::from_millis(150),
        tries: 3,
    };
    let (alive, over) = channel();
    follow(player.clone(), dial, times, rings, alive);
    Test {
        player,
        orders,
        over,
        listener,
        tv,
    }
}

impl Test {
    fn show(&self, on: bool) {
        let tv = on.then(|| self.tv.clone());
        lock(&self.player).screen(|s| s.show(tv));
    }

    /// The next connection, which asks what is open on the TV.
    fn guest(&self) -> Far {
        let (socket, _) = self.listener.accept().unwrap();
        socket.set_read_timeout(Some(wire::TURN)).unwrap();
        let mut far = Far(Wire::new(Box::new(socket)), false);
        assert_eq!(far.next(CONNECTION)["type"], "CONNECT");
        assert_eq!(far.next(RECEIVER)["type"], "GET_STATUS");
        far
    }

    /// And has it open the page, which was not there.
    fn opened(&self) -> Far {
        let mut far = self.guest();
        far.status(&[]);
        let launch = far.next(RECEIVER);
        assert_eq!(
            (&launch["type"], &launch["appId"]),
            (&json!("LAUNCH"), &json!(APP))
        );
        // It is a while until it is there.
        far.status(&[]);
        far.status(&[(APP, "p1")]);
        assert_eq!(far.next(CONNECTION)["type"], "CONNECT");
        assert_eq!(
            far.next(SPACE),
            json!({"t": "hello", "keys": 1, "lang": "zh-CN"})
        );
        far
    }

    /// What was asked for since, of what plays.
    fn pressed(&self) -> Vec<Order> {
        let one = |input| match input {
            Input::Order(order @ (Order::Control { .. } | Order::Seek { .. })) => Some(order),
            _ => None,
        };
        self.orders.try_iter().filter_map(one).collect()
    }

    fn how(&self) -> How {
        lock(&self.player).screens().how
    }

    fn becomes(&self, how: How) {
        let by = Instant::now() + Duration::from_secs(6);
        while self.how() != how {
            assert!(Instant::now() < by, "it is {:?}", self.how());
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Far {
    /// What comes next of these. Whether it is asked if it is there does not matter.
    fn next(&mut self, space: &str) -> Value {
        let by = Instant::now() + Duration::from_secs(4);
        while Instant::now() < by {
            match self.0.hear().expect("it is there") {
                Some(m) if m.space == HEARTBEAT => {}
                Some(m) => {
                    let what: Value = serde_json::from_str(&m.text).unwrap();
                    if self.1 && what["t"] == "hello" {
                        continue;
                    }
                    assert_eq!(m.space, space, "{}", m.text);
                    return what;
                }
                None => {}
            }
        }
        panic!("nothing came of {space}");
    }

    fn say(&mut self, from: &str, space: &str, what: Value) {
        let message = Message {
            from: from.into(),
            to: "sender-0".into(),
            space: space.into(),
            text: what.to_string(),
        };
        self.0.pass(&message).unwrap();
    }

    fn status(&mut self, open: &[(&str, &str)]) {
        let one = |(app, at): &(&str, &str)| json!({"appId": app, "transportId": at, "sessionId": format!("s of {at}")});
        let all: Vec<Value> = open.iter().map(one).collect();
        let status = json!({"type": "RECEIVER_STATUS", "status": {"applications": all}});
        self.say(TV, RECEIVER, status);
    }

    fn listens(&mut self, id: u32) {
        self.1 = true;
        self.say("p1", SPACE, json!({"t": "hello", "id": id}));
    }
}

#[test]
fn a_tv_opens_the_page_is_told_and_goes_back_when_it_is_over() {
    let test = test();
    test.show(true);
    assert_eq!(test.how(), How::Opens);
    let mut far = test.opened();
    // It was not listening yet, and is greeted again.
    assert_eq!(far.next(SPACE)["t"], "hello");
    far.listens(1);
    let told = ["look", "song", "words", "at"].map(|_| far.next(SPACE));
    assert_eq!(
        told.each_ref().map(|t| &t["t"]),
        ["look", "song", "words", "at"]
    );
    assert_eq!(
        (&told[1]["title"], &told[1]["of"]),
        (&json!("歌"), &json!(200_000))
    );
    assert_eq!(told[1]["id"], lock(&test.player).song());
    test.becomes(How::Shows);
    // It said so twice, and then began anew.
    far.listens(1);
    far.listens(2);
    assert_eq!(far.next(SPACE)["t"], "look");
    assert_eq!(far.next(SPACE)["t"], "song");
    // The page is greeted all the time, or it goes. What it answers does not begin it anew.
    assert_eq!(
        ["words", "at"].map(|_| far.next(SPACE)["t"].clone()),
        ["words", "at"]
    );
    far.1 = false;
    for _ in 0..2 {
        assert_eq!(
            far.next(SPACE),
            json!({"t": "hello", "keys": 1, "lang": "zh-CN"})
        );
        far.say("p1", SPACE, json!({"t": "hello", "id": 2}));
    }
    test.show(false);
    let by = Instant::now() + Duration::from_secs(3);
    let stop = loop {
        assert!(Instant::now() < by);
        match far.0.hear().unwrap() {
            Some(m) if m.space == RECEIVER => {
                break serde_json::from_str::<Value>(&m.text).unwrap()
            }
            _ => {}
        }
    };
    assert_eq!(
        (&stop["type"], &stop["sessionId"]),
        (&json!("STOP"), &json!("s of p1"))
    );
    assert_eq!(test.how(), How::No);
    // Then it waits for the next, until all is over.
    lock(&test.player).close();
    let over = test.over.recv_timeout(Duration::from_secs(3));
    assert_eq!(over, Err(RecvTimeoutError::Disconnected));
}

#[test]
fn who_opens_something_else_on_the_tv_is_not_interrupted() {
    let test = test();
    test.show(true);
    let mut far = test.opened();
    far.listens(1);
    test.becomes(How::Shows);
    far.status(&[("another", "p2")]);
    test.becomes(How::Not(Why::Left));
    assert_eq!(lock(&test.player).screens().wanted, None);
    // Nor when the connection broke meanwhile.
    test.show(true);
    let mut far = test.opened();
    far.listens(1);
    test.becomes(How::Shows);
    drop(far);
    test.guest().status(&[("another", "p2")]);
    test.becomes(How::Not(Why::Left));
}

#[test]
fn a_connection_that_broke_is_made_anew_and_the_page_stays() {
    let test = test();
    test.show(true);
    let mut far = test.opened();
    far.listens(1);
    test.becomes(How::Shows);
    drop(far);
    let mut far = test.guest();
    far.status(&[(APP, "p1")]);
    // It is not opened anew.
    assert_eq!(far.next(CONNECTION)["type"], "CONNECT");
    assert_eq!(far.next(SPACE)["t"], "hello");
    far.listens(1);
    assert_eq!(far.next(SPACE)["t"], "look");
    assert_eq!(test.how(), How::Shows);
}

#[test]
fn it_is_said_why_a_tv_shows_nothing() {
    let test = test();
    test.show(true);
    let mut far = test.guest();
    far.status(&[]);
    far.next(RECEIVER);
    far.say(
        TV,
        RECEIVER,
        json!({"type": "LAUNCH_ERROR", "reason": "NOT_FOUND"}),
    );
    test.becomes(How::Not(Why::Refused));
    // A page that says nothing is closed.
    test.show(true);
    let _far = test.opened();
    test.becomes(How::Not(Why::Page));
    // Nobody is there.
    let Test { player, tv, .. } = &test;
    let tv = Tv {
        at: ([127, 0, 0, 1], NOBODY).into(),
        ..tv.clone()
    };
    lock(player).screen(|s| s.show(Some(tv)));
    test.becomes(How::Not(Why::Silent));
}

#[test]
fn a_tv_that_asks_is_answered_and_one_that_is_silent_is_not_there() {
    let test = test();
    test.show(true);
    let mut far = test.opened();
    far.listens(1);
    far.say("p1", HEARTBEAT, json!({"type": "PING"}));
    let by = Instant::now() + Duration::from_secs(3);
    let (mut answered, mut asked) = (false, false);
    while !(answered && asked) {
        assert!(Instant::now() < by);
        if let Some(m) = far.0.hear().unwrap().filter(|m| m.space == HEARTBEAT) {
            answered |= m.text.contains("PONG") && m.to == "p1";
            asked |= m.text.contains("PING") && m.to == TV;
        }
    }
    // It says nothing any more, and is tried anew.
    test.guest().status(&[]);
    test.becomes(How::Not(Why::Left));
}

fn told(teller: &mut Teller, player: &Player, now: Instant) -> Vec<Value> {
    let all = teller.next(player, now);
    all.iter()
        .map(|t| serde_json::from_str(t).unwrap())
        .collect()
}

fn kinds(all: &[Value]) -> Vec<&str> {
    all.iter().map(|t| t["t"].as_str().unwrap()).collect()
}

#[test]
fn the_page_is_told_where_the_song_is_only_when_it_does_not_know() {
    let test = test();
    let mut player = lock(&test.player);
    let (mut teller, start) = (Teller::default(), Instant::now());
    let after = |ms| start + Duration::from_millis(ms);
    let first = told(&mut teller, &player, start);
    assert_eq!(
        first.last().unwrap(),
        &json!({"t": "at", "at": 65_000, "state": "playing"})
    );
    // It tells whole seconds, and not quite when they begin.
    for (ms, second) in [(400, 65.), (1100, 66.), (1500, 66.), (2050, 67.)] {
        tell(&mut player, json!([at("playing", "歌", second)]));
        assert_eq!(
            told(&mut teller, &player, after(ms)),
            Vec::<Value>::new(),
            "{ms}"
        );
    }
    tell(&mut player, json!([at("playing", "歌", 120.)]));
    assert_eq!(told(&mut teller, &player, after(3000))[0]["at"], 120_000);
    tell(&mut player, json!([at("paused", "歌", 121.)]));
    let paused = told(&mut teller, &player, after(4000));
    assert_eq!(
        paused,
        [json!({"t": "at", "at": 121_000, "state": "paused"})]
    );
    // That somebody is still there is said from time to time.
    assert!(told(&mut teller, &player, after(9000)).is_empty());
    assert_eq!(kinds(&told(&mut teller, &player, after(14_100))), ["at"]);
    // While the server is lost the TV stays as it is. Without a song it does not.
    player.news(News::Lost);
    assert!(told(&mut teller, &player, after(15_000)).is_empty());
    let mut nothing = at("stopped", "歌", 0.);
    nothing["now_playing"] = Value::Null;
    tell(&mut player, json!([nothing]));
    assert_eq!(kinds(&told(&mut teller, &player, after(16_000))), ["none"]);
}

#[test]
fn a_song_without_a_name_is_called_something_else_in_another_language() {
    let test = test();
    let mut player = lock(&test.player);
    let (mut teller, now) = (Teller::default(), Instant::now());
    let _ = told(&mut teller, &player, now);
    let mut english = || lang::with(lang::Lang::En, || teller.next(&player, now));
    assert!(english().is_empty(), "this one has a name");
    let mut nameless = at("playing", "", 65.);
    nameless["now_playing"]["three_line"]["line1"] = Value::Null;
    tell(&mut player, json!([nameless]));
    assert_eq!(told(&mut teller, &player, now)[0]["title"], "未知曲目");
    let again = lang::with(lang::Lang::En, || told(&mut teller, &player, now));
    assert_eq!(again[0]["title"], "Unknown Track");
}

#[test]
fn the_page_is_told_the_words_and_what_they_mean() {
    let test = test();
    let mut player = lock(&test.player);
    let (mut teller, now) = (Teller::default(), Instant::now());
    let first = told(&mut teller, &player, now);
    assert_eq!(
        first[2],
        json!({"t": "words", "lines": null}),
        "they are looked for"
    );
    let verse = Verse {
        at: 1200,
        text: "Slower".into(),
        sung: vec![(500, 6)],
        under: "慢一点".into(),
        roman: "su ro".into(),
        ruby: vec![(0, 1, "す".into())],
        right: true,
        by: By::One(1),
        behind: Some(Behind {
            from: 5,
            sung: vec![(200, 5), (700, 6)],
        }),
        lasts: 900,
        chorus: true,
    };
    let other = Verse {
        at: 5000,
        by: By::All,
        text: "All".into(),
        ..Verse::default()
    };
    let sheet = Sheet {
        verses: vec![verse, other],
        ..Sheet::default()
    };
    let song = player.sung().unwrap();
    player.learn(song.clone(), Words::Timed(Arc::new(sheet)));
    let mut line = json!({
        "at": 1200, "text": "Slower", "sung": [[500, 6]], "under": "慢一点", "ruby": [[0, 1, "す"]], "right": true, "by": 1,
        "behind": {"from": 5, "sung": [[200, 5], [700, 6]]}, "lasts": 900, "chorus": true,
    });
    let other = json!({"at": 5000, "text": "All", "by": -1});
    let words = told(&mut teller, &player, now);
    assert_eq!(
        words,
        [json!({"t": "words", "effects": true, "lines": [line, other]})]
    );
    player.set_look(Look {
        roman: true,
        ruby: false,
        duet: false,
        effects: false,
        ..Look::default()
    });
    line["roman"] = json!("su ro");
    let had = line.as_object_mut().unwrap();
    for gone in ["ruby", "right", "by", "behind", "lasts", "chorus"] {
        assert!(had.remove(gone).is_some(), "{gone}");
    }
    let other = json!({"at": 5000, "text": "All"});
    let words = told(&mut teller, &player, now);
    assert_eq!(words, [json!({"t": "words", "lines": [line, other]})]);
    player.set_look(Look {
        meaning: false,
        under_first: true,
        ..Look::default()
    });
    let turned = told(&mut teller, &player, now);
    assert_eq!(turned[0], json!({"t": "look", "big": true}));
    assert_eq!(turned[1]["lines"][0].get("under"), None);
    player.learn(song, Words::None);
    let none = told(&mut teller, &player, now);
    assert_eq!(none, [json!({"t": "words", "lines": []})]);
}

#[test]
fn the_cover_comes_large_in_parts_and_only_for_a_tv() {
    let test = test();
    let asked = || {
        let large = |input| match input {
            Input::Order(Order::Picture { key, side, ask }) => Some((key, side, ask)),
            _ => None,
        };
        test.orders.try_iter().filter_map(large).next()
    };
    assert_eq!(asked(), None);
    let mut player = lock(&test.player);
    player.screen(|s| s.wanted = Some(test.tv.clone()));
    let (key, side, ask) = asked().unwrap();
    assert_eq!(side, Side::Screen);
    let (mut teller, now) = (Teller::default(), Instant::now());
    let before = told(&mut teller, &player, now);
    assert!(!kinds(&before).contains(&"cover"), "it is waited for");
    let picture = [JPEG, &[7; 60_000]].concat();
    player.news(News::Picture {
        key,
        side,
        ask,
        picture: Some(picture.clone()),
    });
    let parts = told(&mut teller, &player, now);
    assert_eq!(kinds(&parts), ["part"; 3]);
    let whole: String = parts.iter().map(|p| p["text"].as_str().unwrap()).collect();
    let whole: Value = serde_json::from_str(&whole).unwrap();
    let data = format!("data:image/jpeg;base64,{}", crate::socket::base64(&picture));
    assert_eq!(whole, json!({"t": "cover", "data": data}));
    assert!(told(&mut teller, &player, now).is_empty());
    // The next song has none.
    let mut next = at("playing", "另一首", 0.);
    next["now_playing"]["image_key"] = Value::Null;
    tell(&mut player, json!([next]));
    let next = told(&mut teller, &player, now);
    assert_eq!(kinds(&next), ["song", "words", "cover", "at"]);
    assert_eq!(next[2]["data"], Value::Null);
    // It is over before the next one came, which is not taken for one that is asked for later.
    tell(&mut player, json!([at("playing", "歌", 0.)]));
    let (key, side, ask) = asked().unwrap();
    player.screen(|s| s.show(None));
    assert!(player.poster().is_none());
    player.screen(|s| s.wanted = Some(test.tv.clone()));
    let later = asked().unwrap().2;
    let mut came = |ask, picture: &[u8]| {
        let (key, picture) = (key.clone(), Some(picture.to_vec()));
        player.news(News::Picture {
            key,
            side,
            ask,
            picture,
        });
        player.poster().map(|p| p.map(|p| p.to_vec()))
    };
    assert_eq!(came(ask, b"old"), None);
    assert_eq!(came(later, b"new"), Some(Some(b"new".to_vec())));
}

#[test]
fn one_that_is_not_wanted_any_more_does_not_say_that_the_other_shows_it() {
    let tv = |id: &str| Tv {
        id: id.into(),
        name: id.into(),
        at: ([192, 0, 2, 7], 8009).into(),
    };
    let mut screens = Screens::default();
    screens.show(Some(tv("one")));
    screens.show(Some(tv("other")));
    screens.shows(&tv("one"), true);
    assert_eq!(screens.how, How::Opens);
    assert!(!screens.is_heard());
    screens.shows(&tv("other"), true);
    assert!(screens.how == How::Shows && screens.is_heard());
}

#[test]
fn a_tv_that_can_is_given_what_is_to_be_heard_and_tells_how_far_it_is() {
    let test = test();
    let sound = lock(&test.player).far();
    sound.place(true);
    test.show(true);
    let mut far = test.opened();
    far.1 = true;
    far.say("p1", SPACE, json!({"t": "hello", "id": 1, "sound": 1}));
    test.becomes(How::Shows);
    assert!(lock(&test.player).screens().is_heard());
    let id = sound.begin(None).unwrap();
    sound.give(id, 48000, &[[0.1; 2]; 20_000]);
    // What else there is to say comes in between.
    let next = |far: &mut Far, kinds: &[&str]| loop {
        let what = far.next(SPACE);
        if kinds.contains(&what["t"].as_str().unwrap()) {
            return what;
        }
    };
    loop {
        let drop = next(&mut far, &["drop", "pcm"]);
        assert_eq!(drop["t"], "drop");
        if drop["id"] == id {
            break;
        }
    }
    for _ in 0..3 {
        let piece = next(&mut far, &["drop", "pcm"]);
        assert_eq!((&piece["t"], &piece["id"]), (&json!("pcm"), &json!(id)));
    }
    let until = |is: &dyn Fn() -> bool| {
        let by = Instant::now() + Duration::from_secs(3);
        while !is() {
            assert!(Instant::now() < by);
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    let heard = |far: &mut Far, at: u32, mute: bool| {
        let heard = json!({"t": "heard", "id": id, "at": at, "mute": mute});
        far.say("p1", SPACE, heard);
    };
    heard(&mut far, 9000, true);
    until(&|| sound.heard(id).is_some_and(|h| h.frames == 9000));
    until(&|| lock(&test.player).screens().mute);
    heard(&mut far, 9500, false);
    until(&|| !lock(&test.player).screens().mute);
    // How loud it is is the TV's own, and only what is another is asked for.
    let status = |level: f64, kind: &str| {
        let open = json!([{"appId": APP, "transportId": "p1", "sessionId": "s of p1"}]);
        let volume = json!({"level": level, "muted": false, "controlType": kind});
        json!({"type": "RECEIVER_STATUS", "status": {"applications": open, "volume": volume}})
    };
    far.say(TV, RECEIVER, status(0.2, "attenuation"));
    until(&|| sound.volume() == Some((0.2, false)));
    sound.turn(0.3, false);
    let asked = |far: &mut Far| loop {
        let by = far.0.hear().unwrap().filter(|m| m.space == RECEIVER);
        if let Some(m) = by {
            return serde_json::from_str::<Value>(&m.text).unwrap();
        }
    };
    let louder = asked(&mut far);
    assert_eq!(
        (&louder["type"], &louder["volume"]),
        (&json!("SET_VOLUME"), &json!({"level": 0.3}))
    );
    // As it was, before it said that it is another.
    sound.turn(0.2, false);
    assert_eq!(asked(&mut far)["volume"], json!({"level": 0.2}));
    sound.turn(0.2, true);
    assert_eq!(asked(&mut far)["volume"], json!({"muted": true}));
    sound.turn(0.2, false);
    assert_eq!(asked(&mut far)["volume"], json!({"muted": false}));
    far.say(TV, RECEIVER, status(1.0, "fixed"));
    until(&|| sound.volume().is_none());
    // It is away for a moment, and then all is as it was.
    drop(far);
    until(&|| sound.heard(id).is_none());
    assert!(lock(&test.player).screens().is_heard());
}

fn control(what: &'static str) -> Order {
    let zone = "z1".into();
    Order::Control { zone, what }
}

fn seek(to: i32) -> Order {
    let zone = "z1".into();
    Order::Seek { zone, to }
}

/// One that allows these only.
fn may(state: &str, song: &str, all: &[&str]) -> Value {
    let mut zone = at(state, song, 65.);
    for name in ["play", "pause", "previous", "next", "seek"] {
        zone[format!("is_{name}_allowed")] = json!(all.contains(&name));
    }
    json!([zone])
}

#[test]
fn a_key_of_the_remote_does_what_can_be_done_with_what_the_tv_shows() {
    let test = test();
    let mut player = lock(&test.player);
    let all = ["play", "pause", "next", "prev"];
    let press = |player: &Player| {
        for what in all {
            key(player, &json!({"t": "key", "do": what}));
        }
        test.pressed()
    };
    tell(
        &mut player,
        may("playing", "歌", &["pause", "next", "previous"]),
    );
    let three = ["pause", "next", "previous"].map(control);
    assert_eq!(press(&player), three, "it plays already");
    tell(&mut player, may("paused", "歌", &["play", "next"]));
    assert_eq!(press(&player), ["play", "next"].map(control));
    // A stream can only be stopped.
    tell(&mut player, may("playing", "歌", &[]));
    assert_eq!(press(&player), [control("stop")]);
    tell(&mut player, may("stopped", "歌", &[]));
    assert_eq!(press(&player), []);
    let to = json!({"t": "key", "do": "seek", "song": player.song(), "to": 9000});
    key(&player, &to);
    assert_eq!(test.pressed(), [], "it cannot be put anywhere");
    tell(&mut player, may("playing", "歌", &["seek", "next"]));
    key(&player, &to);
    assert_eq!(test.pressed(), [seek(9)]);
    player.news(News::Lost);
    key(&player, &to);
    assert_eq!(press(&player), []);
}

#[test]
fn the_remote_puts_the_song_it_was_pressed_for_to_a_place_within_it() {
    let test = test();
    let mut player = lock(&test.player);
    tell(&mut player, may("playing", "歌", &["seek"]));
    let song = player.song();
    let to = |player: &Player, song: Value, to: Value| {
        key(
            player,
            &json!({"t": "key", "do": "seek", "song": song, "to": to}),
        );
        test.pressed()
    };
    for (ms, seconds) in [
        (json!(70_499), 70),
        (json!(70_500), 71),
        (json!(1499.6), 1),
        (json!(-5000), 0),
        (json!(200_400), 200),
        (json!(1e300), 200),
    ] {
        assert_eq!(
            to(&player, json!(song), ms.clone()),
            [seek(seconds)],
            "{ms}"
        );
    }
    for (of, ms) in [
        (json!(song), json!(null)),
        (json!(song), json!("9000")),
        (json!(null), json!(9000)),
        (json!(-1), json!(9000)),
        (json!([song]), json!({"ms": 9000})),
    ] {
        assert_eq!(to(&player, of, ms), []);
    }
    for what in [json!({"t": "key"}), json!({"do": 3}), json!({"do": "stop"})] {
        key(&player, &what);
        assert_eq!(test.pressed(), [], "{what}");
    }
    // The next one began before it came.
    tell(&mut player, may("playing", "另一首", &["seek"]));
    assert_eq!(to(&player, json!(song), json!(9000)), []);
    let song = json!(player.song());
    assert_eq!(to(&player, song.clone(), json!(9000)), [seek(9)]);
    // A stream has no end, and no places.
    let mut stream = may("playing", "另一首", &["seek"]);
    stream[0]["now_playing"]["length"] = Value::Null;
    tell(&mut player, stream);
    assert_eq!(to(&player, json!(player.song()), json!(9000)), []);
}

#[test]
fn only_the_page_that_listens_has_keys() {
    let test = test();
    test.show(true);
    let mut far = test.opened();
    let press = |far: &mut Far, from: &str, space: &str, what: &str| {
        far.say(from, space, json!({"t": "key", "do": what}));
    };
    // It did not say yet that it listens.
    press(&mut far, "p1", SPACE, "pause");
    far.listens(1);
    test.becomes(How::Shows);
    press(&mut far, "p2", SPACE, "pause");
    press(&mut far, TV, SPACE, "pause");
    press(&mut far, "p1", RECEIVER, "pause");
    // Only to be looked at.
    let pressed = json!({"t": "pressed", "by": "key", "what": "MediaPause", "code": 19});
    far.say("p1", SPACE, pressed);
    press(&mut far, "p1", SPACE, "prev");
    let by = Instant::now() + Duration::from_secs(3);
    let mut all = Vec::new();
    while all.is_empty() {
        assert!(Instant::now() < by);
        std::thread::sleep(Duration::from_millis(10));
        all = test.pressed();
    }
    assert_eq!(all, [control("previous")]);
}
