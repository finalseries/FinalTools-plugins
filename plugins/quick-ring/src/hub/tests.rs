use std::time::Duration;

use ft_plugin_guest::core::protocol::FileId;
use ft_plugin_guest::core::ui::{DroppedFile, Kind, ListRow};

use super::*;
use crate::store::tests::Folder;

/// Without a ring: a FinalTools this computer has in use may have the keys.
fn hub(folder: &Folder) -> (Hub, Receiver<Word>) {
    let (words, heard) = channel();
    let mut hub = Hub::new(&folder.0, words);
    hub.show();
    (hub, heard)
}

fn drops(hub: &mut Hub, path: &Path) {
    let file = DroppedFile {
        file: FileId(1),
        name: name_of(path),
        size: 0,
        path: Some(path.to_str().unwrap().into()),
    };
    hub.hear(Word::Event(Event::Dropped {
        id: panel::DROP.into(),
        files: vec![file],
    }));
    hub.draw();
}

fn rows<'a>(hub: &'a Hub, id: &str) -> &'a [ListRow] {
    let tree = hub.panel.as_ref().unwrap().drawn.as_ref().unwrap();
    match tree.find(id).map(|n| &n.kind) {
        Some(Kind::List { rows }) => rows,
        _ => &[],
    }
}

fn notepad() -> PathBuf {
    let root = std::env::var_os("SystemRoot").unwrap();
    PathBuf::from(root).join("System32").join("notepad.exe")
}

#[test]
fn the_list_can_change_while_typing_and_enter_uses_the_visible_order() {
    let folder = Folder::new("search");
    let (mut hub, _heard) = hub(&folder);
    let open = || Panel {
        remote: Remote::default(),
        drawn: None,
        typed: String::new(),
        search: apps::Search::default(),
        shown: Vec::new(),
        sent: HashMap::new(),
        is_looking: true,
        is_new: true,
    };
    let app = |name: &str| App {
        name: name.into(),
        path: folder.0.join(format!("{name}.exe")),
    };
    let text = "tool".to_owned();
    hub.panel = Some(open());
    hub.hear(Word::Input(text.clone()));
    hub.draw();
    assert!(rows(&hub, panel::MORE).is_empty());
    hub.hear(Word::Found(vec![app("Tool A")]));
    hub.draw();
    assert_eq!(rows(&hub, panel::MORE)[0].title, "Tool A");
    // A settings row keeps its number across both a new search list and a new panel.
    let program = Program {
        file: "other.exe".into(),
        name: "Other".into(),
    };
    hub.programs.push(program.clone());
    hub.set("not0", &Value::On(true)).unwrap();
    hub.hear(Word::Found(vec![
        app("Other"),
        app("Tool B"),
        app("Tool C"),
    ]));
    hub.draw();
    for name in ["Tool B", "Tool C"] {
        assert_eq!(rows(&hub, panel::MORE)[0].title, name);
        hub.pictures.insert(app(name).path, None);
        hub.hear(Word::Event(Event::Entered { text: text.clone() }));
        hub.draw();
        assert!(hub.store.now.has(&app(name).path));
    }
    hub.hear(Word::Close);
    hub.hear(Word::Found(vec![app("Tool D")]));
    hub.panel = Some(open());
    hub.hear(Word::Input(text));
    hub.draw();
    assert!(rows(&hub, panel::MORE).is_empty());
    assert_eq!(hub.store.now.not_in, [program]);
    hub.set("not0", &Value::On(false)).unwrap();
    assert!(hub.store.now.not_in.is_empty());
}

