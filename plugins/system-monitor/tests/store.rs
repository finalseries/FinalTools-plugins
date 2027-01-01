//! The store's pictures (`docs/store.md`): the pages as they are, of a computer, programs, connections and a history that are
//! all made up, so that nobody's are in them. On a desktop nobody uses, at 1280 by 760:
//!
//!   set SM_SHOTS=plugins/system-monitor/store
//!   cargo test -p system-monitor --features trial --test store -- --ignored the_pages_are_shown
//!
//! The pictures of the English interface are `<page>-en.png`. For them, before the same command:
//!
//!   set FT_PLUGIN_LANGUAGE=en
//!
//! The windows come up where the command is run. To keep them off the screen in use, it is started on another desktop
//! (`STARTUPINFO.lpDesktop`).
#![cfg(all(windows, feature = "trial"))]

mod made;
mod person;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use lang::{Lang, Text};
use made::seen::{data, opened, t};
use made::{Computer, HOUR};
use person::{pause, Person, Place};
use serde_json::{json, Value};
use system_monitor::history::device::{Is, Keys};
use system_monitor::history::segment::{About, Segment};
use system_monitor::history::{shelf, Cell, Kind};
use system_monitor::metrics::outside::{Outside, LONG as LETTERS};
use system_monitor::startup::switch::{off, BINARY};
use system_monitor::startup::sys::{Roots, TEXT};
use system_monitor::startup::{Key, Origin};
use system_monitor::words;

struct Program {
    file: &'static str,
    title: Text,
    said: Text,
    /// How many of it there are, and what they take together: of all processors, in MB, in MB a second, of the card,
    /// in MB a second of the network, and in MB of the card's memory.
    count: u32,
    takes: [f64; 6],
}

const fn program(
    file: &'static str,
    title: Text,
    said: Text,
    count: u32,
    takes: [f64; 6],
) -> Program {
    Program {
        file,
        title,
        said,
        count,
        takes,
    }
}

const PROGRAMS: [Program; 14] = [
    program(
        r"Cutter\Cutter.exe",
        Text::new("海边的一天.cut", "A Day by the Sea.cut"),
        Text::new("剪辑台", "Cutting Room"),
        1,
        [0.164, 2860., 48., 0.34, 0.2, 2150.],
    ),
    program(
        r"Harbor\Harbor.exe",
        Text::new("旅行攻略 - 港湾浏览器", "Travel Guide - Harbor Browser"),
        Text::new("港湾浏览器", "Harbor Browser"),
        6,
        [0.068, 1940., 3.2, 0.07, 4.6, 420.],
    ),
    program(
        r"Forge\Forge.exe",
        Text::same(""),
        Text::new("编译工具", "Forge Build Tools"),
        3,
        [0.051, 760., 21., 0., 0., 0.],
    ),
    program(
        r"Studio\Studio.exe",
        Text::new("main.rs - 码坊", "main.rs - Code Studio"),
        Text::new("码坊", "Code Studio"),
        4,
        [0.023, 1180., 0.8, 0.02, 0.4, 186.],
    ),
    program(
        r"Tune\Tune.exe",
        Text::new("正在播放：远山", "Now Playing: Far Hills"),
        Text::new("小调音乐", "Tune Music"),
        1,
        [0.009, 312., 0.3, 0.01, 0.32, 58.],
    ),
    program(
        r"Chat\Chat.exe",
        Text::new("周末小组", "Weekend Group"),
        Text::new("聊聊", "Chat"),
        2,
        [0.006, 486., 0.1, 0., 0.06, 44.],
    ),
    program(
        r"Cloudbox\Cloudbox.exe",
        Text::same(""),
        Text::new("云盒同步", "Cloudbox Sync"),
        1,
        [0.005, 148., 1.6, 0., 2.1, 0.],
    ),
    program(
        r"Notes\Notes.exe",
        Text::new("读书笔记", "Reading Notes"),
        Text::new("随手记", "Quick Notes"),
        1,
        [0.003, 96., 0., 0., 0., 22.],
    ),
    program(
        r"Mail\Mail.exe",
        Text::new("收件箱", "Inbox"),
        Text::new("信鸽邮件", "Pigeon Mail"),
        1,
        [0.002, 224., 0.05, 0., 0.03, 0.],
    ),
    program(
        r"Photo\Photo.exe",
        Text::same(""),
        Text::new("相片整理", "Photo Organizer"),
        1,
        [0.001, 410., 0., 0., 0., 96.],
    ),
    program(
        r"Backup\Backup.exe",
        Text::same(""),
        Text::new("定时备份", "Scheduled Backup"),
        1,
        [0.001, 62., 0.4, 0., 0., 0.],
    ),
    program(
        r"Reader\Reader.exe",
        Text::new("说明书.pdf", "User Guide.pdf"),
        Text::new("阅读器", "Reader"),
        1,
        [0., 176., 0., 0., 0., 38.],
    ),
    program(
        r"Dock\Dock.exe",
        Text::same(""),
        Text::new("桌面小组件", "Desktop Widgets"),
        1,
        [0., 58., 0., 0., 0., 31.],
    ),
    program(
        r"Weather\Weather.exe",
        Text::same(""),
        Text::new("天气", "Weather"),
        1,
        [0., 44., 0., 0., 0.01, 0.],
    ),
];

