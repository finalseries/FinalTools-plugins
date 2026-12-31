use std::collections::{BTreeMap, BTreeSet};

use safe_read::facts::About;
use safe_read::{Card, Content, Why};

use super::*;

const NONE: [Id; 0] = [];

const fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

fn file(name: &str) -> Subject {
    Subject {
        what: What::File,
        path: Some(format!(r"C:\{name}").into()),
        name: name.into(),
        title: name.into(),
        size: None,
        modified: None,
        id: Vec::new(),
    }
}

fn view(name: &str, state: State) -> View {
    View {
        state,
        ..loading(&file(name))
    }
}

/// Content that says whose it is.
fn content(name: &str) -> State {
    State::Content(Content {
        parts: vec![name.as_bytes().into()],
        ..Content::default()
    })
}

fn card() -> State {
    State::Card(Card::of(Some(Why::Empty), About::File))
}

struct Test {
    desk: Desk,
    now: Instant,
    /// The files that are read, by their numbers.
    loads: BTreeMap<Load, String>,
    open: BTreeSet<Id>,
    left: u32,
}

impl Test {
    fn new() -> Test {
        Test {
            desk: Desk::default(),
            now: Instant::now(),
            loads: BTreeMap::new(),
            open: BTreeSet::new(),
            left: 0,
        }
    }

    /// Does what it is told. Which windows were drawn, and whether that was the last one.
    fn act(&mut self, effects: Vec<Effect>) -> Vec<Id> {
        let mut drawn = Vec::new();
        for effect in effects {
            match effect {
                Effect::Start(load, selected) => {
                    let name = match selected {
                        Selected::File(path) | Selected::Folder(path) => {
                            path.file_name().unwrap().to_str().unwrap().into()
                        }
                        Selected::Skipped(name) => format!("skipped {name}"),
                        Selected::Item { name, .. } | Selected::Place { name, .. } => name,
                    };
                    assert!(self.loads.insert(load, name).is_none());
                }
                Effect::Again(load, _) => assert!(self.loads.contains_key(&load)),
                Effect::End(load) => assert!(self.loads.remove(&load).is_some()),
                Effect::Draw(id) => {
                    self.open.insert(id);
                    drawn.push(id);
                }
                // One that closes before there is anything to see was never there.
                Effect::Gone(id) => drop(self.open.remove(&id)),
                Effect::Left => self.left += 1,
                Effect::Empty => assert!(self.open.is_empty() && self.loads.is_empty()),
            }
        }
        drawn
    }

    fn press(&mut self, name: &str) -> Vec<Id> {
        let effects = self.desk.show(file(name), 1, Some(self.now), self.now);
        self.act(effects)
    }

    fn follow(&mut self, name: &str) -> Vec<Id> {
        let effects = self.desk.show(file(name), 1, None, self.now);
        self.act(effects)
    }

    fn load(&self, name: &str) -> Load {
        let mut loads = self.loads.iter().filter(|(_, n)| *n == name);
        *loads.next_back().unwrap().0
    }

    fn said(&mut self, load: Load, view: View) -> Vec<Id> {
        let effects = self.desk.seen(load, view, self.now);
        self.act(effects)
    }

    fn reads(&mut self, name: &str) -> Vec<Id> {
        self.said(self.load(name), view(name, content(name)))
    }

    fn wait(&mut self, time: Duration) -> Vec<Id> {
        self.now += time;
        let effects = self.desk.tick(self.now);
        self.act(effects)
    }

    fn close(&mut self, id: Id) {
        self.now += ms(1);
        let effects = self.desk.close(id, self.now);
        self.act(effects);
    }

    fn pin(&mut self, id: Id) -> bool {
        let effects = self.desk.pin(id);
        let done = effects.is_some();
        self.act(effects.unwrap_or_default());
        done
    }

    fn reload(&mut self, id: Id) {
        let effects = self.desk.reload(id, self.now);
        self.act(effects);
    }

    fn front(&self, id: Id) -> (&str, &State) {
        let front = self.desk.window(id).unwrap().front.as_ref().unwrap();
        (&front.view.name, &front.view.state)
    }

    /// With a window that shows the content of this file.
    fn open(name: &str) -> (Test, Id) {
        let mut test = Test::new();
        test.press(name);
        let drawn = test.reads(name);
        (test, drawn[0])
    }
}