#[test]
fn what_is_dropped_is_on_the_ring() {
    let folder = Folder::new("hub");
    let _com = win::begin();
    let (mut hub, heard) = hub(&folder);
    let (done, _done) = channel();
    hub.hear(Word::Open(Remote::default(), done));
    assert!(rows(&hub, panel::ITEMS).is_empty());
    lang::with(lang::Lang::Zh, || drops(&mut hub, &notepad()));
    assert_eq!(rows(&hub, panel::ITEMS)[0].title, "notepad");
    assert_eq!(rows(&hub, panel::ITEMS)[0].right, "往上");
    assert!(rows(&hub, panel::ITEMS)[0].icon.is_some());
    let part = hub.now.lock().unwrap().parts[0].clone();
    assert!(part.icon.is_some() && (part.id, part.way) == (0, 0));
    // Twice is told.
    drops(&mut hub, &notepad());
    assert!(matches!(&hub.trouble, Some(Trouble::There(name)) if name == "notepad"));

    // A name that is typed, and Enter.
    let Ok(Word::Found(all)) = heard.recv_timeout(Duration::from_secs(20)) else {
        panic!("Windows did not say");
    };
    let first = all[0].name.clone();
    hub.hear(Word::Found(all));
    hub.hear(Word::Input(first.clone()));
    hub.draw();
    assert!(rows(&hub, panel::ITEMS).is_empty());
    hub.hear(Word::Event(Event::Entered { text: first }));
    assert_eq!(hub.trouble, None);
    assert_eq!(hub.now.lock().unwrap().parts.len(), 2);

    // What is on the ring is passed over the next time, and a row that is pressed twice is still the same.
    hub.hear(Word::Input(String::new()));
    let typed: String = hub.now.lock().unwrap().parts[1]
        .name
        .chars()
        .take(1)
        .collect();
    let found = hub.panel.as_mut().unwrap().search.find(&typed);
    if let Some(next) = found.iter().find(|a| !hub.store.now.has(&a.path)).cloned() {
        hub.hear(Word::Event(Event::Entered { text: typed }));
        assert_eq!(hub.trouble, None);
        assert_eq!(hub.now.lock().unwrap().parts[2].name, next.name);
        hub.set("remove2", &Value::Pressed).unwrap();
    }
    hub.draw();
    let first = rows(&hub, panel::MORE).first().cloned();
    if let Some(row) = first {
        for _ in 0..2 {
            hub.hear(Word::Event(Event::RowClicked {
                list: panel::MORE.into(),
                row: row.id.clone(),
            }));
            hub.draw();
        }
        assert_eq!(hub.now.lock().unwrap().parts[2].name, row.title);
        assert_eq!(hub.now.lock().unwrap().parts.len(), 3);
        let number = hub.store.now.items[2].as_ref().unwrap().number;
        hub.set(&format!("remove{number}"), &Value::Pressed)
            .unwrap();
    }

    // The settings are what FinalTools takes, with a picture of it.
    let (answer, answered) = channel();
    hub.hear(Word::Page(answer));
    let mut page = answered.recv().unwrap();
    let lengths: Vec<u32> = page.pictures.iter().map(|p| p.len() as u32).collect();
    assert_eq!(lengths.len(), 1);
    page.images = lengths;
    page.check(page.images[0] as usize).unwrap();

    // Another way, and off it.
    hub.set("way0", &Value::Chosen("2".into())).unwrap();
    assert_eq!(hub.now.lock().unwrap().parts[1].way, 180);
    hub.set("name0", &Value::Text("记事本".into())).unwrap();
    assert_eq!(hub.now.lock().unwrap().parts[1].name, "记事本");
    hub.set("remove0", &Value::Pressed).unwrap();
    hub.set("remove1", &Value::Pressed).unwrap();
    assert!(hub.now.lock().unwrap().parts.is_empty());
    hub.hear(Word::Close);
    assert!(hub.pictures.is_empty());
}

fn told(hub: &Hub) -> Option<&str> {
    let tree = hub.panel.as_ref()?.drawn.as_ref()?;
    match &tree.find("trouble")?.kind {
        Kind::Text { text, .. } => Some(text),
        _ => None,
    }
}