const COMPANY: Text = Text::new("示例软件", "Example Software");
const DISK: Text = Text::new("示例固态硬盘 1 TB", "Example SSD 1 TB");
const NETWORK: Text = Text::new("示例有线网卡", "Example Ethernet Adapter");
const BUILT_IN: Text = Text::new("示例内置显卡", "Example Integrated GPU");
const CARD: Text = Text::new("示例独立显卡", "Example Discrete GPU");
const MB: f64 = 1048576.;
const GB: f64 = 1024. * MB;

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

fn path(of: &Program) -> String {
    format!(r"C:\Program Files\{}", of.file)
}

/// Drawn for these pictures.
fn icon(of: &Program) -> PathBuf {
    let name = of.file.split('\\').next().unwrap().to_lowercase();
    let icons = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/icons");
    icons.join(format!("{name}.png"))
}

fn first(place: usize) -> u32 {
    1204 + place as u32 * 640
}

fn processes() -> Value {
    let mut all = Vec::new();
    for (place, of) in PROGRAMS.iter().enumerate() {
        // The first of several takes the most.
        let parts: f64 = (1..=of.count).map(|n| 1. / f64::from(n)).sum();
        for n in 0..of.count {
            let part = 1. / f64::from(n + 1) / parts;
            let [share, memory, moved, card, network, held] = of.takes.map(|all| all * part);
            all.push(json!({
                "pid": first(place) + n * 28,
                "parent": if n == 0 { 0 } else { first(place) },
                "path": path(of),
                "title": if n == 0 { of.title.s() } else { "" },
                "description": of.said.s(),
                "company": COMPANY.s(),
                "share": share,
                "memory": memory,
                "moved": moved,
                "network": network,
                // What is seen is drawn by the one in the processor.
                "cards": [[card * 0.12, 0., held * 0.4], [card, held, held * 0.08]],
                "icon": icon(of),
            }));
        }
    }
    Value::from(all)
}