#[test]
fn what_is_there_in_time_is_seen_at_once() {
    for (after, first) in [(100, false), (150, false), (160, true), (3_000, true)] {
        for state in [content("a"), card()] {
            let mut test = Test::new();
            assert_eq!(test.press("a"), NONE);
            assert_eq!(
                test.desk.due(),
                Some(test.now + ms(151)),
                "it is looked at then"
            );
            let drawn = test.wait(ms(after));
            assert_eq!(!drawn.is_empty(), first, "{after}");
            if first {
                assert_eq!(test.front(drawn[0]), ("a", &State::Loading));
            }
            let drawn = test.said(test.load("a"), view("a", state.clone()));
            assert_eq!(test.front(drawn[0]), ("a", &state));
        }
    }
}

#[test]
fn what_is_made_ready_is_what_is_seen_once_its_time_has_come() {
    let mut test = Test::new();
    assert_eq!(test.press("a"), NONE, "nothing is seen yet");
    let id = test.desk.active().unwrap();
    test.follow("b");
    let (subject, view) = test.desk.awaited(id).unwrap();
    assert_eq!((subject, &view.state), (&file("b"), &State::Loading));
    assert_eq!(test.wait(ms(200)), [id]);
    let front = test.desk.window(id).unwrap().front.as_ref().unwrap();
    assert_eq!((&front.view, front.run), (&view, FIRST));
    assert!(test.desk.awaited(id).is_none());
}

#[test]
fn it_counts_from_when_the_key_went_down() {
    let mut test = Test::new();
    let pressed = test.now;
    test.now += ms(60);
    let effects = test.desk.show(file("a"), 1, Some(pressed), test.now);
    test.act(effects);
    assert_eq!(test.wait(ms(90)), NONE);
    assert_eq!(test.wait(ms(1)).len(), 1);
}

#[test]
fn only_the_last_of_many_is_seen_and_what_was_before_not_for_long() {
    let (mut test, id) = Test::open("a");
    test.follow("b");
    assert_eq!(test.front(id), ("a", &content("a")));
    let b = test.load("b");
    test.wait(ms(100));
    test.follow("c");
    // The time is that of the one that is waited for.
    test.wait(ms(100));
    assert_eq!(test.front(id).0, "a");
    test.wait(ms(51));
    assert_eq!(test.front(id), ("c", &State::Loading));
    assert_eq!(test.said(b, view("b", content("b"))), NONE);
    assert_eq!(test.said(b, view("b", card())), NONE);
    assert_eq!(test.front(id), ("c", &State::Loading));
    assert_eq!(test.loads.len(), 1, "nothing else is read");
    test.reads("c");
    assert_eq!(test.front(id), ("c", &content("c")));
}

#[test]
fn a_closed_one_opens_again_only_for_a_key_that_came_later() {
    let mut test = Test::new();
    test.press("a");
    let (a, id) = (test.load("a"), test.desk.active().unwrap());
    let before = test.now;
    test.close(id);
    assert_eq!((test.left, test.loads.len()), (1, 0));
    assert_eq!(test.said(a, view("a", content("a"))), NONE);
    test.follow("b");
    let effects = test.desk.show(file("b"), 1, Some(before), test.now);
    assert_eq!(effects, [], "that was before");
    assert_eq!(test.wait(ms(10_000)), NONE);
    assert!(test.open.is_empty());
    test.press("a");
    let again = test.desk.active().unwrap();
    assert_ne!(again, id);
    assert!(test.desk.window(again).unwrap().front.is_none(), "all new");
    // Closed by the selection, nobody has to tell the selection.
    let effects = test.desk.close_active();
    test.act(effects);
    assert_eq!(test.left, 1);
}

#[test]
fn a_pin_keeps_what_is_seen() {
    // While it is read.
    let mut test = Test::new();
    test.press("a");
    let id = test.wait(ms(200))[0];
    assert!(test.pin(id));
    assert_eq!((test.desk.active(), test.left), (None, 1));
    test.follow("b");
    test.reads("a");
    assert_eq!(test.front(id), ("a", &content("a")));

    // While the next one is on its way, and not seen yet.
    let (mut test, id) = Test::open("a");
    test.follow("b");
    test.wait(ms(140));
    test.pin(id);
    test.wait(ms(500));
    assert_eq!(test.front(id), ("a", &content("a")));
    assert_eq!(test.loads.values().collect::<Vec<_>>(), ["a"]);
    // And when it is.
    let (mut test, id) = Test::open("a");
    test.follow("b");
    test.wait(ms(160));
    test.pin(id);
    test.reads("b");
    assert_eq!(test.front(id), ("b", &content("b")));

    // A key opens another one, and what is said of the selection is of that.
    test.press("b");
    let other = test.reads("b")[0];
    assert_ne!(other, id);
    let effects = test.desk.close_active();
    test.act(effects);
    assert_eq!(test.open, BTreeSet::from([id]));
}

