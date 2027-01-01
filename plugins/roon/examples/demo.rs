//! The window with a Roon Server that is part of this program, for work on it and for the pictures in the store. Nothing
//! is played: `cargo run -p roon --example demo -- [light|dark|light-panel|dark-panel] [state] [search]`. The state is one of
//! `playing`, `paused`, `nothing`, `group`, `radio`, `choose`, `waiting`, `words`, `foreign`, `foreign-alone`, `duet` (two sing in Japanese), `plain`, `youtube` (a wide picture),
//! `youtube-song` (a square one), `youtube-nobody` (nobody is signed in), `youtube-lists` (the lists a song can go to, once the button for that was pressed in the first eight seconds), `youtube-tv` (heard on a TV), `youtube-ad` (an ad before the song), `youtube-ad-waits` (which cannot be skipped yet), `youtube-wrong` (it could not be played), `here-silent`, `here-known`, `here-on` (this computer as a speaker). With `-panel` it is as it is in FinalTools'
//! panel, on a ground of its own. Nothing is asked on the internet: the words are made up too. Only with `real` and
//! `real-compat` YouTube is the real one, without a sound, with what it keeps in the folder after the search.
//!
//! Started by FinalTools as a plug-in, with a `demo.txt` in its data folder, it is only the strip over the input box, of the
//! state in that file. `steps` is one whose volume goes by steps. `classic` is the strip as it was up to 0.7. `youtube` is
//! what plays from there four seconds later, with lists that it can go to.
//!
//! With `FT_PLUGIN_LANGUAGE=en` it is in English, and so is what is made up.

#[path = "../tests/core/mod.rs"]
mod core;

use core::library::{Library, Song};
use core::{Core, Guest, ID, TOKEN};
use ft_plugin_guest::core::strip::Act;
use ft_plugin_run::shots::sample;
use lang::{tr, Lang};
use roon::app::{ask, run_alone, Ask};
use roon::away::Times;
use roon::here::Standing as Here;
use roon::kept::{Kept, Source};
use roon::link::News;
use roon::lyrics::sheet::{Behind, By, Sheet, Site, Verse};
use roon::lyrics::Words;
use roon::moo::Message;
use roon::tube::{Ad, Added, Lists, Own, Plan, Saving, Standing, Went, Who, OUTPUT};
use roon::zones::Zones;
use roon::{Begin, Engine};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const WORDS: [&str; 14] = [
    "月光落在木头的栈桥",
    "灯塔数着晚归的船",
    "你把外套搭在栏杆上",
    "说海风比昨天要暖",
    "",
    "浪花写了又擦掉的名字",
    "我用整个夏天来念",
    "等潮水退到很远很远",
    "沙滩就露出旧的照片",
    "",
    "慢一点，再慢一点",
    "让这首歌走到天亮之前",
    "月光码头没有终点",
    "只有下一班渡轮的汽笛声，隔着雾慢慢靠近我们的岸边",
];
const WORDS_EN: [&str; 14] = [
    "Moonlight on the wooden pier",
    "The lighthouse counts the late boats in",
    "You hung your coat across the rail",
    "And said the wind was warmer now",
    "",
    "The waves keep writing out a name",
    "I spent all summer learning how to say",
    "And when the tide goes out so far",
    "The sand gives back an old photograph",
    "",
    "Slower now, a little slower",
    "Let this song walk until daybreak",
    "There is no end to Moonlit Pier",
    "Only the horn of the next ferry, coming slowly through the fog to where we stand",
];
/// The same for who does not read them.
const FOREIGN: [(&str, &str); 8] = [
    ("Moonlight on the wooden pier", "月光落在木头的栈桥"),
    (
        "The lighthouse counts the ships that come home late",
        "灯塔数着晚归的船",
    ),
    ("You left your coat across the rail", "你把外套搭在栏杆上"),
    ("", ""),
    (
        "A wave wrote down a name and washed it off again",
        "浪花写了一个名字，又把它擦掉",
    ),
    (
        "Let this song walk until the morning",
        "让这首歌走到天亮之前",
    ),
    ("Slower, a little slower", "慢一点，再慢一点"),
    (
        "And only the horn of the next ferry is coming slowly through the fog to where we stand",
        "只有下一班渡轮的汽笛声，隔着雾慢慢靠近我们的岸边",
    ),
];