/// Whatever is done meanwhile, and in the language that the person has now.
#[test]
fn that_there_is_no_ring_is_said_for_as_long_as_it_is_so() {
    let folder = Folder::new("none");
    let _com = win::begin();
    let (mut hub, _heard) = hub(&folder);
    // `ERROR_NOT_ENOUGH_QUOTA`, which Windows has words for in its own language.
    hub.begin(Err(std::io::Error::from_raw_os_error(1816)));
    lang::with(lang::Lang::Zh, || {
        hub.hear(Word::Open(Remote::default(), channel().0));
        assert_eq!(told(&hub), Some("现在没有圆环（Windows 错误 1816）"));
    });
    lang::with(lang::Lang::En, || {
        hub.hear(Word::Language);
        hub.draw();
        let none = Some("The ring isn’t available right now (Windows error 1816)");
        assert_eq!(told(&hub), none);
        // What went wrong last comes first, in either language, and that again once something went well.
        drops(&mut hub, &folder.0);
        drops(&mut hub, &folder.0);
        let name = name_of(&folder.0);
        let there = format!("“{name}” is already on the ring.");
        assert_eq!(told(&hub), Some(&*there));
        lang::with(lang::Lang::Zh, || {
            hub.hear(Word::Language);
            hub.draw();
            assert_eq!(told(&hub), Some(&*format!("「{name}」已经在圆环上了")));
        });
        drops(&mut hub, &notepad());
        assert_eq!(told(&hub), none);
    });
}

#[test]
fn what_is_set_wrong_is_told_and_not_kept() {
    let folder = Folder::new("set");
    let (mut hub, _heard) = hub(&folder);
    let mut wrong = |id: &str, value: Value| {
        let why = hub.set(id, &value).unwrap_err();
        lang::with(lang::Lang::Zh, || why.says())
    };
    assert!(wrong("keys", Value::Text("ctrl+c".into())).contains("Alt"));
    assert!(wrong("keys", Value::Text(String::new())).contains("要有一个键"));
    assert!(wrong("not7", Value::On(true)).contains("没有找到"));
    assert_eq!(hub.store.now.keys, keys::TWICE);
    hub.set("keys", &Value::Text("win+f2".into())).unwrap();
    hub.set("files", &Value::On(false)).unwrap();
    // Whoever asked and gave up said that it was not kept.
    let (claim, (answer, answered)) = (Claim::default(), channel());
    assert!(claim.is_first());
    hub.hear(Word::Set("full".into(), Value::On(true), claim, answer));
    assert!(answered.recv().is_err() && !hub.store.now.full);
    hub.set("launch", &Value::On(false)).unwrap();
    let now = Store::open(&folder.0).now;
    assert_eq!(
        (now.keys.as_str(), now.files, now.launch),
        ("win+f2", false, false)
    );
    assert!(!hub.now.lock().unwrap().files);
}

/// One test after another has the keys.
static KEYS: Mutex<()> = Mutex::new(());

fn quiet() -> Ring {
    let ear = Ear {
        words: channel().0,
        now: Arc::default(),
        held: Mutex::default(),
    };
    Ring::quiet(ear).unwrap()
}

/// Rings that have all of those keys, but for what other programs have, and the first that none of those has.
fn all_taken() -> (Vec<Ring>, String) {
    let mut first = String::new();
    let all = keys::TOGETHER.iter().map(|typed| {
        let ring = quiet();
        let is_free = ring.hold(keys::read(typed).ok(), true, Vec::new());
        if is_free && first.is_empty() {
            first = (*typed).into();
        }
        ring
    });
    (all.collect(), first)
}