#[test]
fn there_are_so_many_pins_and_no_more() {
    let mut test = Test::new();
    let mut ids = Vec::new();
    for n in 0..MOST {
        assert!(!test.desk.is_full());
        test.press(&n.to_string());
        let id = test.reads(&n.to_string())[0];
        assert!(test.pin(id));
        ids.push(id);
    }
    assert!(test.desk.is_full());
    test.press("x");
    let last = test.reads("x")[0];
    assert!(!test.pin(last));
    assert_eq!(test.desk.active(), Some(last), "it goes on as it was");
    test.follow("y");
    test.reads("y");
    test.close(ids[2]);
    assert!(test.pin(last));
    assert_eq!(test.front(last).0, "y");
}

#[test]
fn read_again_it_does_not_flicker_and_keeps_the_size() {
    let (mut test, id) = Test::open("a");
    assert!(test.desk.window(id).unwrap().sizes);
    let run = |test: &Test| test.desk.window(id).unwrap().front.as_ref().unwrap().run;
    let first = run(&test);
    for _ in 0..5 {
        test.reload(id);
        let a = test.load("a");
        assert_eq!(test.said(a, view("a", State::Loading)), NONE);
        test.wait(ms(20));
        assert_eq!(test.front(id), ("a", &content("a")));
    }
    test.said(test.load("a"), view("a", content("new")));
    assert_eq!(test.front(id), ("a", &content("new")));
    assert_eq!(run(&test), first + 1, "it is another one, once");
    assert!(!test.desk.window(id).unwrap().sizes);
    assert_eq!(test.wait(ms(1_000)), NONE);
    // It takes long.
    test.reload(id);
    test.said(test.load("a"), view("a", State::Loading));
    test.wait(ms(151));
    assert_eq!(test.front(id), ("a", &State::Loading));
    // The next file gives the window its size again.
    test.follow("b");
    test.reads("b");
    assert!(test.desk.window(id).unwrap().sizes);
}

#[test]
fn a_skipped_kind_counts_at_once_but_for_what_is_pinned() {
    let skip = |skip: &[&str]| Rules {
        skip: skip.iter().map(|s| s.to_string()).collect(),
        ..Rules::default()
    };
    let (mut test, pinned) = Test::open("a.gif");
    test.pin(pinned);
    test.press("b.gif");
    let active = test.reads("b.gif")[0];
    let effects = test.desk.set(skip(&["gif"]), test.now);
    test.act(effects);
    assert!(test.loads.values().any(|n| n == "skipped b.gif"));
    test.said(test.load("skipped b.gif"), view("b.gif", card()));
    assert_eq!(test.front(active), ("b.gif", &card()));
    assert_eq!(test.front(pinned), ("a.gif", &content("a.gif")));
    test.reload(pinned);
    test.said(test.load("skipped a.gif"), view("a.gif", card()));
    assert_eq!(test.front(pinned), ("a.gif", &card()));
    assert!(!test.desk.window(pinned).unwrap().sizes);
    let effects = test.desk.set(skip(&[]), test.now);
    test.act(effects);
    test.reads("b.gif");
    assert_eq!(test.front(active), ("b.gif", &content("b.gif")));
    // Set to the same again it is not read again.
    assert_eq!(test.desk.set(skip(&["txt"]), test.now), []);
}

#[test]
fn what_is_read_again_stays_while_another_is_on_its_way() {
    let (mut test, one) = Test::open("a");
    let load = test.load("a");
    test.reload(one);
    test.said(load, loading(&file("a")));
    test.now += ms(100);
    test.follow("b");
    test.now += ms(51);
    let effects = test.desk.tick(test.now);
    assert_eq!(test.act(effects), NONE);
    assert_eq!(test.front(one), ("a", &content("a")));
    // And nobody is woken for it.
    assert_eq!(test.desk.due(), Some(test.now + ms(100)));
    // Without the other its time is up.
    test.pin(one);
    let effects = test.desk.tick(test.now);
    assert_eq!(test.act(effects), [one]);
    assert_eq!(test.front(one), ("a", &State::Loading));
}

#[test]
fn what_is_liked_is_of_the_window_and_of_those_after() {
    let (mut test, one) = Test::open("a");
    test.pin(one);
    test.press("b");
    let two = test.reads("b")[0];
    test.desk.like(one, "wrap", 1);
    let likes = |test: &Test, id| test.desk.window(id).unwrap().likings.clone();
    assert_eq!(likes(&test, one)["wrap"], 1);
    test.reload(two);
    assert!(likes(&test, two).is_empty());
    // Of another thing, and that takes nothing back.
    test.desk.like(two, "lines", 0);
    test.follow("c");
    // What is seen until there is something of the other is as it was, also if it is kept then.
    assert_eq!(likes(&test, two), Likings::from([("lines".into(), 0)]));
    test.reads("c");
    let both = Likings::from([("lines".into(), 0), ("wrap".into(), 1)]);
    assert_eq!(likes(&test, two), both);
    assert_eq!(test.desk.rules().likings, both);
    assert_eq!(likes(&test, one).len(), 1);
}