/// Two who sing: how it is read, in Latin letters, and what it means. In the text `[灯|あか]` is read so, `>` is who
/// sings opposite, `*` is sung by both, and what is in brackets by others behind it.
const DUET: [(&str, &str, &str); 8] = [
    ("[夜|よる]の[波止場|はとば]に[灯|あか]りがともる", "yoru no hatoba ni akari ga tomoru", "夜里的码头亮起了灯"),
    ("[船|ふね]を[数|かぞ]える[声|こえ]がする", "fune o kazoeru koe ga suru", "听得见数船的声音"),
    (">[私|わたし][達|たち]はまだ[帰|かえ]らない", "watashitachi wa mada kaeranai", "我们还不回去"),
    (">[潮風|しおかぜ]に、「[待|ま]って」と[言|い]う", "shiokaze ni matte to iu", "对着海风说「等一等」"),
    ("", "", ""),
    ("*ゆっくり、もう[少|すこ]しゆっくり (Slowly)", "yukkuri mou sukoshi yukkuri", "慢一点，再慢一点"),
    ("[霧|きり]の[向|む]こうから[次|つぎ]の[船|ふね]の[汽笛|きてき]が[近|ちか]づいてくるのを[二人|ふたり]で[聞|き]いていた", "kiri no mukou kara tsugi no fune no kiteki ga chikazuite kuru no o futari de kiite ita", "两个人听着下一班船的汽笛，从雾的那一边慢慢靠近"),
    (">Let this song walk until the [朝|あさ]", "", "让这首歌走到早晨"),
];

const SONGS: [Song; 10] = [
    ("月光码头", "林夜", "潮汐以后", 254, "1"),
    ("潮汐以后", "林夜", "潮汐以后", 231, "1"),
    ("橙色海面", "南岸乐队", "日落电台", 198, "2"),
    ("绿洲", "陈默 / 弦乐四重奏", "同心圆", 312, "3"),
    ("三个形状", "白纸合奏团", "纸上建筑", 276, "4"),
    ("末班渡轮", "林夜", "潮汐以后", 243, "1"),
    ("潮汐表", "南岸乐队", "日落电台", 222, "2"),
    ("海闊天空的下午", "陳默", "在潮汐之間", 178, "3"),
    ("海阔天空", "白纸合奏团", "纸上建筑", 308, "4"),
    ("同心圆", "陈默 / 弦乐四重奏", "同心圆", 380, "3"),
];
const SONGS_EN: [Song; 10] = [
    ("Moonlit Pier", "Wren Halloway", "After the Tide", 254, "1"),
    (
        "After the Tide",
        "Wren Halloway",
        "After the Tide",
        231,
        "1",
    ),
    (
        "Tangerine Sea",
        "The Ferry Street Five",
        "Sundown Radio",
        198,
        "2",
    ),
    (
        "Green Hollow",
        "Odette Marsh / Linden Quartet",
        "Concentric",
        312,
        "3",
    ),
    (
        "Three Shapes",
        "White Paper Ensemble",
        "Paper Buildings",
        276,
        "4",
    ),
    (
        "Last Ferry Out",
        "Wren Halloway",
        "After the Tide",
        243,
        "1",
    ),
    (
        "Tide Table",
        "The Ferry Street Five",
        "Sundown Radio",
        222,
        "2",
    ),
    (
        "An Afternoon of Open Sky",
        "Odette Marsh",
        "Between Two Tides",
        178,
        "3",
    ),
    (
        "Open Sky, Folded Twice",
        "White Paper Ensemble",
        "Paper Buildings",
        308,
        "4",
    ),
    (
        "Concentric",
        "Odette Marsh / Linden Quartet",
        "Concentric",
        380,
        "3",
    ),
];

