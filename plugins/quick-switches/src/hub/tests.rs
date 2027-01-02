use std::sync::mpsc::channel;

use ft_plugin_guest::core::protocol::FromPlugin;
use ft_plugin_guest::core::ui::{Kind, Switch as Card};
use shown_pictures::Screen;

use super::*;

/// A PC that does what it is told, unless it is broken.
#[derive(Default)]
struct Fake {
    now: u64,
    login: &'static str,
    holds: Option<bool>,
    dark: bool,
    taskbar: bool,
    mics: Vec<Mic>,
    listens: bool,
    watched: HashSet<String>,
    broken: bool,
    /// Windows does not say which microphones there are, or does not tell of them.
    blind: bool,
    deaf: bool,
    /// So long it takes to say what it looks like.
    slow: Duration,
}

impl World for Fake {
    fn now(&self) -> u64 {
        self.now
    }

    fn clock(&self, at: u64) -> Clock {
        Clock {
            hour: (at / 3600 % 24) as u32,
            minute: (at / 60 % 60) as u32,
            days: 0,
            twelve: false,
        }
    }

    fn login(&self) -> String {
        self.login.into()
    }

    fn hold(&mut self, screen: Option<bool>) -> bool {
        self.holds = screen.filter(|_| !self.broken);
        !self.broken
    }

    fn dark(&mut self) -> bool {
        std::thread::sleep(self.slow);
        self.dark
    }

    fn set_dark(&mut self, dark: bool, taskbar: bool) -> bool {
        self.dark = dark;
        self.taskbar = if taskbar { dark } else { self.taskbar };
        true
    }

    fn mics(&mut self) -> Option<Vec<Mic>> {
        (!self.blind).then(|| self.mics.clone())
    }

    fn mute(&mut self, mic: &str, muted: bool) -> bool {
        let found = self.mics.iter_mut().find(|m| m.id == mic && !self.broken);
        // One that cannot be read stays so.
        found.map(|m| m.muted = m.muted.map(|_| muted)).is_some()
    }

    fn listen(&mut self, on: bool) -> bool {
        self.listens = on && !self.deaf;
        self.listens == on
    }

    fn watch(&mut self, mics: &HashSet<String>, _: u32) -> bool {
        self.watched = mics.clone();
        true
    }
}

fn mic(id: &str, muted: bool) -> Mic {
    Mic {
        id: id.into(),
        muted: Some(muted),
    }
}

fn pc() -> Fake {
    Fake {
        now: 36_000,
        login: "1",
        mics: vec![mic("a", false), mic("b", true)],
        ..Fake::default()
    }
}