/// In any order, and with every answer at any time. The numbers come from a sequence, so that a failure comes again.
#[test]
fn five_thousand_things_in_any_order() {
    let mut test = Test::new();
    let mut seed = 0x2545_F491_4F6C_DD1D_u64;
    let mut any = move |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % n
    };
    let mut wanted: Option<String> = None;
    for step in 0..5_000 {
        test.now += ms(any(120));
        let effects = test.desk.tick(test.now);
        test.act(effects);
        let name = format!("{step}.{}", ["txt", "gif"][any(2) as usize]);
        let ids: Vec<Id> = test.open.iter().copied().collect();
        let id = (!ids.is_empty()).then(|| ids[any(ids.len() as u64) as usize]);
        match (any(9), id) {
            (0 | 1, _) => {
                test.press(&name);
                wanted = Some(name);
            }
            (2 | 3, _) => {
                test.follow(&name);
                if test.desk.active().is_some() {
                    wanted = Some(name);
                }
            }
            (4, Some(id)) => {
                let pins = |t: &Test| t.desk.windows.values().filter(|w| w.pinned).count();
                let (before, name) = (pins(&test), test.front(id).0.to_string());
                let done = test.pin(id);
                assert_eq!(test.front(id).0, name);
                assert!(done || before == MOST);
                assert!(pins(&test) <= MOST);
            }
            (5, Some(id)) => test.reload(id),
            (6, Some(id)) => test.close(id),
            (7, _) => {
                let mut rules = Rules::default();
                if any(2) == 0 {
                    rules.skip.push("gif".into());
                }
                let effects = test.desk.set(rules, test.now);
                test.act(effects);
            }
            _ => {}
        }
        // Some of what is read says something, and some that is not wanted any more.
        for load in 1..=test.desk.numbers {
            let known = test.loads.get(&load).cloned();
            if any(3) != 0 || (known.is_none() && any(40) != 0) {
                continue;
            }
            let name = known.clone().unwrap_or("old".into());
            let name = name.strip_prefix("skipped ").unwrap_or(&name);
            let state = match any(4) {
                0 => State::Loading,
                1 => card(),
                _ => content(name),
            };
            let drawn = test.said(load, view(name, state));
            assert!(known.is_some() || drawn.is_empty());
        }
        for (id, window) in &test.desk.windows {
            if let Some(front) = &window.front {
                let name = front.subject.name.to_str().unwrap();
                assert_eq!(front.view.name, name);
                if let State::Content(content) = &front.view.state {
                    assert_eq!(&*content.parts[0], name.as_bytes());
                }
            }
            assert_eq!(!window.pinned, test.desk.active() == Some(*id));
        }
        if let Some(window) = test.desk.active().map(|id| &test.desk.windows[&id]) {
            let front = window.front.as_ref().map(|f| &f.subject.name);
            let last = window.next.as_ref().map(|n| &n.subject.name).or(front);
            assert_eq!(last.unwrap().to_str(), wanted.as_deref());
        }
        let seen: BTreeSet<Id> = test
            .desk
            .windows
            .iter()
            .filter(|(_, w)| w.front.is_some())
            .map(|(&id, _)| id)
            .collect();
        assert_eq!(seen, test.open);
    }
    for id in test.desk.windows().collect::<Vec<_>>() {
        test.close(id);
    }
    assert!(test.open.is_empty() && test.loads.is_empty());
}