/// What is started when the person signs in: most of it theirs, two for everybody.
fn startup(place: &Place) {
    std::fs::create_dir_all(place.startup()).unwrap();
    let roots = Roots::apart(&place.startup());
    let all = [
        (Origin::UserRun, "Cloudbox", true),
        (Origin::UserRun, "Chat", true),
        (Origin::UserRun, "Tune", false),
        (Origin::UserRun, "Mail", true),
        (Origin::UserRun, "Harbor", false),
        (Origin::MachineRun, "Backup", true),
        (Origin::MachineRun, "Studio", true),
    ];
    for (origin, name, is_on) in all {
        let of = |of: &&Program| of.file.starts_with(&format!(r"{name}\"));
        let of = PROGRAMS.iter().find(of).unwrap();
        let key = Key::new(origin, &of.said.s().encode_utf16().collect::<Vec<_>>());
        let command = format!("\"{}\"\0", path(of));
        let command: Vec<u8> = command.encode_utf16().flat_map(u16::to_le_bytes).collect();
        roots.plant(&key, Some((TEXT, &command)));
        if !is_on {
            roots.turn(&key, Some((BINARY, &off(133_000_000_000_000_000))));
        }
    }
}

/// Up and down between 0 and 1, never the same for two of them, and the same again after two minutes.
fn wave(second: u64, of: u64) -> f64 {
    let turn = second as f64 / 120. * std::f64::consts::TAU;
    let part = |times: u64, high: f64| high * (turn * times as f64 + of as f64 * 1.7).sin();
    0.5 + part(2, 0.2) + part(5 + of % 3, 0.14) + part(17 + of % 5, 0.09) + part(41, 0.05)
}

fn computer() -> Value {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let times = |value: &dyn Fn(u64) -> Vec<f64>| -> Value {
        (0..120).map(|s| json!([s * 1000, value(s)])).collect()
    };
    let processors: Vec<Value> = (0..16)
        .map(|n| times(&|s| vec![0.05 + 0.75 * wave(s, 2).powi(2) + 0.1 * wave(s, n)]))
        .collect();
    json!({
        "began": now.as_micros() as u64,
        "every": 120_000,
        "processors": [processors],
        "memory": times(&|s| vec![0.61 + 0.03 * wave(s, 3)]),
        "disks": [{
            "name": units(DISK.s()),
            "now": times(&|s| {
                let busy = wave(s, 5).powi(2);
                vec![busy * 0.6, busy * 90. * MB, wave(s, 6).powi(2) * 40. * MB]
            }),
        }],
        "volumes": [{"letter": "C", "on": [0]}],
        "networks": [{
            "name": units(NETWORK.s()),
            "hardware": true,
            "now": times(&|s| vec![wave(s, 7).powi(2) * 9. * MB, wave(s, 8).powi(2) * 2. * MB]),
        }],
        "cards": [{
            "name": units(BUILT_IN.s()),
            "now": times(&|s| vec![0.03 + 0.12 * wave(s, 4), 0.1 * GB, 0.9 * GB]),
        }, {
            "name": units(CARD.s()),
            "now": times(&|s| vec![0.2 + 0.5 * wave(s, 9), 3.4 * GB, 0.3 * GB]),
        }],
    })
}

/// Of addresses that are kept for examples and lead nowhere.
fn links() -> Value {
    let mut all = Vec::new();
    // Nothing of this computer's.
    for (address, udp) in [
        ("0.0.0.0", false),
        ("0.0.0.0", true),
        ("::", false),
        ("::", true),
    ] {
        all.push(json!({"count": 0, "udp": udp, "local": [address, 0, 0], "only": true}));
    }
    let began = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let began = (began.as_millis() as u64 + 11_644_473_600_000) * 10_000;
    let owner = |file: &str| {
        let is = |p: &Program| p.file.ends_with(file);
        first(PROGRAMS.iter().position(is).unwrap())
    };
    let mut add = |udp: bool, local: (&str, u16), remote: Option<(&str, u16)>, state, file| {
        all.push(json!({
            "udp": udp,
            "local": [local.0, 0, local.1],
            "remote": remote.map(|(address, port)| (address, 0, port)),
            "state": state,
            "owner": owner(file),
            "created": began,
        }));
    };
    let own = "192.0.2.24";
    let (listens, stands, closes) = (Some(2), Some(5), Some(8));
    let https = |last: &'static str| Some((last, 443));
    add(
        false,
        (own, 50112),
        https("203.0.113.10"),
        stands,
        "Harbor.exe",
    );
    add(
        false,
        (own, 50113),
        https("203.0.113.10"),
        stands,
        "Harbor.exe",
    );
    add(
        false,
        (own, 50127),
        https("198.51.100.7"),
        stands,
        "Harbor.exe",
    );
    add(
        false,
        (own, 50140),
        https("203.0.113.86"),
        closes,
        "Harbor.exe",
    );
    add(
        false,
        (own, 50204),
        https("198.51.100.42"),
        stands,
        "Cloudbox.exe",
    );
    add(
        false,
        (own, 50218),
        Some(("198.51.100.90", 993)),
        stands,
        "Mail.exe",
    );
    add(
        false,
        (own, 50233),
        https("203.0.113.120"),
        stands,
        "Chat.exe",
    );
    add(
        false,
        (own, 50251),
        https("203.0.113.33"),
        stands,
        "Tune.exe",
    );
    add(false, ("127.0.0.1", 8080), None, listens, "Studio.exe");
    add(false, ("0.0.0.0", 22000), None, listens, "Cloudbox.exe");
    add(
        false,
        ("2001:db8::24", 50260),
        https("2001:db8:7::15"),
        stands,
        "Harbor.exe",
    );
    add(false, ("::1", 8080), None, listens, "Studio.exe");
    add(true, ("0.0.0.0", 5353), None, None, "Harbor.exe");
    add(true, ("0.0.0.0", 21027), None, None, "Cloudbox.exe");
    Value::from(all)
}

/// What goes over some of these within a second, in KB: received and sent.
fn flows() -> Value {
    let own = "192.0.2.24";
    let owner = |file: &str| {
        let is = |p: &Program| p.file.ends_with(file);
        first(PROGRAMS.iter().position(is).unwrap())
    };
    let all = [
        (false, 50112, ("203.0.113.10", 443), 740, 21, "Harbor.exe"),
        (false, 50113, ("203.0.113.10", 443), 12, 960, "Harbor.exe"),
        (false, 50127, ("198.51.100.7", 443), 318, 41, "Harbor.exe"),
        (true, 5353, ("198.51.100.77", 443), 2300, 64, "Harbor.exe"),
        (
            false,
            50204,
            ("198.51.100.42", 443),
            61,
            1065,
            "Cloudbox.exe",
        ),
        (false, 50218, ("198.51.100.90", 993), 41, 3, "Mail.exe"),
        (false, 50233, ("203.0.113.120", 443), 2, 1, "Chat.exe"),
        (false, 50251, ("203.0.113.33", 443), 320, 4, "Tune.exe"),
    ];
    let each = all.map(|(udp, port, remote, received, sent, file)| {
        json!({"udp": udp, "owner": owner(file), "local": [own, port], "remote": remote,
            "received": received * 1024, "sent": sent * 1024})
    });
    json!(each)
}

/// The one of the tests with names people may read.
fn history(folder: &Path) {
    const COMPUTER: Computer = Computer {
        disks: 1,
        networks: 1,
        cards: 1,
        battery: false,
        new: 0,
        letters: 8,
    };
    let folder = folder.join("history");
    std::fs::create_dir_all(&folder).unwrap();
    // The devices of `computer`, which are there now too.
    let mut keys = Keys::new([7; 16]);
    let always = |path: &str| Is::Always(path.to_owned(), Vec::new());
    let mut key = |kind, is| keys.of(kind, is).unwrap();
    let disk = key(Kind::Disk, always("made-up-disk-000"));
    let network = key(Kind::Network, Is::Network(1));
    let card = key(Kind::Card, always("made-up-card-000"));
    let called = |text: &str| Some(Arc::new(Outside::of(text, LETTERS)));
    for from in (0..76 * HOUR).step_by(HOUR as usize) {
        let mut segment = Segment::new(About {
            first: from,
            salt: [7; 16],
            agreed: Some(720 * 60),
            after: None,
        });
        for place in from..from + HOUR {
            let mut minute = made::minute(place, COMPUTER);
            for item in &mut minute.items {
                (item.key, item.name) = match item.key.kind {
                    Kind::Disk => (disk, called(&format!("{} (C:)", DISK.s()))),
                    Kind::Network => (network, called(NETWORK.s())),
                    Kind::Card => (card, called(CARD.s())),
                    _ => (item.key, None),
                };
                if item.key.kind == Kind::Processors {
                    // Busy by day.
                    let hour = (place % (24 * HOUR)) as f64 / HOUR as f64;
                    let day = (-((hour - 9.) / 5.).powi(4)).exp();
                    let average = 0.06 + day * 0.7 * wave(place / 3 % 120, place / 360).powi(2);
                    item.cells = vec![Cell::Value {
                        average: average as f32,
                        most: (average * 1.3 + 0.04) as f32,
                        seconds: 60,
                    }];
                }
            }
            // Those of each measure are not the same ones.
            for (n, program) in minute.programs.iter_mut().enumerate() {
                let of = &PROGRAMS[[0, 1, 2, 3, 4, 0, 1, 3, 2, 5, 0, 2, 1, 6, 10][n]];
                program.name = called(of.file.rsplit('\\').next().unwrap());
            }
            segment.push(minute);
        }
        std::fs::write(folder.join(shelf::name(from)), segment.bytes()).unwrap();
    }
}

#[test]
#[ignore = "for the store"]
fn the_pages_are_shown() {
    lang::inherit();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let to = std::env::var_os("SM_SHOTS").expect("the folder for the pictures");
    let to = root.join(PathBuf::from(to));
    let end = match lang::current() {
        Lang::Zh => "",
        Lang::En => "-en",
    };
    let shoot = |person: &Person, name: &str| {
        let mut of = Command::new("python");
        of.arg(root.join("tools/shots/window.py"));
        of.arg(person.pid.to_string())
            .arg(to.join(format!("{name}{end}.png")));
        assert!(of.args(["1280", "760"]).status().unwrap().success());
    };
    std::fs::create_dir_all(&to).unwrap();
    // Each in a window of its own, which begins with that page. The curve is to be there from one end to the other.
    let pages = [
        ("processes", 64),
        ("links", 5),
        ("history", 5),
        ("performance", 64),
        ("overview", 12),
    ];
    std::thread::scope(|threads| {
        for (page, wait) in pages {
            let shoot = &shoot;
            threads.spawn(move || {
                let place = Place::new(&format!("store-{page}"));
                let items = json!({"history": true, "history_hours": 720, "performance_range": 1});
                let settings = json!({"format": 1, "saved": 1, "items": items});
                place.put("settings.json", settings.to_string().as_bytes());
                let area = json!({"x": 0, "y": 0, "width": 1280, "height": 760});
                let page_is = format!("page-{page}");
                let frame = json!({"area": area, "maximized": false, "page": page_is});
                place.put("window.json", frame.to_string().as_bytes());
                place.wish("as-released");
                place.wish_with("processes.json", &processes().to_string());
                place.wish_with("links.json", &links().to_string());
                place.wish_with("flows.json", &flows().to_string());
                // As it is for whoever has agreed to it.
                place.wish_with("heat-tenths", "520");
                place.wish_with("made-up.json", &computer().to_string());
                if page == "performance" {
                    place.wish("dark");
                }
                history(&data(&place));
                startup(&place);
                let person = opened(&place);
                pause(wait * 1000);
                if page == "history" {
                    person.presses(&t(words::HISTORY_PEAK));
                    pause(1500);
                }
                shoot(&person, page);
            });
        }
    });
}

/// Any of them as they are wanted, such as `performance,dark,640x480,12`: a page, the wishes, the size and the seconds
/// until then. Several are parted by a space, and a space in a name is written `_`. What a wish needs follows a colon.
#[test]
#[ignore = "to be looked at"]
fn pages_are_looked_at() {
    lang::inherit();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let to = PathBuf::from(std::env::var_os("SM_SHOTS").expect("the folder for the pictures"));
    let wanted = std::env::var("SM_LOOK").expect("what is to be looked at");
    std::thread::scope(|threads| {
        for (n, one) in wanted.split_whitespace().enumerate() {
            let (root, to) = (&root, &to);
            threads.spawn(move || {
                let parts: Vec<&str> = one.split(',').collect();
                let is_size = |p: &&&str| {
                    p.split_once('x')
                        .is_some_and(|(w, _)| w.parse::<u32>().is_ok())
                };
                let size = parts.iter().find(is_size).unwrap_or(&"1040x720");
                let (wide, high) = size.split_once('x').unwrap();
                let wait = parts.iter().find_map(|p| p.parse().ok()).unwrap_or(5);
                let place = Place::new(&format!("look-{n}"));
                // As it is before anybody has switched it on.
                let is_new = parts.contains(&"new");
                let mut items = json!({"history": true, "history_hours": 720});
                for (name, value) in parts.iter().filter_map(|p| p.split_once(':')) {
                    items[name] = serde_json::from_str(value).unwrap();
                }
                let settings = json!({"format": 1, "saved": 1, "items": items});
                if !is_new {
                    place.put("settings.json", settings.to_string().as_bytes());
                    history(&data(&place));
                }
                let (w, h): (u32, u32) = (wide.parse().unwrap(), high.parse().unwrap());
                let area = json!({"x": 0, "y": 0, "width": w, "height": h});
                let page = format!("page-{}", parts[0]);
                let frame = json!({"area": area, "maximized": false, "page": page});
                place.put("window.json", frame.to_string().as_bytes());
                place.wish("as-released");
                // Of this very computer, and not for others.
                let is_real = parts.contains(&"real");
                if !is_real {
                    place.wish_with("processes.json", &processes().to_string());
                }
                place.wish_with("links.json", &links().to_string());
                if !parts.contains(&"as-person") {
                    place.wish_with("flows.json", &flows().to_string());
                }
                let mut made = computer();
                if parts.contains(&"asleep") {
                    let name = units(lang::tr!(
                        "示例移动硬盘 2 TB",
                        "Example Portable Drive 2 TB"
                    ));
                    let disks = made["disks"].as_array_mut().unwrap();
                    disks.push(json!({"name": name, "now": [[0, "asleep"]]}));
                    let volumes = made["volumes"].as_array_mut().unwrap();
                    volumes.push(json!({"letter": "D", "on": [1]}));
                }
                if !is_real {
                    place.wish_with("made-up.json", &made.to_string());
                }
                for wish in &parts[1..] {
                    if !wish.starts_with(|c: char| c.is_ascii_digit() || "+=~".contains(c)) {
                        match wish.split_once(':') {
                            Some((name, of)) => place.wish_with(name, of),
                            None => place.wish(wish),
                        };
                    }
                }
                startup(&place);
                let person = match parts[0] {
                    // What is asked before the plug-in is removed.
                    "removal" => {
                        let mut run = place.launch(&made::seen::exe());
                        run.tell(|h| h.removing());
                        Person::at(run)
                    }
                    _ => opened(&place),
                };
                pause(wait * 1000);
                // What is pressed first: a control by its name, or a row by what is in it.
                for press in &parts[1..] {
                    if let Some(name) = press.strip_prefix('+') {
                        person.presses(&name.replace('_', " "));
                    } else if let Some(name) = press.strip_prefix('~') {
                        person.turns_to(&name.replace('_', " "));
                    } else if let Some(row) = press.strip_prefix('=') {
                        person.presses_row(&row.replace('_', " "));
                    }
                    pause(400);
                }
                pause(1200);
                let mut of = Command::new("python");
                of.arg(root.join("tools/shots/window.py"))
                    .arg(person.pid.to_string());
                // What Windows has in no name is a line there; the number keeps two apart that are the same then.
                let called = parts.join("-");
                let called = called.replace(|c: char| "+=:\"<>|?*/\\".contains(c), "-");
                of.arg(to.join(format!("{n}-{called}.png")));
                assert!(of.args([wide, high]).status().unwrap().success());
            });
        }
    });
}