#[test]
fn the_keys_are_what_was_chosen() {
    let _mine = KEYS.lock().unwrap_or_else(PoisonError::into_inner);
    let free = all_taken().1;
    let folder = Folder::new("keys");
    // 0.1.0 had others, which nobody chose, and those somebody did.
    for (was, is_chosen, keys) in [("alt+w", false, keys::TWICE), ("alt+w", true, "alt+w")] {
        let was = format!("{{\"keys\": \"{was}\", \"is_chosen\": {is_chosen}}}");
        std::fs::write(folder.0.join("settings.json"), was).unwrap();
        assert_eq!(Store::open(&folder.0).now.keys, keys);
    }
    let (mut hub, _heard) = hub(&folder);
    let press = |hub: &mut Hub, which: &str| {
        hub.set(page::PRESS, &Value::Chosen(which.into())).unwrap();
        Store::open(&folder.0).now.keys
    };
    // What is there already stays.
    assert_eq!(press(&mut hub, page::TOGETHER), "alt+w");
    assert_eq!(press(&mut hub, page::TWICE), keys::TWICE);
    assert_eq!(press(&mut hub, page::TOGETHER), "");
    hub.ring = Some(quiet());
    hub.set(page::LAUNCH, &Value::On(true)).unwrap();
    assert_eq!(Store::open(&folder.0).now.keys, free);

    // While there is no ring nobody knows which are free: it is found out when there is one.
    assert_eq!(press(&mut hub, page::TWICE), keys::TWICE);
    hub.set(page::LAUNCH, &Value::On(false)).unwrap();
    assert_eq!(press(&mut hub, page::TOGETHER), "");
    hub.set(page::LAUNCH, &Value::On(true)).unwrap();
    assert_eq!(Store::open(&folder.0).now.keys, free);

    // A program stays on the list while it is not open, under the same number.
    let game = Program {
        file: "no such game.exe".into(),
        name: "Game".into(),
    };
    hub.programs.push(game.clone());
    hub.set("not0", &Value::On(true)).unwrap();
    assert_eq!(Store::open(&folder.0).now.not_in, [game]);
    assert_eq!(hub.programs()[0], 0);
    let (answer, answered) = channel();
    hub.hear(Word::Page(answer));
    let page = answered.recv().unwrap();
    assert!(page.row("not0").is_some() && page.row("keys").is_some());
    hub.set("not0", &Value::On(false)).unwrap();
    assert!(hub.store.now.not_in.is_empty() && !hub.programs().contains(&0));
}

/// Others have all of those: the person can still say which.
#[test]
fn keys_that_others_have_are_passed_over() {
    let _mine = KEYS.lock().unwrap_or_else(PoisonError::into_inner);
    let folder = Folder::new("taken");
    let (mut hub, _heard) = hub(&folder);
    let (others, free) = all_taken();
    hub.ring = Some(quiet());
    let together = Value::Chosen(page::TOGETHER.into());
    hub.set(page::PRESS, &together).unwrap();
    assert_eq!(Store::open(&folder.0).now.keys, "");
    let (answer, answered) = channel();
    lang::with(lang::Lang::Zh, || hub.hear(Word::Page(answer)));
    let row = answered.recv().unwrap().row(page::KEYS).cloned().unwrap();
    assert!(row.detail.contains("占用") && !row.off);
    let taken = Value::Text(keys::TOGETHER[0].into());
    let taken = hub.set(page::KEYS, &taken).unwrap_err();
    assert_eq!(taken, Trouble::Taken(keys::TOGETHER[0].into()));
    assert_eq!(hub.store.now.keys, "");
    // As soon as there is one it is that, once it is kept: here a folder is in the way of the file.
    drop(others);
    let way = folder.0.join("settings.json.new");
    std::fs::create_dir(&way).unwrap();
    assert_eq!(hub.holds().is_err(), !free.is_empty());
    assert_eq!(hub.store.now.keys, "");
    assert!(free.is_empty() || quiet().hold(keys::read(&free).ok(), true, Vec::new()));
    std::fs::remove_dir(&way).unwrap();
    hub.holds().unwrap();
    assert_eq!(hub.store.now.keys, free);
    assert_eq!(Store::open(&folder.0).now.keys, free);
}

#[test]
#[ignore = "writes the panels of the store's pictures: tools/shots.ps1"]
fn store_shots() {
    let Some(mut shots) = ft_plugin_run::shots::Shots::of("quick-ring") else {
        return;
    };
    // The plug-ins' own pictures stand for programs.
    let app = |(name, id): (&str, &str)| App {
        name: name.into(),
        path: ft_plugin_run::workspace().join(format!("plugins/{id}/icon.png")),
    };
    let item = |(number, app): (usize, App)| Item {
        number: number as u32,
        name: app.name,
        path: app.path,
        copy: None,
    };
    let on_it = [
        (lang::tr!("手柄检测", "Input Test"), "input-check"),
        (lang::tr!("音乐", "Music"), "roon"),
        (lang::tr!("系统监控", "System Monitor"), "system-monitor"),
        (lang::tr!("AI 生图", "AI Images"), "imagegen"),
        (lang::tr!("复古游戏", "Retro Games"), "retro"),
    ];
    let mut settings = crate::store::Settings::default();
    for (n, app) in on_it.map(app).into_iter().enumerate() {
        settings.items[n] = Some(item((n, app)));
    }
    let more = [
        (lang::tr!("磁盘空间", "Disk Space"), "disk-space"),
        (lang::tr!("文件编辑器", "File Editor"), "editor"),
    ]
    .map(app);
    let mut sent = Vec::new();
    let look = Look {
        settings: &settings,
        typed: "",
        more: &more.iter().enumerate().collect::<Vec<_>>(),
        is_looking: false,
        trouble: None,
        has_files: true,
    };
    let tree = panel::of(&look, |path| {
        let picture = PictureId(sent.len() as u32);
        let bytes = std::fs::read(path).unwrap();
        sent.push((FromPlugin::Picture { picture }, bytes));
        Some(picture)
    });
    shots.take(sent);
    shots.take([(FromPlugin::Ui { tree }, vec![])]);
    shots.save("panel", "");
}