#[test]
fn folders_drives_and_what_is_windows_own_are_chosen_as_that() {
    let of = |what, path: Option<&str>, title: &str, id: &str| {
        let subject = Subject {
            what,
            path: path.map(Into::into),
            title: title.into(),
            id: id.encode_utf16().collect(),
            ..file("a.b")
        };
        (selected(&subject, false), loading(&subject).name)
    };
    let folder = of(What::Folder, Some(r"C:\a.b"), "x", "");
    assert_eq!(folder, (Selected::Folder(r"C:\a.b".into()), "a.b".into()));
    // A drive is called as File Explorer has it.
    let drive = of(What::Folder, Some(r"C:\"), "系统 (C:)", "");
    assert_eq!(drive, (Selected::Folder(r"C:\".into()), "系统 (C:)".into()));
    for (id, place) in [
        ("::{20D04FE0-3AEA-1069-A2D8-08002B30309D}", Place::Computer),
        ("::{645ff040-5081-101b-9f08-00aa002f954e}", Place::Bin),
    ] {
        let name = "名称".to_string();
        let own = of(What::Other, None, "名称", id).0;
        assert_eq!(own, Selected::Place { place, name });
        // What is in it is not it.
        let inside = of(What::Other, None, "名称", &format!(r"{id}\x")).0;
        assert!(matches!(inside, Selected::Item { .. }));
    }
}

impl Test {
    fn beside(&mut self, number: u32, name: &str) -> Vec<Id> {
        let effects = self.desk.beside(number, file(name), self.now);
        self.act(effects)
    }

    fn beside_over(&mut self) {
        let effects = self.desk.beside_over();
        self.act(effects);
    }
}

#[test]
fn beside_the_results_only_what_was_asked_for_last_is_told() {
    let mut test = Test::new();
    assert_eq!(test.beside(1, "a"), NONE);
    assert_eq!((test.desk.beside_seen(), test.desk.due()), (None, None));
    // FinalTools says itself that it is read, however long that takes.
    assert_eq!(test.wait(ms(5_000)), NONE);
    assert_eq!(
        test.said(test.load("a"), view("a", State::Loading)),
        NONE,
        "that is nothing to be seen"
    );
    assert_eq!(test.desk.beside_seen(), None);
    assert_eq!(test.reads("a"), [BESIDE]);
    assert_eq!(test.desk.beside_seen(), Some(1));

    test.beside(2, "b");
    let b = test.load("b");
    assert_eq!(test.front(BESIDE).0, "a", "it stays until there is more");
    assert_eq!(test.desk.beside_seen(), None, "but it is not the second");
    test.beside(3, "c");
    assert_eq!(test.said(b, view("b", content("b"))), NONE);
    // Nobody has the first one open any more, though it is still seen.
    assert_eq!(test.loads.values().collect::<Vec<_>>(), ["c"]);
    assert_eq!(test.front(BESIDE), ("a", &content("a")));
    assert_eq!(test.desk.beside_seen(), None);
    test.said(test.load("c"), view("c", card()));
    assert_eq!(test.desk.beside_seen(), Some(3));
    assert_eq!(test.loads.values().collect::<Vec<_>>(), ["c"]);

    test.beside(4, "d");
    test.beside_over();
    assert!(test.loads.is_empty() && test.desk.window(BESIDE).is_none());
    assert_eq!(test.desk.beside_seen(), None);
    test.beside(5, "d");
    assert!(test.desk.window(BESIDE).unwrap().front.is_none(), "all new");
    test.reads("d");
    assert_eq!(test.desk.beside_seen(), Some(5));
}

#[test]
fn beside_the_results_it_goes_on_whatever_the_others_do() {
    let (mut test, id) = Test::open("a");
    test.beside(1, "b");
    assert_ne!(id, BESIDE);
    assert_eq!(
        (test.desk.active(), test.desk.waits(test.load("b"))),
        (Some(id), Some(BESIDE))
    );
    // The one that follows waits no longer for that.
    test.follow("c");
    assert_eq!(test.desk.due(), Some(test.now + ms(151)));
    test.reads("b");
    assert_eq!((test.front(BESIDE).0, test.front(id).0), ("b", "a"));
    assert_eq!(test.wait(ms(200)), [id]);
    assert!(test.pin(id));
    let effects = test.desk.close_active();
    assert_eq!(effects, [], "it follows no selection");
    test.close(id);
    assert_eq!(test.front(BESIDE), ("b", &content("b")));
    assert_eq!(test.desk.window(BESIDE).unwrap().total, 0);

    // Nor do they close with it.
    test.press("d");
    let other = test.reads("d")[0];
    test.beside_over();
    assert_eq!(test.desk.active(), Some(other));
    assert_eq!(test.front(other), ("d", &content("d")));
    // It is none of those that can be pinned.
    test.beside(2, "b");
    assert!(!test.desk.is_full());
}

#[test]
fn beside_the_results_only_that_file_is_brought_here() {
    let mut test = Test::new();
    test.beside(1, "a");
    let a = test.load("a");
    test.said(a, view("a", card()));
    assert_eq!(test.desk.fetch(BESIDE), [Effect::Again(a, true)]);
    test.said(a, view("a", State::Fetching));
    assert_eq!(test.desk.beside_seen(), Some(1), "it is the same one");
    // Another one is on its way: then nothing is.
    test.beside(2, "b");
    assert_eq!(test.desk.fetch(BESIDE), []);
}