const OWN: [(&str, &str, &str); 8] = [
    ("赞过的音乐", "自动播放列表", "1"),
    ("夜里听", "32 首", "3"),
    ("开车去海边", "58 首", "2"),
    ("写代码的时候", "120 首", "4"),
    ("粤语老歌", "46 首", "3"),
    ("下雨天", "21 首", "1"),
    ("周末早晨", "35 首", "2"),
    ("跑步 170 拍", "40 首", "4"),
];
const OWN_EN: [(&str, &str, &str); 8] = [
    ("Liked Music", "Auto playlist", "1"),
    ("Late Night", "32 songs", "3"),
    ("Drive to the Coast", "58 songs", "2"),
    ("Writing Code", "120 songs", "4"),
    ("Old Favorites", "46 songs", "3"),
    ("Rainy Days", "21 songs", "1"),
    ("Weekend Mornings", "35 songs", "2"),
    ("Running at 170", "40 songs", "4"),
];

/// What is made up, in the language in use.
fn words() -> [&'static str; 14] {
    in_use(WORDS, WORDS_EN)
}

fn songs() -> [Song; 10] {
    in_use(SONGS, SONGS_EN)
}

fn own() -> [(&'static str, &'static str, &'static str); 8] {
    in_use(OWN, OWN_EN)
}

fn in_use<T>(zh: T, en: T) -> T {
    match lang::current() {
        Lang::Zh => zh,
        Lang::En => en,
    }
}

fn lines(song: &Song) -> Value {
    json!({"line1": song.0, "line2": song.1, "line3": song.2})
}

fn playing(song: &Song, at: u32) -> Value {
    json!({
        "seek_position": at, "length": song.3, "image_key": song.4, "three_line": lines(song),
    })
}

/// The speaker of the zone with this number.
fn speaker(n: usize, zone: &str) -> String {
    match lang::current() {
        Lang::Zh => format!("{zone}音箱"),
        Lang::En => [
            "Shelf Speakers",
            "Counter Speaker",
            "Bedside Speaker",
            "Desk Speakers",
        ][n]
            .into(),
    }
}

fn zone(n: usize, name: &str, state: &str, song: Option<usize>) -> Value {
    let volume = json!({
        "type": "number", "min": 0, "max": 100, "value": 42 - 6 * n, "step": 1, "is_muted": false,
    });
    let mut zone = json!({
        "zone_id": format!("z{n}"), "display_name": name, "state": state,
        "is_previous_allowed": song.is_some(), "is_next_allowed": song.is_some(), "is_pause_allowed": state == "playing",
        "is_play_allowed": song.is_some() && state != "playing", "is_seek_allowed": song.is_some(),
        "queue_items_remaining": if song.is_some() { songs().len() } else { 0 },
        "settings": {"shuffle": false, "loop": "disabled", "auto_radio": true},
        "outputs": [{
            "output_id": format!("o{n}"), "display_name": speaker(n, name), "volume": volume,
            "can_group_with_output_ids": ["o0", "o1", "o2"],
        }],
    });
    if let Some(song) = song.map(|s| songs()[s]) {
        zone["now_playing"] = playing(&song, 97);
    }
    zone
}

/// What YouTube says when it plays the first song, of which there is a wide picture or only a cover, here or on a TV.
fn tube(wide: bool, signed: bool, tv: bool) -> [News; 3] {
    let tvs = [
        (1, tr!("小米 电视", "Living Room TV").to_string()),
        (2, tr!("卧室 电视", "Bedroom TV").to_string()),
    ];
    let place = if tv {
        &tvs[0].1
    } else {
        tr!("这台电脑", "This PC")
    };
    let mut zone = zone(0, place, "playing", Some(0));
    zone["zone_id"] = json!(OUTPUT);
    zone["outputs"][0]["output_id"] = json!(OUTPUT);
    zone["outputs"][0]["display_name"] = json!(place);
    if wide {
        zone["now_playing"]["image_key"] = json!("wide");
    }
    let mut zones = Zones::default();
    zones.hear("Subscribed", &json!({"zones": [zone]}));
    let (source, output) = (Source::YouTube, Some(OUTPUT.to_string()));
    let standing = Standing {
        signed,
        who: signed.then(|| Who {
            name: tr!("林夜", "Wren Halloway").into(),
            image: Some("4".into()),
            plan: Some(Plan::Lite),
        }),
        tv: tv.then_some(1),
        tvs: if tv { tvs.into() } else { vec![] },
        ..Standing::default()
    };
    [
        News::Source { source, output },
        News::Tube(standing),
        News::Zones(zones),
    ]
}

fn zones(state: &str) -> Value {
    let others = |first: Value| {
        json!([
            first,
            zone(1, tr!("厨房", "Kitchen"), "stopped", None),
            zone(3, tr!("书房", "Office"), "playing", Some(3))
        ])
    };
    match state {
        "paused" => others(zone(0, tr!("客厅", "Living Room"), "paused", Some(0))),
        "nothing" => others(zone(0, tr!("客厅", "Living Room"), "stopped", None)),
        "choose" => json!([
            zone(0, tr!("客厅", "Living Room"), "paused", Some(0)),
            zone(1, tr!("厨房", "Kitchen"), "stopped", None),
            zone(3, tr!("书房", "Office"), "paused", Some(3))
        ]),
        "steps" => {
            let mut steps = zone(0, tr!("客厅", "Living Room"), "playing", Some(0));
            steps["outputs"][0]["volume"] = json!({"type": "incremental", "is_muted": false});
            others(steps)
        }
        "group" => {
            let mut group = zone(0, tr!("客厅", "Living Room"), "playing", Some(0));
            group["display_name"] = json!(tr!("客厅 + 1", "Living Room + 1"));
            let other = zone(2, tr!("卧室", "Bedroom"), "playing", None)["outputs"][0].clone();
            group["outputs"].as_array_mut().unwrap().push(other);
            others(group)
        }
        "radio" => {
            let mut radio = zone(0, tr!("客厅", "Living Room"), "playing", Some(2));
            radio["now_playing"]["length"] = Value::Null;
            (radio["is_pause_allowed"], radio["is_seek_allowed"]) = (json!(false), json!(false));
            others(radio)
        }
        _ => others(zone(0, tr!("客厅", "Living Room"), "playing", Some(0))),
    }
}

/// No larger than `side`, as a server gives it.
fn fitted(picture: &[u8], side: u32) -> Vec<u8> {
    let whole = image::load_from_memory(picture).unwrap();
    if whole.width().max(whole.height()) <= side {
        return picture.into();
    }
    let small = whole.resize(side, side, image::imageops::FilterType::Triangle);
    let mut out = std::io::Cursor::new(vec![]);
    small.write_to(&mut out, image::ImageFormat::Jpeg).unwrap();
    out.into_inner()
}

struct Server {
    guest: Guest,
    library: Library,
    zones: Value,
    told: Option<Message>,
}

impl Server {
    /// Something of the first zone is another now.
    fn change(&mut self, how: impl FnOnce(&mut Value)) {
        how(&mut self.zones[0]);
        self.changed(0);
    }

    fn changed(&mut self, zone: usize) {
        if let Some(told) = &self.told {
            let changed = json!({"zones_changed": [self.zones[zone]]});
            self.guest.go_on(told, "Changed", changed);
        }
    }

    /// The same of the volume of the output that `body` names.
    fn change_volume(&mut self, body: &Value, name: &str, to: Value) {
        for zone in 0..self.zones.as_array().map_or(0, Vec::len) {
            let outputs = self.zones[zone]["outputs"].as_array_mut();
            let output = outputs
                .into_iter()
                .flatten()
                .find(|o| o["output_id"] == body["output_id"]);
            if let Some(output) = output {
                output["volume"][name] = to;
                return self.changed(zone);
            }
        }
    }

    fn work(&mut self) {
        while let Some(request) = self.guest.next() {
            let body = request.json().clone();
            let done = |s: &mut Server| s.guest.complete(&request, "Success", None);
            match request.name.rsplit('/').next().unwrap_or_default() {
                "subscribe_zones" => {
                    let zones = json!({"zones": self.zones});
                    self.guest.go_on(&request, "Subscribed", zones);
                    self.told = Some(request);
                }
                "subscribe_queue" => {
                    let item = |(n, s): (usize, &Song)| json!({"queue_item_id": n, "length": s.3, "image_key": s.4, "three_line": lines(s)});
                    let empty = self.zones[0].get("now_playing").is_none();
                    let few = if empty { 0 } else { songs().len() };
                    let items: Vec<Value> =
                        songs().iter().take(few).enumerate().map(item).collect();
                    self.guest
                        .go_on(&request, "Subscribed", json!({"items": items}));
                }
                "get_image" => {
                    let key = body["image_key"].as_str().unwrap_or_default();
                    let side = body["width"].as_u64().unwrap_or(512) as u32;
                    let picture = fitted(&sample(&format!("cover-{key}.jpg")), side);
                    self.guest.picture(&request, &picture);
                }
                method @ ("browse" | "load") => match self.library.answer(method, &body) {
                    Some(answer) => self.guest.complete(&request, "Success", Some(answer)),
                    None => self.guest.complete(&request, "InvalidItemKey", None),
                },
                "control" => {
                    done(self);
                    let what = body["control"].clone();
                    self.change(|zone| {
                        let plays = zone["state"] != "playing" && what != "stop";
                        if what != "next" && what != "previous" {
                            zone["state"] = json!(if plays { "playing" } else { "paused" });
                            zone["is_pause_allowed"] = json!(plays);
                            zone["is_play_allowed"] = json!(!plays);
                        } else if zone.get("now_playing").is_some() {
                            // The song after the one that plays, or before it.
                            let now = &zone["now_playing"]["three_line"];
                            let at = songs().iter().position(|s| lines(s) == *now).unwrap_or(0);
                            let by = if what == "next" { 1 } else { songs().len() - 1 };
                            zone["now_playing"] = playing(&songs()[(at + by) % songs().len()], 0);
                        }
                    });
                }
                "seek" => {
                    done(self);
                    self.change(|z| z["now_playing"]["seek_position"] = body["seconds"].clone());
                }
                "change_volume" => {
                    done(self);
                    self.change_volume(&body, "value", body["value"].clone());
                }
                "mute" => {
                    done(self);
                    let muted = json!(body["how"] == "mute");
                    self.change_volume(&body, "is_muted", muted);
                }
                "change_settings" => {
                    done(self);
                    self.change(|zone| {
                        for name in ["shuffle", "loop", "auto_radio"] {
                            if let Some(to) = body.get(name) {
                                zone["settings"][name] = to.clone();
                            }
                        }
                    });
                }
                _ => done(self),
            }
        }
    }
}

/// Its words again and again, whatever else is found for the song.
fn sing(player: &Mutex<roon::player::Player>, words: &Words) {
    let mut player = player.lock().unwrap();
    if let Some(song) = player.sung().filter(|_| player.words() != Some(words)) {
        player.learn(song, words.clone());
    }
}

/// A line of [`DUET`].
fn read(line: &str) -> Verse {
    let mut verse = Verse {
        right: line.starts_with('>'),
        by: match line.chars().next() {
            Some('>') => By::One(1),
            Some('*') => By::All,
            _ => By::One(0),
        },
        chorus: line.starts_with('*'),
        ..Verse::default()
    };
    let mut rest = line.trim_start_matches(['>', '*']);
    let count = |text: &str| text.chars().count() as u16;
    while let Some((before, (inside, after))) = rest
        .split_once('[')
        .and_then(|(before, more)| Some((before, more.split_once(']')?)))
    {
        let (own, how) = inside.split_once('|').unwrap_or((inside, ""));
        verse.text += before;
        let from = count(&verse.text);
        verse.text += own;
        verse.ruby.push((from, count(&verse.text), how.into()));
        rest = after;
    }
    verse.text += rest;
    verse
}

/// The words of a state, each letter sung after the one before it.
fn timed(state: &str) -> Words {
    let plain = |text: &str, under: &str| Verse {
        text: text.into(),
        under: under.into(),
        ..Verse::default()
    };
    let lines: Vec<Verse> = match state {
        "duet" => {
            let line = |(text, roman, under): &(&str, &str, &str)| Verse {
                roman: roman.to_string(),
                under: under.to_string(),
                ..read(text)
            };
            DUET.iter().map(line).collect()
        }
        // Nobody has said what it means.
        "foreign-alone" => FOREIGN.iter().map(|w| plain(w.0, "")).collect(),
        "foreign" => FOREIGN.iter().map(|w| plain(w.0, w.1)).collect(),
        _ => words().iter().map(|w| plain(w, "")).collect(),
    };
    let verse = |(n, verse): (usize, Verse)| {
        let all = verse.text.chars().count() as u32;
        let sung = |k: u32| (300 + k * 4_600 / all, k as u16);
        let from = verse.text.chars().position(|c| c == '(');
        let behind = from.filter(|_| state == "duet").map(|from| Behind {
            from: from as u16,
            sung: vec![(2_000, from as u16), (4_600, all as u16)],
        });
        Verse {
            at: n as u32 * 6000 + 60_000,
            sung: (0..=all).filter(|_| all > 0).map(sung).collect(),
            behind,
            lasts: if all > 0 { 4_900 } else { 0 },
            ..verse
        }
    };
    let lines = lines.into_iter().enumerate().map(verse).collect();
    Words::Timed(Sheet::new(lines, Site::Amll).into())
}

fn serve(core: Core, state: String) {
    std::thread::spawn(move || loop {
        let (mut guest, register) = core.guest();
        if state == "waiting" {
            while guest.next().is_some() {}
            continue;
        }
        guest.registered(&register);
        let mut library = Library::new(&songs());
        library.own = own().into();
        let mut server = Server {
            guest,
            library,
            zones: zones(&state),
            told: None,
        };
        server.work();
    });
}

/// The lists that the first song can go to.
fn saving(ask: u64) -> Box<Saving> {
    let one = |(n, (name, _, cover)): (usize, &(&str, &str, &str))| Own {
        id: n.to_string(),
        title: name.to_string(),
        image: Some(cover.to_string()),
        has: n == 1,
    };
    let lists = Lists::There(Arc::new(own().iter().enumerate().map(one).collect()));
    let title = String::from(songs()[0].0).into();
    let went = Went::No;
    Box::new(Saving {
        ask,
        title,
        lists,
        went,
    })
}

/// The strip alone, in FinalTools.
struct OnStrip(Arc<Mutex<Engine>>);

impl Default for OnStrip {
    fn default() -> OnStrip {
        let folder = std::env::current_dir().unwrap();
        let state = std::fs::read_to_string(folder.join("demo.txt")).unwrap();
        let (state, core) = (state.trim().to_string(), Core::new());
        let mut kept = Kept {
            server: Some(ID.into()),
            at: Some(core.at()),
            tokens: [(ID.into(), TOKEN.into())].into(),
            output: Some("o0".into()),
            ..Kept::default()
        };
        kept.look.lyrics = true;
        kept.look.classic = state.starts_with("classic");
        roon::kept::Store::new(folder.clone()).write(&kept);
        let sung = state.clone();
        // FinalTools says the language before any of it is asked for.
        let words = move || match sung.as_str() {
            "plain" => Words::Plain(vec![words()[0].into()].into()),
            "wordless" => Words::None,
            state => timed(state),
        };
        let mut plays = state == "youtube";
        serve(core, state);
        let engine = Arc::new(Mutex::new(Engine::new(folder, Times::default())));
        let own = engine.clone();
        std::thread::spawn(move || {
            let began = Instant::now();
            let mut said = None;
            loop {
                std::thread::sleep(Duration::from_millis(100));
                if let Some(player) = own.lock().unwrap().player() {
                    // It goes there from the server, once that is found.
                    if began.elapsed() > Duration::from_secs(4) {
                        for news in std::mem::take(&mut plays)
                            .then(|| tube(true, true, false))
                            .into_iter()
                            .flatten()
                        {
                            player.lock().unwrap().news(news);
                        }
                    }
                    sing(&player, said.get_or_insert_with(&words));
                }
            }
        });
        OnStrip(engine)
    }
}

impl ft_plugin_guest::Plugin for OnStrip {
    fn started(&mut self, host: &mut ft_plugin_guest::Host) {
        lang::told(&host.language());
        self.0.lock().unwrap().stay(host.remote());
    }

    fn strip(&mut self, act: Act, _: &mut ft_plugin_guest::Host) {
        let engine = self.0.lock().unwrap();
        engine.strip(&act);
        let Some(player) = engine.player() else {
            return;
        };
        let mut player = player.lock().unwrap();
        // Nobody else answers for YouTube here.
        let (Some(mut now), Act::Pressed { button }) = (player.tube(), act) else {
            return;
        };
        match button.as_str() {
            "heart" => now.loved = !now.loved,
            "save" => now.saving = Some(saving(now.saving.map_or(1, |s| s.ask + 1))),
            into => {
                let Some(saving) = &mut now.saving else {
                    return;
                };
                let Lists::There(lists) = &mut saving.lists else {
                    return;
                };
                let mut lists = Arc::make_mut(lists).iter_mut();
                let Some(list) = lists.find(|l| into == format!("into-{}", l.id)) else {
                    return;
                };
                list.has = true;
                saving.went = Went::In(list.title.clone(), Added::Yes);
            }
        }
        player.news(News::Tube(now));
    }

    fn handle(
        &mut self,
        _: ft_plugin_guest::core::protocol::ToPlugin,
        _: &[u8],
        _: &mut ft_plugin_guest::Host,
    ) {
    }
}

fn main() {
    lang::inherit();
    if std::path::Path::new("demo.txt").exists() {
        ft_plugin_guest::run::<OnStrip>();
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |n: usize| args.get(n).map(String::as_str);
    let (dark, state) = (
        arg(0).is_some_and(|a| a.starts_with("dark")),
        arg(1).unwrap_or("playing").to_string(),
    );
    let hosted = arg(0).is_some_and(|a| a.ends_with("-panel"));
    let core = Core::new();
    let mut kept = Kept {
        server: Some(ID.into()),
        at: Some(core.at()),
        tokens: [(ID.into(), TOKEN.into())].into(),
        output: (state != "choose").then(|| "o0".into()),
        ..Kept::default()
    };
    if state == "waiting" {
        kept.tokens.clear();
    }
    let real = state.starts_with("real");
    if real {
        kept.source = Source::YouTube;
        kept.tube.compat = state == "real-compat";
        kept.tube.film = true;
        kept.tube.muted = true;
    }
    let words = match state.as_str() {
        "words" | "youtube" | "youtube-tv" | "youtube-ad" | "youtube-ad-waits"
        | "youtube-wrong" | "youtube-song" | "youtube-nobody" | "foreign" | "foreign-alone"
        | "duet" => Some(timed(&state)),
        "plain" => {
            let lines = words().into_iter().map(String::from);
            Some(Words::Plain(lines.collect::<Vec<_>>().into()))
        }
        _ => None,
    };
    kept.look.lyrics = words.is_some();
    kept.look.roman = state == "duet";
    let here = match state.as_str() {
        "here-silent" => Some(Here::Silent),
        "here-known" => Some(Here::Known),
        "here-on" => Some(Here::On),
        _ => None,
    };
    let mut tube = match state.as_str() {
        "youtube" => Some(tube(true, true, false)),
        "youtube-tv" => Some(tube(true, true, true)),
        "youtube-ad" | "youtube-ad-waits" => {
            let mut news = tube(false, true, false);
            if let News::Tube(now) = &mut news[1] {
                now.compat = true;
                now.ad = Some(Ad {
                    skips: state == "youtube-ad",
                    waits: (state == "youtube-ad-waits").then_some(5),
                    left: Some(20),
                    nth: Some((1, 2)),
                });
            }
            Some(news)
        }
        "youtube-wrong" => {
            let mut news = tube(false, true, false);
            if let News::Tube(now) = &mut news[1] {
                now.trouble = Some(roon::tube::Why::NoProgram);
            }
            Some(news)
        }
        "youtube-song" => Some(tube(false, true, false)),
        "youtube-nobody" => Some(tube(false, false, false)),
        "youtube-lists" => Some(tube(true, true, false)),
        _ => None,
    };
    let lists = (state == "youtube-lists").then(|| {
        let [_, News::Tube(mut now), _] = crate::tube(true, true, false) else {
            unreachable!()
        };
        now.saving = Some(saving(1));
        now
    });
    serve(core, state);
    // Not one from before: what is kept there is of a server that is gone, and then the network is asked for others.
    let folder = match arg(3).filter(|_| real) {
        Some(own) => own.into(),
        None => std::env::temp_dir().join(format!("roon-demo-{}", std::process::id())),
    };
    if !real {
        let _ = std::fs::remove_dir_all(&folder);
    }
    std::fs::create_dir_all(&folder).unwrap();
    let begin = Begin {
        kept,
        keeps: false,
        hosted,
        remote: ft_plugin_guest::Host::default().remote(),
    };
    let engine = Arc::new(Mutex::new(Engine::new(folder.clone(), Times::default())));
    let own = engine.clone();
    std::thread::spawn(move || {
        // It goes there from the server, for the way to be seen.
        while tube.is_some() {
            std::thread::sleep(Duration::from_secs(4));
            let Some(player) = own.lock().unwrap().player() else {
                continue;
            };
            for news in tube.take().into_iter().flatten() {
                player.lock().unwrap().news(news);
            }
        }
        if let Some(lists) = lists {
            std::thread::sleep(Duration::from_secs(4));
            if let Some(player) = own.lock().unwrap().player() {
                player.lock().unwrap().news(News::Tube(lists));
            }
        }
        if here.is_some() {
            std::thread::sleep(Duration::from_secs(2));
            if let Some(player) = own.lock().unwrap().player() {
                player.lock().unwrap().news(News::Here(here));
            }
        }
        while let Some(words) = &words {
            std::thread::sleep(Duration::from_millis(200));
            let Some(player) = own.lock().unwrap().player() else {
                continue;
            };
            let mut player = player.lock().unwrap();
            // In FinalTools there is a strip, and the menu has the choice of it.
            if hosted {
                player.want_covers();
            }
            let sung = player.sung().filter(|_| player.words().is_none());
            if let Some(song) = sung {
                player.learn(song, words.clone());
            }
        }
    });
    if real {
        // Each line is what is typed next.
        std::thread::spawn(|| {
            let lines = std::io::stdin().lines().map_while(Result::ok);
            lines.for_each(|l| ask(Ask::Search(l)));
        });
    }
    let search = arg(2).filter(|s| !s.is_empty());
    run_alone(engine, begin, dark, search.map(Into::into));
    if !real {
        let _ = std::fs::remove_dir_all(&folder);
    }
}