#[test]
fn the_ring_opens_what_it_showed() {
    let folder = Folder::new("held");
    let _com = win::begin();
    let (mut hub, heard) = hub(&folder);
    let ear = Ear {
        words: hub.words.clone(),
        now: hub.now.clone(),
        held: Mutex::default(),
    };
    assert!(ear.held().is_empty() && matches!(heard.recv(), Ok(Word::Nothing)));
    hub.add("a", &notepad()).unwrap();
    hub.add("b", &folder.0).unwrap();
    assert_eq!(ear.held().len(), 2);
    // They change their places while it is open.
    hub.set("way0", &Value::Chosen("1".into())).unwrap();
    ear.opens(0);
    assert!(matches!(heard.recv(), Ok(Word::Opens(item)) if item.name == "a"));
}

#[test]
fn all_of_it_is_in_english_too() {
    use crate::apps::App;
    use crate::panel::Look;
    let folder = Folder::new("english");
    lang::with(lang::Lang::En, || {
        let (mut hub, _heard) = hub(&folder);
        let program = Program {
            file: "game.exe".into(),
            name: "Game".into(),
        };
        let paint = App {
            name: "Paint".into(),
            path: notepad(),
        };
        let mut shown = Vec::new();
        for count in 0..3 {
            if count > 0 {
                hub.store
                    .add(&format!("App {count}"), &folder.0.join(count.to_string()))
                    .unwrap();
            }
            let now = &mut hub.store.now;
            now.not_in = vec![program.clone(); count];
            for (keys, launch, has_files) in [
                ("", true, false),
                ("", false, false),
                ("alt+q", true, true),
                (keys::TWICE, true, true),
            ] {
                (now.keys, now.launch) = (keys.into(), launch);
                let page = page::of(now, None, has_files, &[(0, &program)]);
                assert_eq!(page.check(0), Ok(()));
                shown.push(format!("{page:?}"));
                for (typed, more, is_looking) in [
                    ("", &[][..], false),
                    ("x", &[], true),
                    ("x", &[], false),
                    ("x", &[(0, &paint)], false),
                ] {
                    let look = Look {
                        settings: now,
                        typed,
                        more,
                        is_looking,
                        trouble: None,
                        has_files,
                    };
                    shown.push(format!("{:?}", panel::of(&look, |_| None)));
                }
            }
        }
        for typed in ["ctrl+c", "alt+?", "alt+nothing"] {
            shown.push(keys::read(typed).unwrap_err().into());
        }
        // Once more is told.
        let again = hub.store.add("App 1", &folder.0.join("1"));
        shown.push(again.unwrap_err().says());
        let shown = shown.join("\n");
        let chinese = shown.lines().find(|l| lang::has_chinese(l));
        assert_eq!(chinese, None);
        for text in [
            "Press Ctrl twice and hold, flick the mouse toward an app",
            "Hold Alt+Q, flick",
            "\"1 app\"",
            "\"2 apps\"",
            "\"1 item on the ring\"",
            "\"2 items on the ring\"",
        ] {
            assert!(shown.contains(text), "{text}");
        }
        assert_eq!(keys::how("ctrl+alt+space"), "Hold Ctrl+Alt+Space");
    });
}