/// A folder that goes with the test.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let path =
            std::env::temp_dir().join(format!("quick-switches-hub-{}-{name}", std::process::id()));
        std::fs::create_dir(&path).unwrap();
        Folder(path)
    }

    fn hub(&self, world: Fake) -> Hub<Fake> {
        Hub::new(world, self.0.clone())
    }

    /// With the panel open.
    fn open(&self, world: Fake) -> Hub<Fake> {
        let mut hub = self.hub(world);
        let (done, opened) = channel();
        hub.hear(Order::Open(Remote::default(), done));
        opened.try_recv().unwrap();
        hub
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn cards(hub: &Hub<Fake>) -> (Vec<Card>, String) {
    let tree = hub
        .open
        .as_ref()
        .and_then(|o| o.sent.as_ref())
        .expect("a panel");
    match tree.find(ALL).map(|n| &n.kind) {
        Some(Kind::Switches { switches, at, .. }) => (switches.clone(), at.clone()),
        other => panic!("{other:?}"),
    }
}

/// What is on, as the panel shows it, and the marked one.
fn on(hub: &Hub<Fake>) -> ([bool; 3], String) {
    let (cards, at) = cards(hub);
    ([cards[0].on, cards[1].on, cards[2].on], at)
}

fn press(hub: &mut Hub<Fake>, row: &str) {
    hub.hear(Order::Event(Event::RowClicked {
        list: ALL.into(),
        row: row.into(),
    }));
}

fn choose(hub: &mut Hub<Fake>, minutes: u32) {
    hub.hear(Order::Event(Event::RowButton {
        list: ALL.into(),
        row: "awake".into(),
        button: minutes.to_string(),
    }));
}

fn go(hub: &mut Hub<Fake>, to: &str) {
    hub.hear(Order::Event(Event::Chosen {
        id: ALL.into(),
        option: to.into(),
    }));
}

fn enter(hub: &mut Hub<Fake>) {
    hub.hear(Order::Event(Event::Acted {
        id: ACTIONS.into(),
        action: ENTER.into(),
    }));
}

fn set(hub: &mut Hub<Fake>, id: &str, on: bool) -> bool {
    let (answer, answered) = channel();
    hub.hear(Order::Set(
        id.into(),
        Value::On(on),
        Claim::default(),
        answer,
    ));
    answered.try_recv().unwrap()
}

/// How many warnings were said since it was asked last.
fn warnings() -> usize {
    let warning = |m: &FromPlugin| {
        matches!(
            m,
            FromPlugin::Notify {
                level: Level::Warning,
                ..
            }
        )
    };
    ft_plugin_guest::sent()
        .iter()
        .filter(|(m, _)| warning(m))
        .count()
}

#[test]
fn a_press_turns_it_on_and_another_off() {
    let folder = Folder::new("press");
    let mut hub = folder.open(pc());
    assert_eq!(on(&hub), ([false; 3], String::new()));
    for card in ["awake", "dark", "mic"] {
        press(&mut hub, card);
    }
    assert_eq!(
        on(&hub),
        ([true; 3], String::new()),
        "the pointer marks none"
    );
    assert_eq!(
        (hub.world.holds, hub.world.dark, hub.world.taskbar),
        (Some(true), true, true)
    );
    assert!(hub.world.mics.iter().all(|m| m.muted == Some(true)) && hub.world.listens);
    for card in ["awake", "dark", "mic"] {
        press(&mut hub, card);
    }
    assert_eq!(on(&hub).0, [false; 3]);
    assert_eq!(
        (hub.world.holds, hub.world.dark, hub.world.taskbar),
        (None, false, false)
    );
    assert!(hub.world.mics.iter().all(|m| m.muted == Some(false)) && !hub.world.listens);
}

#[test]
fn it_sleeps_again_when_the_time_is_over() {
    let folder = Folder::new("over");
    let mut hub = folder.open(pc());
    choose(&mut hub, 30);
    assert_eq!(
        (hub.awake, cards(&hub).0[0].left),
        (
            Some(Awake {
                minutes: 30,
                until: 37_800
            }),
            Some(100)
        )
    );
    hub.hear(Order::Close);
    assert_eq!(
        hub.wait(),
        Some(Duration::from_secs(WAITS)),
        "the clock may be set"
    );
    hub.world.now = 37_790;
    hub.look();
    assert_eq!(
        (hub.wait(), hub.world.holds),
        (Some(Duration::from_secs(10)), Some(true))
    );
    hub.world.now = 37_800;
    hub.look();
    assert_eq!(
        (hub.awake, hub.world.holds, hub.wait()),
        (None, None, None),
        "and there is nothing left to wait for"
    );
    // The same again is what Enter would do now.
    let (done, _opened) = channel();
    hub.hear(Order::Open(Remote::default(), done));
    enter(&mut hub);
    assert_eq!(hub.awake.map(|a| a.minutes), Some(30));
    choose(&mut hub, 0);
    hub.hear(Order::Close);
    assert_eq!((hub.wait(), hub.awake.map(|a| a.minutes)), (None, Some(0)));
}

#[test]
fn the_keyboard_marks_one_and_enter_is_for_it() {
    let folder = Folder::new("keys");
    let mut hub = folder.open(pc());
    go(&mut hub, "dark");
    enter(&mut hub);
    assert_eq!(
        on(&hub),
        ([false, true, false], "dark".into()),
        "the mark stays"
    );
    hub.hear(Order::Input("1.5h".into()));
    assert_eq!(
        (on(&hub).1.as_str(), cards(&hub).0[0].value.as_str()),
        ("awake", "1:30")
    );
    enter(&mut hub);
    assert_eq!(
        (hub.awake.map(|a| a.minutes), on(&hub)),
        (Some(90), ([true, true, false], String::new()))
    );
    hub.hear(Order::Input("zzz".into()));
    enter(&mut hub);
    assert_eq!(on(&hub).0, [true, true, false], "nothing has that name");
    press(&mut hub, "nothing");
    choose(&mut hub, 7);
    assert_eq!(
        hub.awake.map(|a| a.minutes),
        Some(90),
        "there is no such button"
    );
}

#[test]
fn a_microphone_that_comes_later_is_muted_too() {
    let folder = Folder::new("later");
    let mut hub = folder.open(pc());
    press(&mut hub, "mic");
    hub.world.mics.push(mic("c", false));
    hub.hear(Order::Devices);
    assert!(hub.world.mics.iter().all(|m| m.muted == Some(true)));
    assert!(on(&hub).0[2]);
    // One of them was turned on in Windows: the person wants to be heard.
    hub.world.mics[0].muted = Some(false);
    hub.world.mics.push(mic("d", false));
    hub.hear(Order::Devices);
    assert_eq!(
        (hub.world.mics[3].muted, hub.world.listens, on(&hub).0[2]),
        (Some(false), false, false)
    );
    hub.world.mics.clear();
    hub.hear(Order::Look);
    let card = &cards(&hub).0[2];
    assert_eq!(
        (card.enabled, card.note.as_str()),
        (false, "没有找到麦克风")
    );
}

#[test]
fn what_was_on_goes_on_in_the_same_sign_in() {
    let folder = Folder::new("again");
    let mut hub = folder.open(pc());
    choose(&mut hub, 60);
    press(&mut hub, "mic");
    let muted = || Fake {
        mics: vec![mic("a", true)],
        now: 36_600,
        ..pc()
    };
    let hub = folder.hub(muted());
    assert_eq!(
        (
            hub.awake.map(|a| a.until),
            hub.world.holds,
            hub.world.listens
        ),
        (Some(39_600), Some(true), true)
    );
    // Too late for the one, and the person turned a microphone on meanwhile.
    let hub = folder.hub(Fake {
        now: 39_600,
        ..pc()
    });
    assert_eq!(
        (hub.awake, hub.world.holds, hub.world.listens),
        (None, None, false)
    );
    let mut hub = folder.open(pc());
    choose(&mut hub, 60);
    let hub = folder.hub(Fake {
        login: "2",
        ..muted()
    });
    assert_eq!(
        (hub.awake, hub.world.holds, hub.kept.last),
        (None, None, 60),
        "it ended with the sign-in"
    );
}

#[test]
fn what_windows_does_not_do_is_said() {
    let folder = Folder::new("broken");
    let mut hub = folder.open(Fake {
        broken: true,
        ..pc()
    });
    ft_plugin_guest::sent();
    press(&mut hub, "awake");
    press(&mut hub, "mic");
    let said = warnings();
    assert_eq!((said, on(&hub).0), (2, [false; 3]));
}

#[test]
fn the_settings_are_in_use_at_once_and_kept() {
    let folder = Folder::new("settings");
    let mut hub = folder.open(pc());
    press(&mut hub, "awake");
    assert!(
        set(&mut hub, "screen", false)
            && set(&mut hub, "taskbar", false)
            && !set(&mut hub, "x", true)
    );
    assert_eq!(hub.world.holds, Some(false));
    press(&mut hub, "dark");
    assert_eq!((hub.world.dark, hub.world.taskbar), (true, false));
    let hub = folder.hub(pc());
    assert_eq!((hub.kept.screen, hub.kept.taskbar), (false, false));
}

#[test]
fn typing_does_not_put_off_the_end() {
    let folder = Folder::new("typing");
    let mut hub = folder.open(pc());
    choose(&mut hub, 30);
    hub.world.now += 30 * 60;
    hub.looked = Instant::now().checked_sub(LOOKS).unwrap();
    hub.hear(Order::Input("4".into()));
    assert_eq!(hub.due(), Some(Duration::ZERO));
    hub.look();
    assert_eq!((hub.awake, hub.world.holds), (None, None));
    assert!(hub.due() > Some(Duration::ZERO));
}

#[test]
fn a_setting_windows_or_the_disk_refuses_is_not_kept() {
    let folder = Folder::new("refused");
    let mut hub = folder.open(pc());
    press(&mut hub, "awake");
    hub.world.broken = true;
    assert!(!set(&mut hub, "screen", false) && hub.kept.screen);
    hub.world.broken = false;
    std::fs::remove_dir_all(&folder.0).unwrap();
    std::fs::write(&folder.0, "in the way").unwrap();
    assert!(!set(&mut hub, "screen", false) && hub.kept.screen);
    assert_eq!(hub.world.holds, Some(true), "the display stays on again");
    // What is on is written down later, and that it is not is said once.
    warnings();
    press(&mut hub, "mic");
    hub.look();
    assert_eq!((warnings(), hub.unkept), (1, true));
    std::fs::remove_file(&folder.0).unwrap();
    std::fs::create_dir(&folder.0).unwrap();
    hub.look();
    assert!(!hub.unkept && on_disk(&folder).is_some_and(|on| on.muted));
}

fn on_disk(folder: &Folder) -> Option<On> {
    Kept::read(&folder.0).unwrap().on
}

#[test]
fn what_cannot_be_read_is_not_written_over() {
    let folder = Folder::new("unread");
    let mut hub = folder.open(pc());
    choose(&mut hub, 120);
    press(&mut hub, "mic");
    assert!(set(&mut hub, "screen", false));
    let (file, aside) = (folder.0.join("settings.json"), folder.0.join("aside"));
    let hide = || {
        std::fs::rename(&file, &aside).unwrap();
        std::fs::create_dir(&file).unwrap();
    };
    let show = || {
        std::fs::remove_dir(&file).unwrap();
        std::fs::rename(&aside, &file).unwrap();
    };
    let muted = || Fake {
        mics: vec![mic("a", true)],
        ..pc()
    };
    hide();
    let mut hub = folder.hub(muted());
    assert!(hub.awake.is_none() && hub.wait() == Some(Duration::from_secs(WAITS)));
    assert!(!set(&mut hub, "taskbar", false), "it would be lost");
    show();
    hub.look();
    assert_eq!(
        (hub.awake.map(|a| a.minutes), hub.world.holds),
        (Some(120), Some(false))
    );
    assert!(hub.guarded.is_some() && !hub.kept.screen && !hub.unkept);
    // What the person did meanwhile stands, and the rest is as it was: each of the two for itself.
    hide();
    let mut hub = folder.open(muted());
    choose(&mut hub, 30);
    assert_eq!(hub.world.holds, Some(true));
    show();
    hub.look();
    assert_eq!(
        (hub.awake.map(|a| a.minutes), hub.world.holds),
        (Some(30), Some(false))
    );
    assert!(hub.guarded.is_some() && hub.kept.last == 30);
    assert!(on_disk(&folder).is_some_and(|on| on.muted && on.awake == hub.awake));
    hide();
    let mut hub = folder.open(muted());
    press(&mut hub, "mic");
    press(&mut hub, "dark");
    show();
    hub.look();
    assert_eq!(hub.awake.map(|a| a.minutes), Some(30));
    assert!(hub.guarded.is_none() && !on(&hub).0[2], "it was turned off");
    assert!(on_disk(&folder).is_some_and(|on| !on.muted && on.awake == hub.awake));
}

#[test]
fn a_setting_that_was_given_up_is_not_set_later() {
    let folder = Folder::new("given-up");
    let mut hub = folder.open(pc());
    let (claim, (answer, answered)) = (Claim::default(), channel());
    assert!(claim.take() && !claim.take());
    hub.hear(Order::Set("screen".into(), Value::On(false), claim, answer));
    assert!(answered.try_recv().is_err() && hub.kept.screen);
}

#[test]
fn it_goes_on_after_the_pc_slept() {
    let folder = Folder::new("slept");
    let mut hub = folder.open(pc());
    choose(&mut hub, 30);
    hub.hear(Order::Close);
    // Windows gave it up.
    hub.world.holds = None;
    hub.hear(Order::Woke);
    assert_eq!(hub.world.holds, Some(true));
    warnings();
    hub.world.broken = true;
    hub.hear(Order::Woke);
    assert_eq!((hub.awake, warnings()), (None, 1));
    assert!(on_disk(&folder).is_none());
    // And not where it is over by then, or was never on.
    hub.world.broken = false;
    hub.hear(Order::Woke);
    assert_eq!(hub.world.holds, None);
    hub.hear(Order::Open(Remote::default(), channel().0));
    choose(&mut hub, 30);
    hub.world.now += 30 * 60;
    hub.hear(Order::Woke);
    assert_eq!((hub.awake, hub.world.holds), (None, None));
}

#[test]
fn one_that_comes_and_is_not_muted_is_said_and_tried_again_soon() {
    let folder = Folder::new("loud");
    let mut hub = folder.open(pc());
    press(&mut hub, "mic");
    hub.hear(Order::Close);
    warnings();
    hub.world.broken = true;
    hub.world.mics.push(mic("c", false));
    hub.hear(Order::Devices);
    hub.look();
    assert_eq!((warnings(), hub.wait()), (1, Some(LOOKS)));
    hub.world.broken = false;
    hub.look();
    assert_eq!((hub.world.mics[2].muted, hub.wait()), (Some(true), None));
}

#[test]
fn one_that_was_away_is_muted_when_it_is_back() {
    let folder = Folder::new("back");
    let mut hub = folder.open(pc());
    press(&mut hub, "mic");
    hub.hear(Order::Close);
    assert_eq!(hub.world.watched.len(), 2);
    // Gone and back before anyone looked.
    hub.world.mics[0].muted = Some(false);
    hub.hear(Order::Gone("a".into()));
    assert_eq!(hub.world.mics[0].muted, Some(true));
    let away = hub.world.mics.remove(0);
    hub.hear(Order::Gone("a".into()));
    assert_eq!(hub.world.watched, HashSet::from(["b".to_string()]));
    hub.world.mics.push(Mic {
        muted: Some(false),
        ..away
    });
    hub.hear(Order::Devices);
    assert!(hub.world.mics.iter().all(|m| m.muted == Some(true)) && hub.world.watched.len() == 2);
}

#[test]
fn one_that_is_turned_on_elsewhere_ends_it_also_with_the_panel_closed() {
    let folder = Folder::new("elsewhere");
    let mut hub = folder.open(pc());
    press(&mut hub, "mic");
    hub.hear(Order::Close);
    hub.world.mics[1].muted = Some(false);
    hub.hear(Order::Devices);
    assert!(hub.guarded.is_none() && !hub.world.listens && hub.world.watched.is_empty());
    assert_eq!(hub.world.mics[1].muted, Some(false));
    assert!(
        on_disk(&folder).is_none(),
        "nor is it on again after a restart"
    );
}

#[test]
fn one_that_is_turned_on_and_taken_away_at_once_ends_it_too() {
    let folder = Folder::new("at-once");
    let mut hub = folder.open(pc());
    press(&mut hub, "mic");
    let first = hub.turn;
    hub.world.mics.remove(0);
    hub.hear(Order::Heard("a".into(), first));
    assert!(hub.guarded.is_none());
    hub.world.mics.push(mic("c", false));
    hub.hear(Order::Gone("a".into()));
    assert_eq!(hub.world.mics[1].muted, Some(false));
    // What is heard of an earlier time, or of another one, does not end this.
    press(&mut hub, "mic");
    hub.hear(Order::Heard("c".into(), first));
    hub.hear(Order::Heard("a".into(), hub.turn));
    assert!(hub.guarded.is_some() && on(&hub).0[2]);
    // Also where it was missed before that is heard.
    hub.world.mics.remove(0);
    hub.hear(Order::Look);
    hub.hear(Order::Heard("b".into(), hub.turn));
    assert!(hub.guarded.is_none());
}

#[test]
fn after_a_restart_nothing_is_muted_before_it_is_known_what_the_person_did() {
    let folder = Folder::new("restart");
    let mut hub = folder.open(pc());
    press(&mut hub, "mic");
    let blind = |mics| Fake {
        blind: true,
        mics,
        ..pc()
    };
    // The person turned one on meanwhile.
    let mut hub = folder.hub(blind(vec![mic("a", false), mic("b", true)]));
    assert!(hub.guarded.is_none() && hub.wait().is_some());
    assert!(
        on_disk(&folder).is_some_and(|on| on.muted),
        "not forgotten either"
    );
    hub.world.blind = false;
    hub.look();
    assert_eq!(
        (hub.world.mics[0].muted, hub.guarded.is_none(), hub.wait()),
        (Some(false), true, None)
    );
    assert!(on_disk(&folder).is_none());
    // And here none.
    press(&mut folder.open(pc()), "mic");
    let mut hub = folder.hub(blind(vec![mic("a", true)]));
    hub.world.blind = false;
    hub.look();
    assert!(hub.guarded.is_some() && hub.world.listens && hub.wait().is_none());
}

#[test]
fn what_is_told_is_heard_also_where_looking_takes_long() {
    let folder = Folder::new("slow");
    let mut hub = folder.open(pc());
    hub.world.slow = LOOKS;
    hub.look();
    assert!(hub.due() > Some(Duration::ZERO));
}

#[test]
fn muted_is_said_only_where_it_is_known() {
    let folder = Folder::new("known");
    let mut hub = folder.open(pc());
    hub.world.mics[1].muted = None;
    warnings();
    press(&mut hub, "mic");
    let card = &cards(&hub).0[2];
    assert_eq!(
        (card.on, card.enabled, card.note.as_str()),
        (false, true, "无法确认是否静音")
    );
    assert_eq!((warnings(), hub.world.mics[0].muted), (1, Some(true)));
    hub.hear(Order::Close);
    assert_eq!(
        hub.wait(),
        Some(Duration::from_secs(WAITS)),
        "it is tried again"
    );
    hub.world.mics[1].muted = Some(false);
    hub.look();
    assert_eq!((hub.world.mics[1].muted, hub.wait()), (Some(true), None));
    // One that was read before and is not now.
    hub.world.mics[0].muted = None;
    hub.look();
    assert_eq!(hub.wait(), Some(Duration::from_secs(WAITS)));
    hub.world.mics[0].muted = Some(true);
    hub.look();
    assert_eq!(hub.wait(), None);
    // The same where there is no list.
    hub.world.blind = true;
    hub.look();
    assert!(hub.wait().is_some() && hub.guarded.is_some());
    let (done, _opened) = channel();
    hub.hear(Order::Open(Remote::default(), done));
    assert!(!on(&hub).0[2]);
}

#[test]
fn it_is_said_once_that_windows_does_not_tell_of_new_ones() {
    let folder = Folder::new("deaf");
    let mut hub = folder.open(Fake { deaf: true, ..pc() });
    warnings();
    press(&mut hub, "mic");
    hub.look();
    assert_eq!((on(&hub).0[2], warnings()), (true, 1));
    hub.hear(Order::Close);
    assert!(hub.wait().is_some());
    // One that came is found with the next look, and then Windows tells again.
    hub.world.mics.push(mic("c", false));
    hub.world.deaf = false;
    hub.look();
    assert_eq!(
        (hub.world.mics[2].muted, hub.world.listens, hub.wait()),
        (Some(true), true, None)
    );
}

/// Every sign is there when a tree shows it, also the one of a muted microphone.
#[test]
fn no_sign_is_a_blank_square() {
    let folder = Folder::new("signs");
    let mut hub = folder.open(pc());
    press(&mut hub, "mic");
    press(&mut hub, "mic");
    let sent = ft_plugin_guest::sent();
    let mut screen = Screen::default();
    let trees = sent
        .iter()
        .filter(|(m, _)| matches!(m, FromPlugin::Ui { .. }))
        .count();
    assert_eq!(trees, 3);
    for message in &sent {
        screen.take([message]);
        if matches!(message.0, FromPlugin::Ui { .. }) {
            assert_eq!(
                screen
                    .pictures()
                    .filter(|(_, bytes)| bytes.is_some())
                    .count(),
                3
            );
        }
    }
}

/// The store's pictures, with `tools/shots.ps1`.
#[test]
#[ignore = "writes the store's pictures"]
fn store_shots() {
    let Some(mut shots) = ft_plugin_run::shots::Shots::of("quick-switches") else {
        return;
    };
    let folder = Folder::new("shots");
    // 20:46, as on every one of them.
    let mut hub = folder.open(Fake {
        now: 20 * 3600 + 46 * 60,
        ..pc()
    });
    let mut shoot = |name, typed| {
        shots.take(ft_plugin_guest::sent());
        shots.save(name, typed);
    };
    choose(&mut hub, LENGTHS[1]);
    hub.world.now += 18 * 60;
    hub.look();
    shoot("awake", "");
    hub.hear(Order::Input("45".into()));
    shoot("typed", "45");
    hub.hear(Order::Input(String::new()));
    press(&mut hub, "mic");
    press(&mut hub, "dark");
    shoot("muted", "");
}
