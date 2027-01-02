//! A person at a window that is not on the screen, with FinalTools played here.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ft_plugin_guest::core::ui::Event;
use gpui::{point, px, Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext};
use own_window::hosted::LARGE;

use super::{Begin, Board, Page};
use crate::find::EmuDeck;
use crate::hands::{Button, Held, Keys};
use crate::kept::tests::{held, Temporary};
use crate::kept::{Case, Face, Folder, Kept, SPOTS};
use crate::library::News;
use crate::link::code::Code;
use crate::link::tests::{deal, offer, waits};
use crate::link::{Link, Offer};
use crate::picture::dusk;
use crate::play::{From, Order, Play};
use crate::setup::Setup;
use crate::share::Who;
use crate::tiny;
use crate::wall::{middle, NEAR};

mod look;

fn key(name: &str) -> Event {
    Event::Key {
        key: name.into(),
        ctrl: false,
        alt: false,
        shift: false,
        win: false,
        held: false,
    }
}

struct Person<'a> {
    board: Entity<Board>,
    cx: &'a mut VisualTestContext,
}

impl Person<'_> {
    fn new<'a>(own: &Temporary, cx: &'a mut TestAppContext) -> Person<'a> {
        Person::with(own, None, cx)
    }

    fn with<'a>(
        own: &Temporary,
        emudeck: Option<EmuDeck>,
        cx: &'a mut TestAppContext,
    ) -> Person<'a> {
        Person::come(own, emudeck, false, cx)
    }

    /// `friends`: from ES-DE, to play with one.
    fn come<'a>(
        own: &Temporary,
        emudeck: Option<EmuDeck>,
        friends: bool,
        cx: &'a mut TestAppContext,
    ) -> Person<'a> {
        let begin = Begin {
            folder: own.0.join("own"),
            remote: Default::default(),
            setup: Setup {
                deck: emudeck,
                made: Some(own.0.join("Documents/games")),
                ..Setup::default()
            },
            friends,
            test: true,
        };
        // Other threads wake this one.
        cx.executor().allow_parking();
        cx.update(|cx| cx.set_reduce_motion(true));
        let (board, cx) = cx.add_window_view(|_, cx| Board::new(begin, None, cx));
        cx.simulate_resize(gpui::size(px(LARGE.0), px(LARGE.1)));
        let mut person = Person { board, cx };
        person.until(|b| b.all);
        person
    }

    fn is<T>(&mut self, what: impl FnOnce(&Board) -> T) -> T {
        self.board.read_with(self.cx, |b, _| what(b))
    }

    /// Whether this is in what is said, in Chinese.
    fn reads(&mut self, what: &str) -> bool {
        self.is(|b| reads(b, what))
    }

    fn until(&mut self, what: impl Fn(&Board) -> bool) {
        let began = Instant::now();
        loop {
            self.cx.run_until_parked();
            self.board.update(self.cx, |b, cx| {
                b.watch(cx);
                cx.notify();
            });
            self.cx.run_until_parked();
            if self.is(&what) {
                return;
            }
            let page = self.is(|b| b.page);
            assert!(began.elapsed() < Duration::from_secs(20), "{page:?}");
            std::thread::sleep(Duration::from_millis(4));
        }
    }

    fn press(&mut self, name: &str) {
        self.board.update(self.cx, |b, cx| b.event(&key(name), cx));
        self.cx.run_until_parked();
    }

    fn types(&mut self, text: &str) {
        self.board.update(self.cx, |b, cx| b.typed(text, cx));
        self.cx.run_until_parked();
    }

    fn does(&mut self, what: impl FnOnce(&mut Board, &mut gpui::Context<Board>)) {
        self.board.update(self.cx, what);
        self.cx.run_until_parked();
    }

    fn gives(&mut self, path: PathBuf) {
        // What is heard then is not of a search from before.
        self.until(|b| b.done);
        self.does(|b, cx| {
            b.all = false;
            b.add(vec![path], cx);
        });
        self.until(|b| b.all);
    }

    fn name(&mut self) -> String {
        self.is(|b| b.games[b.game().unwrap()].found.name.clone())
    }

    fn click(&mut self, x: f32, y: f32) {
        self.cx
            .simulate_click(point(px(x), px(y)), Modifiers::default());
    }

    /// Plays for a moment, and stands.
    fn plays(&mut self) {
        self.until(|b| {
            b.session.as_ref().is_some_and(|s| {
                let play = s.play.as_ref().unwrap();
                b.page == Page::Play && play.now().number > 6
            })
        });
        self.press("escape");
        self.until(|b| b.page == Page::Pause);
    }
}

fn said_in_chinese(board: &Board) -> String {
    lang::with(lang::Lang::Zh, || board.said())
        .unwrap_or_default()
        .into()
}

fn reads(board: &Board, what: &str) -> bool {
    said_in_chinese(board).contains(what)
}

fn games(own: &Temporary, count: u8) -> PathBuf {
    let place = own.0.join("games");
    fs::create_dir_all(&place).unwrap();
    for n in 0..count {
        fs::write(place.join(format!("Game {n:02}.gb")), tiny::gb(n)).unwrap();
    }
    place
}

#[gpui::test]
fn a_batch_brings_back_a_hidden_game_even_when_its_path_is_already_kept(cx: &mut TestAppContext) {
    let own = Temporary::new();
    let place = games(&own, 5);
    let paths = [3, 1, 4, 0, 2].map(|n| place.join(format!("Game {n:02}.gb")));
    let mut person = Person::new(&own, cx);
    person.gives(paths[0].clone());
    person.does(|b, cx| b.remove(cx));
    assert!(person.is(|b| b.games.is_empty()));
    person.does(|b, cx| {
        b.all = false;
        b.add(paths.to_vec(), cx);
    });
    person.until(|b| b.all);
    assert_eq!(person.is(|b| b.games.len()), 5);
    assert_eq!(Folder::new(&own.0.join("own")).places(), paths);
}

#[gpui::test]
fn games_are_given_found_and_taken_away(cx: &mut TestAppContext) {
    let own = Temporary::new();
    let mut person = Person::new(&own, cx);
    assert!(person.is(|b| b.games.is_empty()));
    person.gives(own.0.join("nothing"));
    assert!(person.reads("没有认得出来的游戏"));

    let place = games(&own, 3);
    person.gives(place.clone());
    assert_eq!(person.is(|b| b.games.len()), 3);
    assert!(person.reads("3 个游戏"));
    assert_eq!(person.name(), "Game 00");

    person.types("02");
    assert_eq!(person.is(|b| (b.page, b.matches.len())), (Page::Results, 1));
    person.types("zz");
    assert!(person.is(|b| b.matches.is_empty() && b.game().is_none()));
    person.press("enter");
    assert_eq!(person.is(|b| b.page), Page::Results);
    person.types("02");
    person.types("");
    // The one that was looked for is in the middle.
    assert_eq!(person.is(|b| b.page), Page::Wall);
    assert_eq!(person.name(), "Game 02");

    person.does(|b, cx| b.remove(cx));
    assert_eq!(person.is(|b| b.games.len()), 2);
    person.gives(place.join("Game 02.gb"));
    assert_eq!(person.is(|b| b.games.len()), 3);
    assert_eq!(person.name(), "Game 02");
}

#[gpui::test]
fn a_game_is_played_and_gone_on_with(cx: &mut TestAppContext) {
    let own = Temporary::new();
    let place = games(&own, 3);
    let mut person = Person::new(&own, cx);
    person.gives(place);
    person.press("right");
    let name = person.name();
    person.press("enter");
    person.plays();
    assert!(person.is(|b| b.grown == 1. && b.was_left(b.game().unwrap())));

    person.does(|b, cx| {
        b.said = None;
        b.keep_spot(cx);
    });
    person.until(|b| b.said.is_some());
    assert!(person.reads("已存下"));
    person.does(|b, cx| b.set_cover(cx));
    person.press("enter");
    person.plays();
    person.press("escape");
    assert_eq!(person.is(|b| b.page), Page::Wall);
    assert_eq!(person.name(), name);
    let id = person.is(|b| b.games[b.game().unwrap()].id.to_string());
    let folder = Folder::new(&own.0.join("own"));
    let kept = folder.read();
    assert_eq!(kept.games[&id].spots.len(), 1);
    assert!(kept.games[&id].played > 0);
    assert!(folder.spot(&id, 1).is_some() && folder.left(&id).unwrap().is_some());

    // From the beginning: where it was is a spot now.
    person.does(|b, cx| b.start_over(cx));
    person.plays();
    assert_eq!(folder.read().games[&id].spots.len(), 2);
    // The same while it stands.
    assert_eq!(person.is(|b| b.page), Page::Pause);
    person.does(|b, cx| b.start_over(cx));
    assert!(person.reads("原来的进度"));
    person.plays();
    assert_eq!(folder.read().games[&id].spots.len(), 3);
    person.does(|b, cx| b.forget_spot(3, cx));
    person.press("spots");
    person.press("escape");
    assert_eq!(person.is(|b| (b.page, b.spots)), (Page::Pause, false));
    person.press("escape");

    // Its spots are looked at before it begins, and one of them is gone on from.
    person.press("spots");
    assert!(person.is(|b| b.page == Page::Pause && b.spots));
    person.does(|b, cx| b.forget_spot(2, cx));
    person.press("enter");
    person.plays();
    // The panel is closed in the middle of it.
    person.press("enter");
    person.until(|b| b.page == Page::Play);
    person.does(|b, _| b.close());
    assert_eq!(folder.read().games[&id].spots.len(), 1);

    // One that was wanted just before the panel was closed is there as well, with a number of its own.
    let mut person = Person::new(&own, person.cx);
    person.until(|b| b.games.len() == 3);
    person.press("enter");
    person.plays();
    person.does(|b, cx| {
        b.keep_spot(cx);
        b.close();
    });
    let numbers =
        |kept: Kept| -> Vec<u32> { kept.games[&id].spots.iter().map(|s| s.number).collect() };
    assert_eq!(numbers(folder.read()), [1, 4]);
    assert!(folder.spot(&id, 4).is_some());

    // The next time it is the first.
    let mut person = Person::new(&own, person.cx);
    person.until(|b| b.games.len() == 3);
    assert_eq!(person.name(), name);
}

#[gpui::test]
fn the_handheld_lights_up_and_another_is_chosen(cx: &mut TestAppContext) {
    let own = Temporary::new();
    let place = games(&own, 1);
    let mut person = Person::new(&own, cx);
    person.gives(place);
    person.press("enter");
    person.until(|b| {
        let play = b.session.as_ref().and_then(|s| s.play.as_ref());
        play.is_some_and(|p| p.now().number > 6)
    });
    let a = mgba_core::button::A;
    person.is(|b| {
        super::lock(&b.reach).test = Some(Held {
            buttons: a,
            ..Held::default()
        });
    });
    person.until(|b| b.session.as_ref().unwrap().held == a);
    person.press("escape");
    person.until(|b| b.page == Page::Pause);
    assert_eq!(person.is(|b| b.session.as_ref().unwrap().held), 0);

    let folder = Folder::new(&own.0.join("own"));
    assert_eq!(person.is(|b| b.cased), 1.);
    assert_eq!(folder.read().case(), Case::Drawn);
    person.does(|b, cx| b.open_cases(cx));
    // The keys go from one to the next, and not beyond the last.
    for case in [Case::Photo, Case::Bare, Case::Bare] {
        person.press("right");
        person.until(|b| b.shown == case && b.cased == 1. && b.photos.are_read());
        assert_eq!(folder.read().case(), case);
    }
    person.press("escape");
    assert_eq!(person.is(|b| (b.page, b.cases)), (Page::Pause, false));
    // Without them the keys go through the last minute again.
    person.press("left");
    assert_eq!(folder.read().case(), Case::Bare);
}

#[gpui::test]
fn one_handheld_comes_after_the_other(cx: &mut TestAppContext) {
    let own = Temporary::new();
    let place = games(&own, 1);
    let mut person = Person::new(&own, cx);
    person.gives(place);
    person.press("enter");
    person.plays();
    person.does(|b, cx| {
        b.set_case(Case::Photo, cx);
        b.step(false);
        assert_eq!((b.was, b.shown, b.cased), (Case::Drawn, Case::Photo, 0.));
        b.step(false);
        let way = b.cased;
        assert!(way > 0. && way < 1.);
        // Another before it is there: nothing jumps.
        b.set_case(Case::Drawn, cx);
        b.step(false);
        assert_eq!((b.was, b.shown), (Case::Drawn, Case::Photo));
        assert!(b.cased >= way);
        while b.shown != Case::Drawn {
            assert!(b.step(false));
        }
        assert_eq!((b.was, b.cased), (Case::Photo, 0.));
    });
    person.until(|b| b.shown == Case::Drawn && b.cased == 1.);
}

#[gpui::test]
fn the_oldest_spot_stays_until_the_new_one_is_written(cx: &mut TestAppContext) {
    let own = Temporary::new();
    let place = games(&own, 1);
    let mut person = Person::new(&own, cx);
    person.gives(place);
    let id = person.is(|b| b.games[0].id.to_string());
    let folder = Folder::new(&own.0.join("own"));
    person.press("enter");
    person.plays();
    for n in 1..=SPOTS {
        person.does(|b, cx| b.keep_spot(cx));
        person.until(|b| b.count_spots(0) == n);
    }
    let first = |b: &Board| b.kept.games[&*b.games[0].id].spots[0].number;
    // Where the next one would be written there is something else.
    let next = own.0.join("own/games").join(&id).join("spot-13.moment");
    fs::create_dir_all(next.join("in the way")).unwrap();
    person.does(|b, cx| {
        b.said = None;
        b.keep_spot(cx);
    });
    person.until(|b| b.said.is_some());
    assert!(person.reads("没能存下"));
    assert_eq!(person.is(|b| (b.count_spots(0), first(b))), (SPOTS, 1));
    assert!(folder.spot(&id, 1).is_some());

    person.does(|b, cx| b.keep_spot(cx));
    person.until(|b| first(b) == 2);
    assert_eq!(folder.read().games[&id].spots.len(), SPOTS);
    assert!(folder.spot(&id, 1).is_none() && folder.spot(&id, 14).is_some());

    // From the beginning it is the same: what is there is not given for what could not be written.
    person.press("escape");
    let next = own.0.join("own/games").join(&id).join("spot-15.moment");
    fs::create_dir_all(next.join("in the way")).unwrap();
    person.does(|b, cx| b.start_over(cx));
    assert!(person.reads("没有从头开始"));
    assert_eq!(person.is(|b| (b.page, first(b))), (Page::Wall, 2));
    assert!(folder.spot(&id, 2).is_some());
}

#[gpui::test]
fn from_the_beginning_nothing_is_lost(cx: &mut TestAppContext) {
    let own = Temporary::new();
    let place = games(&own, 1);
    let mut person = Person::new(&own, cx);
    person.gives(place);
    let id = person.is(|b| b.games[0].id.to_string());
    let folder = Folder::new(&own.0.join("own"));
    let game = own.0.join("own/games").join(&id);
    person.press("enter");
    person.plays();
    person.press("escape");
    // Its picture is not there: the moment is kept with another one.
    fs::remove_file(game.join("left.png")).unwrap();
    person.does(|b, cx| b.start_over(cx));
    person.plays();
    person.press("escape");
    assert!(folder.spot(&id, 1).is_some() && folder.face(&id, Face::Spot(1)).is_some());

    // A moment that is none does not stop the game for good.
    fs::write(game.join("left.moment"), b"no moment").unwrap();
    person.press("enter");
    person.until(|b| b.page == Page::Wall);
    assert!(person.reads("从头开始"));
    person.does(|b, cx| b.start_over(cx));
    person.plays();
    let aside = |n| fs::read(game.join(format!("left-broken-{n}.moment"))).unwrap();
    assert_eq!(aside(1), b"no moment");
    person.press("escape");

    // One that is whole, and that this game was never at. No spot goes for it.
    for _ in person.is(|b| b.count_spots(0))..SPOTS {
        person.press("enter");
        person.plays();
        person.press("escape");
        person.does(|b, cx| b.start_over(cx));
        person.plays();
        person.press("escape");
    }
    let spots = person.is(|b| b.kept.games[&*b.games[0].id].spots.clone());
    assert_eq!(spots.len(), SPOTS);
    folder.put_left(&id, b"of no game", &dusk()).unwrap();
    person.does(|b, cx| b.start_over(cx));
    person.plays();
    assert_eq!(folder.read().games[&id].spots, spots);
    assert!(folder.spot(&id, spots[0].number).is_some());
    assert_eq!(aside(1), b"no moment");
    assert!(!aside(2).is_empty());
    person.press("escape");

    // Its file is gone: where it was left stays as it is.
    let left = folder.left(&id).unwrap();
    fs::remove_file(person.is(|b| b.games[0].found.path.clone())).unwrap();
    person.does(|b, cx| b.start_over(cx));
    assert!(person.reads("打不开"));
    assert_eq!(folder.left(&id).unwrap(), left);
    assert_eq!(folder.read().games[&id].spots, spots);
}

#[gpui::test]
fn fresh_games_match_whole_paths_in_large_selections(cx: &mut TestAppContext) {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;

    let own = Temporary::new();
    let mut person = Person::new(&own, cx);
    person.does(|b, _| {
        let known = |id| crate::kept::Known {
            size: 1,
            changed: 0,
            id,
            gba: false,
            make: None,
        };
        for (path, id) in [
            (r"C:\games\a.gb", "nested"),
            (r"C:\tmp\..\GAMES\z.gb", "sibling"),
            (r"C:\games2\a.gb", "outside"),
            (r"C:\Games\a.gb", "nested"),
            (r"D:\one.gb", "file"),
            (r"relative\a.gb", "relative"),
            (r"\\server\share\a.gb", "unc"),
            (r"\\?\C:\games\a.gb", "verbatim"),
            (r"Ü\a.gb", "unicode"),
            ("\u{fffd}/a.gb", "lossy"),
        ] {
            b.kept.known.insert(path.into(), known(Some(id.into())));
        }
        b.kept.known.insert(r"C:\games\bad.gb".into(), known(None));
        let away = crate::library::Found {
            id: "away".into(),
            name: String::new(),
            path: r"C:\GAMES\psx\disc".into(),
            shape: (4, 3),
            away: Some(crate::esde::Away {
                system: "psx".into(),
                console: String::new(),
                art: None,
            }),
        };
        // The nested selection must not hide later siblings under the same root.
        b.fresh = [
            r"D:\ONE.gb",
            r"C:\games\a.gb",
            "C:/other/../games/.",
            r"C:\GAMES\a.gb",
            "relative",
            r"\\SERVER\share",
            r"\\?\C:\games",
            "ü",
        ]
        .map(PathBuf::from)
        .to_vec();
        b.fresh.push(OsString::from_wide(&[0xd800]).into());
        let mut expected = std::collections::BTreeSet::from(
            [
                "nested", "sibling", "file", "relative", "unc", "verbatim", "unicode", "lossy",
                "away",
            ]
            .map(String::from),
        );
        assert_eq!(b.fresh_games([&away].into_iter()), expected);

        // The same selection is checked again as each batch arrives.
        b.fresh
            .extend((0..240).rev().map(|i| PathBuf::from(format!(r"E:\{i}.gb"))));
        for i in 0..240 {
            b.kept
                .known
                .insert(format!(r"E:\{i}.GB").into(), known(Some(i.to_string())));
            expected.insert(i.to_string());
            if i % 24 == 23 {
                assert_eq!(b.fresh_games([&away].into_iter()), expected);
            }
        }
        let known = std::mem::take(&mut b.kept.known);
        assert_eq!(b.fresh_games([&away].into_iter()), ["away".into()].into());
        b.kept.known = known;
        b.fresh.push(PathBuf::new());
        expected.insert("outside".into());
        assert_eq!(b.fresh_games([&away].into_iter()), expected);
    });
}

#[gpui::test]
fn games_that_are_given_are_found_wherever_they_are(cx: &mut TestAppContext) {
    let own = Temporary::new();
    let place = games(&own, 2);
    let mut person = Person::new(&own, cx);
    person.gives(place.clone());
    // Taken away, and given again under another name.
    person.does(|b, cx| b.remove(cx));
    assert_eq!(person.is(|b| b.games.len()), 1);
    fs::create_dir_all(own.0.join("other")).unwrap();
    let other = own.0.join("other/Another.gb");
    fs::rename(place.join("Game 00.gb"), &other).unwrap();
    person.gives(other);
    assert!(person.is(|b| b.said().unwrap().contains("Another")));
    assert_eq!(person.is(|b| b.games.len()), 2);

    // While one is played, it is said when the wall is there again.
    person.press("enter");
    person.plays();
    let new = own.0.join("other/New.gb");
    fs::write(&new, tiny::gb(9)).unwrap();
    person.does(|b, cx| b.add(vec![new], cx));
    person.until(|b| b.done);
    assert!(person.reads("回到游戏库"));
    person.press("escape");
    assert!(person.reads("已加入「New」"));
    assert_eq!(person.name(), "New");
}

#[gpui::test]
fn all_covers_of_a_search_come_by_themselves(cx: &mut TestAppContext) {
    let own = Temporary::new();
    let place = games(&own, 24);
    let folder = Folder::new(&own.0.join("own"));
    let cover = dusk();
    for n in 0..24 {
        let id = crate::find::id(&tiny::gb(n));
        folder.put_face(&id, Face::Cover, &cover).unwrap();
    }
    let mut person = Person::new(&own, cx);
    person.gives(place);
    let all = |b: &Board| {
        let shown = b.matches.iter().take(20);
        let of = |n: &usize| (b.games[*n].id.clone(), Face::Cover);
        shown.map(of).all(|of| b.faces.is_ready(&of))
    };
    person.types("game");
    // Some at a time. While there are more, the window is told, and paints again.
    for _ in 0..4 {
        assert!(!person.is(|b| b.faces.owes()));
        person.does(|_, cx| cx.notify());
    }
    assert!(person.is(all));
}

#[gpui::test]
fn a_game_that_is_gone_says_so(cx: &mut TestAppContext) {
    let own = Temporary::new();
    let place = games(&own, 1);
    let mut person = Person::new(&own, cx);
    person.gives(place.clone());
    fs::remove_file(place.join("Game 00.gb")).unwrap();
    person.press("enter");
    person.until(|b| b.page == Page::Wall);
    assert!(person.reads("移走"));
    // Why it did not start stays to be read when the language is another one.
    lang::with(lang::Lang::En, || {
        let said = person.is(|b| b.said().unwrap());
        assert_eq!(
            said,
            "Couldn’t open this game’s file. It may have been moved"
        );
    });
}

#[gpui::test]
fn the_wall_is_dragged_zoomed_and_clicked(cx: &mut TestAppContext) {
    let own = Temporary::new();
    let place = games(&own, 20);
    let mut person = Person::new(&own, cx);
    person.gives(place);
    let first = person.name();
    // The one beside it comes to the middle.
    let (x, y) = middle(LARGE);
    person.click(x + 260., y);
    assert_ne!(person.name(), first);
    assert_eq!(person.is(|b| b.page), Page::Wall);

    let before = person.is(|b| b.at.unwrap());
    let from = point(px(500.), px(300.));
    person
        .cx
        .simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    for n in 1..6 {
        let to = point(px(500. - 60. * n as f32), px(300.));
        person
            .cx
            .simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
    }
    std::thread::sleep(Duration::from_millis(90));
    let to = point(px(200.), px(300.));
    person
        .cx
        .simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    let after = person.is(|b| b.at.unwrap());
    assert!(after.x > before.x + 100., "{before:?} {after:?}");
    assert_eq!(person.is(|b| (b.look.x, b.look.y)), (after.x, after.y));

    let wheel = |person: &mut Person, lines: f32| {
        let event = gpui::ScrollEvent {
            position: from,
            delta: gpui::ScrollDelta::Lines(point(0., lines)),
            ..Default::default()
        };
        person.cx.simulate_event(event);
    };
    wheel(&mut person, -3.);
    assert!(person.is(|b| b.look.zoom < 0.9));
    person.press("escape");
    assert_eq!(person.is(|b| b.look.zoom), 1.);
    // Fingers go a little at a time, and get away from there all the same.
    for _ in 0..12 {
        person.does(|b, cx| b.zoom_by(1.01, cx));
    }
    assert!(person.is(|b| b.goal.zoom > 1.1));
    person.press("escape");
    // In one go it ends where it is nearest. Another turn goes in.
    for _ in 0..6 {
        wheel(&mut person, 3.);
    }
    assert_eq!(person.is(|b| (b.page, b.look.zoom)), (Page::Wall, NEAR));
    std::thread::sleep(Duration::from_millis(280));
    wheel(&mut person, 3.);
    assert_eq!(person.is(|b| b.page), Page::Play);
    person.plays();
    person.press("escape");
    // The middle one is played by a click.
    person.click(x, y);
    assert_eq!(person.is(|b| b.page), Page::Play);
}

#[gpui::test]
fn keys_are_chosen_and_kept(cx: &mut TestAppContext) {
    let own = Temporary::new();
    let place = games(&own, 1);
    let mut person = Person::new(&own, cx);
    person.gives(place);
    person.does(|b, cx| b.open_keys(cx));
    person.does(|b, cx| {
        b.asks.ask = Some(Button::A);
        b.take_key(b'K'.into(), cx);
    });
    let kept = Folder::new(&own.0.join("own")).read();
    assert_eq!(Keys::keyboard(&kept.keys).of(Button::A), 0x4b);
    person.does(|b, _| b.asks.ask = Some(Button::B));
    person.press("escape");
    assert_eq!(person.is(|b| b.page), Page::Keys);
    person.press("escape");
    assert_eq!(person.is(|b| b.page), Page::Wall);
    person.does(|b, cx| b.open_keys(cx));
    // Done with it while a button still waits: it does not wait any more.
    person.does(|b, cx| {
        b.asks.ask = Some(Button::B);
        b.close_keys(cx);
    });
    assert_eq!(person.is(|b| b.asks.ask), None);
    person.does(|b, cx| b.open_keys(cx));
    person.does(|b, cx| b.reset_keys(cx));
    assert!(Folder::new(&own.0.join("own")).read().keys.is_empty());
}

/// Whoever has no game of another console is told how they come here; and what was done is seen without leaving.
#[gpui::test]
fn it_is_said_how_other_consoles_come_here(cx: &mut TestAppContext) {
    let own = Temporary::new();
    let deck = crate::esde::tests::deck(&own);
    let mut person = Person::with(&own, None, cx);
    person.does(|b, cx| b.open_consoles(cx));
    assert!(person.is(|b| b.page == Page::Consoles && b.is_bare() && b.roms.is_none()));
    let games = own.0.join("games aside");
    // It need not have ES-DE.
    fs::remove_dir_all(deck.own.join("EmulationStation-DE")).unwrap();
    fs::rename(&deck.games, &games).unwrap();
    let found = deck.clone();
    person.does(|b, _| {
        b.setup.deck = Some(found);
        b.look_for_games();
    });
    person.until(|b| b.done);
    assert!(person.is(|b| b.is_bare() && b.roms.is_some()));
    // What is to be done stays there while it is looked again.
    person.does(|b, _| b.look_for_games());
    assert!(person.is(|b| !b.done && b.looked));
    fs::rename(&games, &deck.games).unwrap();
    person.does(|b, _| b.look_for_games());
    person.until(|b| b.done && !b.is_bare());
    person.press("escape");
    assert_eq!(person.is(|b| b.page), Page::Wall);
}

#[gpui::test]
fn folders_are_made_and_changed_beside_the_panel(cx: &mut TestAppContext) {
    let own = Temporary::new();
    let mut person = Person::new(&own, cx);
    assert!(person.is(|b| b.roms.is_none() && b.games.is_empty()));
    person.does(|b, cx| b.make_folder(cx));
    person.until(|b| b.done);
    let made = person.is(|b| b.roms.clone().unwrap());
    fs::write(made.join("gba/Mine.gba"), tiny::gba()).unwrap();
    person.does(|b, cx| b.other_places(Vec::new(), cx));
    person.until(|b| b.done);
    assert_eq!(person.is(|b| b.games.len()), 1);

    // In the settings: one more, and that one no longer.
    let folder = Folder::new(&own.0.join("own"));
    let more = games(&own, 2);
    folder.add_places(std::slice::from_ref(&more)).unwrap();
    person.does(|b, cx| b.other_places(vec![more], cx));
    person.until(|b| b.done);
    assert_eq!(person.is(|b| b.games.len()), 3);
    assert!(person.reads("2 个游戏"));
    folder.forget_place(&made).unwrap();
    person.does(|b, cx| b.other_places(Vec::new(), cx));
    person.until(|b| b.done);
    assert_eq!(person.is(|b| (b.games.len(), b.roms.clone())), (2, None));
    assert!(made.join("gba/Mine.gba").is_file());
}

#[gpui::test]
fn a_search_that_was_given_up_says_nothing_more(cx: &mut TestAppContext) {
    let own = Temporary::new();
    let place = games(&own, 2);
    let mut person = Person::new(&own, cx);
    person.gives(place);
    assert_eq!(person.is(|b| b.games.len()), 2);
    // It was slower than the one after it, and had found nothing yet.
    let late = |given_up: bool| News::Games {
        games: Vec::new(),
        known: Default::default(),
        all: true,
        old: Arc::new(AtomicBool::new(given_up)),
    };
    person.does(|b, cx| b.hear(late(true), cx));
    assert_eq!(person.is(|b| b.games.len()), 2);
    person.does(|b, cx| b.hear(late(false), cx));
    assert_eq!(person.is(|b| b.games.len()), 0);
}

#[gpui::test]
fn games_are_chosen_by_their_console(cx: &mut TestAppContext) {
    let own = Temporary::new();
    let deck = crate::esde::tests::deck(&own);
    fs::write(deck.games.join("gba/Mine.gba"), tiny::gba()).unwrap();
    let mut person = Person::with(&own, Some(deck), cx);
    person.does(|b, cx| b.open_consoles(cx));
    person.until(|b| b.done);
    // The one with the most first, then by name. What an emulator plays and what is played here is of one console all the same.
    let shelves = person.is(|b| {
        let all = b.shelves().into_iter();
        all.map(|s| (b.called(&s.name).to_owned(), s.games.len()))
            .collect::<Vec<_>>()
    });
    let names = [
        "Game Boy Advance",
        "PlayStation",
        "PlayStation 3",
        "PlayStation Portable",
    ];
    assert_eq!(shelves, names.map(|n| (n.to_string(), 2)));
    person.press("right");
    person.press("right");
    person.press("right");
    person.press("right");
    assert_eq!(person.is(|b| b.shelf), 3);
    person.press("enter");
    assert!(person.is(|b| b.page == Page::Results && b.matches.len() == 2));
    assert!(person.is(|b| b
        .matches
        .iter()
        .all(|n| b.games[*n].console() == "Sony PlayStation Portable")));
    // Back, and what is typed looks among all of them.
    person.press("escape");
    assert_eq!(
        person.is(|b| (b.page, b.only.clone(), b.shelf)),
        (Page::Consoles, None, 3)
    );
    person.press("enter");
    person.types("playstation");
    assert_eq!(person.is(|b| (b.page, b.matches.len())), (Page::Results, 6));
    person.types("");
    assert_eq!(person.is(|b| b.page), Page::Wall);
}

/// Of two that would be called the same each keeps its games, and all of its name.
#[gpui::test]
fn consoles_with_almost_one_name_stay_two(cx: &mut TestAppContext) {
    let own = Temporary::new();
    let deck = crate::esde::tests::deck(&own);
    let mut person = Person::with(&own, Some(deck), cx);
    person.does(|b, cx| b.open_consoles(cx));
    // What it finds would take the place of the names here.
    person.until(|b| b.done);
    person.does(|b, _| {
        let away = b.games.iter_mut().filter_map(|g| g.found.away.as_mut());
        let of = away.filter(|a| a.system == "psx" || a.system == "psp");
        for away in of {
            away.console = match away.system.as_str() {
                "psx" => "Arcade (MAME)".into(),
                _ => "Arcade (FBNeo)".into(),
            };
        }
    });
    let shelves = person.is(|b| {
        let all = b
            .shelves()
            .into_iter()
            .filter(|s| s.name.starts_with("Arcade"));
        all.map(|s| (b.called(&s.name).to_owned(), s.games.len()))
            .collect::<Vec<_>>()
    });
    let names = ["Arcade (FBNeo)", "Arcade (MAME)"];
    assert_eq!(shelves, names.map(|n| (n.to_string(), 2)));
    person.does(|b, cx| b.open_shelf("Arcade (MAME)".into(), cx));
    assert_eq!(person.is(|b| b.matches.len()), 2);
}

#[gpui::test]
fn games_of_other_consoles_go_to_their_emulator(cx: &mut TestAppContext) {
    let own = Temporary::new();
    let deck = crate::esde::tests::deck(&own);
    // Of the three consoles that are played here, one more.
    fs::write(deck.games.join("gba/Mine.gba"), tiny::gba()).unwrap();
    let mut person = Person::with(&own, Some(deck.clone()), cx);
    assert_eq!(person.is(|b| b.games.len()), 8);

    // They are found by their console, and by their own name first.
    person.types("playstation");
    assert_eq!(person.is(|b| b.matches.len()), 6);
    person.types("psp");
    let names = |b: &Board| -> Vec<String> {
        let names = b.matches.iter().map(|n| b.games[*n].found.name.clone());
        names.collect()
    };
    assert_eq!(person.is(names), ["second", "Tower & Sea: 塔"]);
    person.types("tower");
    let sea = person.is(|b| b.game().unwrap());
    // Its cover is as wide as its picture is, and comes by itself.
    assert!(person.is(|b| (b.games[sea].ratio() - 0.6).abs() < 0.01));
    let id = person.is(|b| b.games[sea].id.clone());
    person.until(|b| b.faces.is_ready(&(id.clone(), Face::Cover)));

    // One that could not be handed over was not opened. A test starts nothing.
    let folder = Folder::new(&own.0.join("own"));
    let (file, aside) = (deck.games.join("psp/Tower & Sea.iso"), own.0.join("aside"));
    fs::rename(&file, &aside).unwrap();
    person.press("enter");
    person.until(|b| reads(b, "移走"));
    assert!(person.is(|b| b.starts.is_empty() && b.games[sea].played == 0));
    assert!(folder.read().games.get(&*id).is_none_or(|g| g.played == 0));
    fs::rename(&aside, &file).unwrap();

    // It is handed over once, however often is pressed.
    person.press("enter");
    let first = person.is(|b| b.starts[&id]);
    person.press("enter");
    assert!(person.is(|b| b.starts[&id] == first));
    assert!(person.is(|b| b.session.is_none() && b.page == Page::Results));
    person.until(|b| b.games[sea].played > 0);
    assert!(folder.read().games[&*id].played > 0);
    // Another one does not wait for that.
    person.types("second");
    person.press("enter");
    let second = person.is(|b| b.games[b.game().unwrap()].id.clone());
    person.until(|b| b.kept.games.get(&*second).is_some_and(|g| g.played > 0));
    assert!(person.is(|b| b.starts.len() == 2 && b.starts[&id] == first));
    person.types("tower");
    person.types("");
    assert!(person.is(|b| b.page == Page::Wall && b.game() == Some(sea)));
    assert!(person.is(|b| !b.was_left(sea) && b.others(sea).is_empty()));
    let about = lang::with(lang::Lang::Zh, || person.is(|b| b.about(sea)));
    assert!(about.starts_with("PlayStation Portable · 上次打开 "));

    // As near as it gets, the wheel does not open another window.
    person.does(|b, cx| b.zoom(NEAR, cx));
    person.does(|b, _| b.starts.clear());
    let (x, y) = middle(LARGE);
    for _ in 0..3 {
        person.cx.simulate_event(gpui::ScrollEvent {
            position: point(px(x), px(y)),
            delta: gpui::ScrollDelta::Lines(point(0., 3.)),
            ..Default::default()
        });
    }
    assert!(person.is(|b| b.starts.is_empty() && b.session.is_none()));

    // Taken away, and given again.
    person.does(|b, cx| b.remove(cx));
    assert_eq!(person.is(|b| b.games.len()), 7);
    person.gives(deck.games.join("psp/Tower & Sea.iso"));
    assert_eq!(person.is(|b| b.games.len()), 8);
    assert!(person.reads("已加入「Tower"));

    // One of the three is played here as ever.
    person.types("mine");
    person.press("enter");
    person.plays();
}

#[gpui::test]
fn a_game_of_another_console_is_moved_to_its_folder(cx: &mut TestAppContext) {
    let own = Temporary::new();
    let deck = crate::esde::tests::bare_deck(&own);
    let mine = own.0.join("mine");
    fs::create_dir_all(&mine).unwrap();
    let put = |name: &str| {
        fs::write(mine.join(name), name).unwrap();
        mine.join(name)
    };
    let (psp, disc) = (put("Tower.cso"), put("Sea.iso"));
    let mut person = Person::with(&own, Some(deck.clone()), cx);

    // It is known what the first is for, and the other one is asked about.
    person.does(|b, cx| b.add(vec![disc.clone(), psp.clone()], cx));
    person.until(|b| b.page == Page::Sort);
    assert!(psp.is_file());
    person.press("enter");
    person.until(|b| b.page == Page::Sort && !psp.is_file());
    assert!(deck.games.join("psp/Tower.cso").is_file());
    // The second of all is the PS2. Whoever sees that it is wrong goes back.
    person.press("right");
    person.press("enter");
    assert_eq!(person.is(|b| b.page), Page::Sort);
    person.press("escape");
    assert_eq!(person.is(|b| (b.page, b.sorting.picked)), (Page::Sort, 1));
    // More of them come meanwhile, and what is picked stays.
    let more = put("More.nds");
    person.does(|b, cx| b.add(vec![more.clone()], cx));
    person.until(|b| b.sorting.waits() == 2);
    assert_eq!(person.is(|b| (b.page, b.sorting.picked)), (Page::Sort, 1));
    person.press("enter");
    person.press("enter");
    person.until(|b| b.sorting.is_at("NDS"));
    person.press("escape");
    person.until(|b| b.page == Page::Wall && b.games.len() == 2);
    assert!(!disc.is_file() && deck.games.join("ps2/Sea.iso").is_file());
    person.until(|b| reads(b, "2 个游戏"));
    // Nothing of it is a folder of the person's.
    assert!(Folder::new(&own.0.join("own")).places().is_empty());

    // One of the same name is not written over, and it is said why.
    let again = put("Tower.cso");
    fs::write(&again, "another").unwrap();
    person.does(|b, cx| b.add(vec![again.clone()], cx));
    person.until(|b| b.page == Page::Sort);
    person.press("enter");
    person.until(|b| b.page == Page::Wall);
    assert!(person.reads("同名"));
    assert_eq!(fs::read(&again).unwrap(), b"another");
    let there = fs::read(deck.games.join("psp/Tower.cso")).unwrap();
    assert_eq!(there, b"Tower.cso");

    // Whoever does not want it has it where it was.
    let other = put("Not.nds");
    person.does(|b, cx| b.add(vec![other.clone()], cx));
    person.until(|b| b.page == Page::Sort);
    person.press("escape");
    assert_eq!(person.is(|b| b.page), Page::Wall);
    assert!(other.is_file());
}

#[gpui::test]
fn a_move_that_was_cut_off_is_told_of(cx: &mut TestAppContext) {
    let own = Temporary::new();
    let files = ["A.cue", "A.bin"].map(|n| (own.0.join(n), own.0.join("psx").join(n)));
    fs::create_dir(own.0.join("psx")).unwrap();
    fs::write(&files[0].0, "x").unwrap();
    fs::write(&files[1].1, "x").unwrap();
    let folder = Folder::new(&own.0.join("own"));
    folder.begin_move(&files).unwrap();
    let mut person = Person::new(&own, cx);
    person.until(|b| b.said.is_some());
    let said = person.is(said_in_chinese);
    assert!(said.contains("上次") && said.contains("psx"), "{said}");
}

#[gpui::test]
fn everything_that_was_not_moved_is_told_of(cx: &mut TestAppContext) {
    let own = Temporary::new();
    let deck = crate::esde::tests::bare_deck(&own);
    let games = [("psp", "One.cso"), ("nds", "Two.nds")].map(|(folder, name)| {
        fs::create_dir_all(deck.games.join(folder)).unwrap();
        fs::write(deck.games.join(folder).join(name), "there").unwrap();
        fs::write(own.0.join(name), "new").unwrap();
        own.0.join(name)
    });
    let mut person = Person::with(&own, Some(deck), cx);
    person.does(|b, cx| b.add(games.to_vec(), cx));
    person.until(|b| b.page == Page::Sort);
    person.press("enter");
    person.until(|b| b.sorting.is_at("NDS"));
    person.press("enter");
    person.until(|b| b.page == Page::Wall);
    let said = person.is(said_in_chinese);
    assert!(said.contains("One") && said.contains("还有 1 个"), "{said}");
    assert!(games.iter().all(|g| fs::read(g).unwrap() == b"new"));

    // What has to be brought back is said, whatever else went wrong before.
    person.does(|b, cx| {
        b.sorting.goes_wrong();
        b.say_trouble(cx);
    });
    let said = person.is(|b| b.said().unwrap());
    assert!(
        said.contains("X:\\one") && said.contains("X:\\two"),
        "{said}"
    );
    lang::with(lang::Lang::En, || {
        let said = person.is(|b| b.said().unwrap());
        assert!(
            said.starts_with("“B”: Only some files were moved."),
            "{said}"
        );
        assert!(said.contains("X:\\one, X:\\two") && !lang::has_chinese(&said));
    });
}

/// The folder that is made is called as in the language of now. The person was asked in another one.
#[gpui::test]
fn what_was_asked_before_goes_where_the_games_are_read_from(cx: &mut TestAppContext) {
    let own = Temporary::new();
    let game = own.0.join("Tower.cso");
    fs::write(&game, "x").unwrap();
    let mut person = Person::new(&own, cx);
    person.does(|b, cx| b.add(vec![game.clone()], cx));
    person.until(|b| b.sorting.is_at("PSP"));
    person.does(|b, _| b.setup.made = Some(own.0.join("Documents/other")));
    person.press("enter");
    person.until(|b| b.page == Page::Wall && b.games.len() == 1);
    assert!(own.0.join("Documents/games/psp/Tower.cso").is_file());
    assert!(!own.0.join("Documents/other").exists());
}

#[gpui::test]
fn a_folder_that_was_taken_out_meanwhile_stays_out(cx: &mut TestAppContext) {
    let own = Temporary::new();
    let place = games(&own, 2);
    let folder = Folder::new(&own.0.join("own"));
    let mut person = Person::new(&own, cx);
    // The settings wrote it down, and took it out before it was looked through.
    person.does(|b, cx| {
        b.all = false;
        b.other_places(vec![place.clone()], cx);
    });
    person.until(|b| b.all);
    assert!(folder.places().is_empty() && person.is(|b| b.games.is_empty()));
    folder.add_places(std::slice::from_ref(&place)).unwrap();
    person.does(|b, cx| b.other_places(vec![place.clone()], cx));
    person.until(|b| b.games.len() == 2);
    assert!(person.reads("2 个游戏"));
}

/// Without EmuDeck: the game goes to a folder that is made for it, and is played with the emulator that the person has.
#[gpui::test]
fn whoever_has_no_emudeck_plays_all_the_same(cx: &mut TestAppContext) {
    let own = Temporary::new();
    let game = own.0.join("Tower.cso");
    fs::write(&game, "x").unwrap();
    let mut person = Person::new(&own, cx);
    person.does(|b, cx| b.add(vec![game.clone()], cx));
    person.until(|b| b.sorting.is_at("PSP"));
    assert!(!own.0.join("Documents").exists());
    person.press("enter");
    person.until(|b| b.page == Page::Wall && b.games.len() == 1);
    let there = own.0.join("Documents/games/psp/Tower.cso");
    assert!(there.is_file() && !game.exists());
    assert_eq!(
        Folder::new(&own.0.join("own")).places(),
        [own.0.join("Documents/games")]
    );

    // There is no emulator. It is said so, and the one that the person shows is taken when it is one for this game.
    person.press("enter");
    person.until(|b| b.page == Page::Needs);
    let [other, program] = ["Other.exe", "PPSSPPWindows64.exe"].map(|n| own.0.join("x").join(n));
    fs::create_dir_all(own.0.join("x")).unwrap();
    fs::write(&other, "").unwrap();
    fs::write(&program, "").unwrap();
    person.does(|b, cx| b.show_emulator(vec![other], cx));
    person.until(|b| b.said.is_some());
    assert!(person.is(|b| b.said().unwrap().contains("PPSSPP")));
    assert!(person.is(|b| b.setup.shown.is_empty()));
    person.does(|b, cx| b.show_emulator(vec![program.clone()], cx));
    person.until(|b| b.needs.as_ref().is_some_and(|n| n.ready));
    let shown = person.is(|b| b.setup.shown.clone());
    assert_eq!((shown.len(), &shown[0].program), (1, &program));
    assert_eq!(shown[0].name, "PPSSPP");
    person.press("enter");
    person.until(|b| b.page == Page::Wall && b.games[0].played > 0);

    // Whoever does not want to goes back.
    fs::remove_file(own.0.join("x/PPSSPPWindows64.exe")).unwrap();
    person.does(|b, cx| {
        b.starts.clear();
        b.hand_over(0, cx);
    });
    person.until(|b| b.page == Page::Needs);
    person.press("escape");
    assert!(person.is(|b| b.page == Page::Wall && b.needs.is_none()));
}

/// The main pages and what is said on them.
#[gpui::test]
fn all_of_it_is_in_english_too(cx: &mut TestAppContext) {
    lang::with(lang::Lang::En, || {
        let own = Temporary::new();
        let place = games(&own, 3);
        let mut person = Person::new(&own, cx);
        let said = |person: &mut Person| {
            let said = person.is(|b| b.said().unwrap_or_default());
            assert!(!lang::has_chinese(&said), "{said}");
            said
        };
        person.does(|b, cx| b.open_consoles(cx));
        person.press("escape");
        let empty = own.0.join("empty");
        fs::create_dir_all(&empty).unwrap();
        person.gives(empty);
        assert_eq!(said(&mut person), "No games were recognized");
        person.gives(place);
        // The look at the folder before may end only now, and is not the one that is waited for.
        person.until(|b| b.said().is_some_and(|said| said == "Added 3 games"));
        assert_eq!(person.is(|b| b.about(0)), "Not played yet");
        person.types("nothing is called so");
        assert!(person.is(|b| b.matches.is_empty()));
        person.types("");

        person.press("enter");
        person.plays();
        person.does(|b, cx| {
            b.said = None;
            b.keep_spot(cx);
        });
        person.until(|b| b.said.is_some());
        assert_eq!(said(&mut person), "Saved");
        person.does(|b, cx| (b.spots, _) = (true, cx.notify()));
        person.does(|b, cx| b.open_cases(cx));
        person.does(|b, cx| b.set_cover(cx));
        assert_eq!(said(&mut person), "Cover changed");
        person.does(|b, cx| b.open_keys(cx));
        person.does(|b, cx| (b.asks.ask, _) = (Some(Button::Fast), cx.notify()));
        person.press("escape");
        person.does(|b, cx| b.leave(cx));
        let about = person.is(|b| b.about(b.game().unwrap()));
        // The time itself is told in `when`: here it may be midnight meanwhile.
        assert!(about.starts_with("Last played ") && about.ends_with(" · Less than 1 min played"));
        person.does(|b, cx| b.start_over(cx));
        assert!(said(&mut person).starts_with("Started over."));
        person.does(|b, cx| b.leave(cx));

        // One of another console, which nothing here plays, and two that could not be moved.
        for system in ["psp", "snes", "x68000"] {
            person.does(|b, cx| {
                b.page = Page::Wall;
                b.games[0].found.away = Some(crate::esde::Away {
                    system: system.into(),
                    console: "Sharp X68000".into(),
                    art: None,
                });
                let id = b.games[0].id.clone();
                b.open_needs(id, cx);
            });
            person.does(|b, cx| b.pretends_to_find(cx));
        }
        person.does(|b, cx| {
            b.sorting.goes_wrong();
            b.say_trouble(cx);
        });
        assert_eq!(
            said(&mut person),
            "“B”: Only some files were moved. Move these back: X:\\one, X:\\two. \
             “A”: A file with the same name is already there"
        );
        assert!(!lang::has_chinese(&super::starting("A", true)));
        assert_eq!(super::starting("A", false), "Opening “A”…");
    });
}

/// A board with one game for the GBA, which was played before, and who is to play with it: on this computer too, but with no window.
fn for_two<'a>(own: &Temporary, cx: &'a mut TestAppContext) -> (Person<'a>, String) {
    let place = own.0.join("games");
    fs::create_dir_all(&place).unwrap();
    fs::write(place.join("Two.gba"), tiny::gba()).unwrap();
    let mut person = Person::new(own, cx);
    person.gives(place);
    person.press("enter");
    person.plays();
    person.press("escape");
    let id = person.is(|b| b.games[0].id.to_string());
    person.does(|b, cx| b.open_link(cx));
    assert_eq!(person.is(|b| b.page), Page::Link);
    (person, id)
}

fn friend(own: &Temporary, link: Link) -> Play {
    let path = own.0.join("games").join("Two.gba");
    let order = Order {
        id: crate::find::id(&fs::read(&path).unwrap()),
        path,
        from: From::Start,
        folder: Folder::new(&own.0.join("friend")),
        others: Default::default(),
        link: Some(link),
    };
    Play::new(order, 0, || Some(Held::default()))
}

fn friends_offer(own: &Temporary) -> Offer {
    let path = own.0.join("games").join("Two.gba");
    let game = fs::read(&path).unwrap();
    offer(&game, Vec::new(), &[(&game, path.to_str().unwrap())])
}

fn ready(link: &Link) {
    drop(deal(link));
}

#[gpui::test]
fn a_room_is_opened_and_two_play(cx: &mut TestAppContext) {
    let own = Temporary::new();
    let (mut person, id) = for_two(&own, cx);
    person.press("enter");
    person.until(|b| b.code().is_some());
    let code = person.is(|b| b.code().unwrap());
    // What is no answer, or not for this room, changes nothing.
    person.does(|b, cx| b.answer_with("hello", cx));
    assert!(person.is(|b| reads(b, "先复制")));
    person.does(|b, cx| b.answer_with(&code, cx));
    assert!(person.is(|b| reads(b, "这是邀请码")));
    // Each is judged by itself.
    let answer = |room| {
        let places = vec!["127.0.0.1:9".parse().unwrap()];
        Code::Answer { room, places }.write()
    };
    let Some(Code::Invitation { secret, .. }) = Code::find(&code) else {
        panic!("no invitation")
    };
    let right = crate::link::code::tag(&secret);
    person.does(|b, cx| b.answer_with(&answer(right), cx));
    assert!(person.is(|b| reads(b, "收到")));
    person.does(|b, cx| b.answer_with(&answer(right.map(|b| !b)), cx));
    assert!(person.is(|b| reads(b, "别的房间")));

    let link = Link::join(friends_offer(&own), &Code::find(&code).unwrap());
    let link = link.unwrap().unwrap();
    ready(&link);
    let other = friend(&own, link);
    person.until(|b| b.page == Page::Play && b.linking.is_none());
    assert!(person.is(|b| reads(b, "在「存档」里")));
    let folder = Folder::new(&own.0.join("own"));
    assert_eq!(folder.read().games[&id].spots.len(), 1);
    person.until(|b| {
        let play = b.session.as_ref().unwrap().play.as_ref().unwrap();
        play.now().number > 30
    });

    // The friend stands, and it is said. Then the person does, and goes on.
    other.stand();
    person.until(|b| b.session.as_ref().unwrap().waits.is_some());
    assert_eq!(person.is(|b| b.page), Page::Play);
    other.go(0);
    person.until(|b| b.session.as_ref().unwrap().waits.is_none());
    person.press("escape");
    person.until(|b| b.page == Page::Pause);
    person.press("spots");
    assert!(person.is(|b| !b.spots));
    person.press("enter");
    person.until(|b| b.page == Page::Play);

    // The friend goes, also while this one stands.
    person.press("escape");
    person.until(|b| b.page == Page::Pause);
    other.end();
    person.until(|b| b.page == Page::Wall);
    assert!(person.is(|b| reads(b, "对方结束了联机")));
    assert!(person.is(|b| b.session.is_none()));
    // It goes on alone from there.
    assert!(folder.left(&id).unwrap().is_some());
    person.press("enter");
    person.plays();
    assert!(person.is(|b| !b.session.as_ref().unwrap().linked));
}

#[gpui::test]
fn a_person_comes_to_a_room(cx: &mut TestAppContext) {
    let own = Temporary::new();
    let (mut person, _) = for_two(&own, cx);
    person.does(|b, cx| b.join_with("nothing", cx));
    assert!(person.is(|b| reads(b, "先复制朋友发来的邀请码")));

    let room = Link::open(friends_offer(&own)).unwrap();
    let code = waits(&room);
    person.does(|b, cx| b.join_with(&format!("来玩 {code} 快"), cx));
    person.until(|b| b.page == Page::Play);
    let other = friend(&own, room);
    person.until(|b| {
        let play = b.session.as_ref().unwrap().play.as_ref().unwrap();
        play.now().number > 20
    });
    person.press("escape");
    person.until(|b| b.page == Page::Pause);
    person.press("escape");
    assert_eq!(person.is(|b| b.page), Page::Wall);
    let began = Instant::now();
    while other.now().apart.is_none() {
        assert!(began.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[gpui::test]
fn one_gives_up_waiting(cx: &mut TestAppContext) {
    let own = Temporary::new();
    let (mut person, _) = for_two(&own, cx);
    person.press("enter");
    person.until(|b| b.code().is_some());
    // First the room goes, then the page.
    person.press("escape");
    assert_eq!(person.is(|b| b.page), Page::Link);
    person.press("escape");
    assert!(person.is(|b| b.page == Page::Wall && b.linking.is_none()));

    // The friend has another game, which is not here.
    person.does(|b, cx| b.open_link(cx));
    let mut another = tiny::gba();
    another[0x300] = 1;
    let path = own.0.join("games").join("Two.gba");
    let files: [(&[u8], &str); 1] = [(&another, path.to_str().unwrap())];
    let room = Link::open(offer(&another, Vec::new(), &files)).unwrap();
    let code = waits(&room);
    person.does(|b, cx| b.join_with(&code, cx));
    person.until(|b| b.has_failed());
    assert_eq!(person.is(|b| b.page), Page::Link);

    // A game that is not for the GBA is not for two.
    fs::write(own.0.join("games").join("One.gb"), tiny::gb(1)).unwrap();
    person.does(|b, cx| b.close_link(cx));
    person.gives(own.0.join("games").join("One.gb"));
    assert_eq!(person.name(), "One");
    person.does(|b, cx| b.open_link(cx));
    assert_eq!(person.is(|b| b.page), Page::Wall);
}

#[gpui::test]
fn another_edition_of_the_friend_is_named(cx: &mut TestAppContext) {
    use crate::link::tests::edition;
    let own = Temporary::new();
    let place = own.0.join("games");
    fs::create_dir_all(&place).unwrap();
    let (mine, theirs) = (edition(b"AHSP", 0), edition(b"AHSE", 1));
    fs::write(place.join("Hill Story (Europe).gba"), &mine).unwrap();
    let mut person = Person::new(&own, cx);
    person.gives(place);
    // The library is from before that was looked up, and another program has the file while the page is opened, and not any more
    // when they begin.
    person.until(|b| b.done);
    let file = own.0.join("games/Hill Story (Europe).gba");
    let busy = held(&file);
    person.does(|b, cx| {
        b.kept.known.values_mut().for_each(|k| k.make = None);
        b.open_link(cx);
    });
    person.until(|b| b.done);
    assert!(!person.is(|b| b.link_words()).contains("AHSP"));
    drop(busy);
    person.press("enter");
    person.press("escape");
    // The two can compare it before they begin.
    let words = person.is(|b| b.link_words());
    let check = crate::edition::check(&crate::find::id(&mine));
    let says = format!("你的是欧版（AHSP），核对码 {check}。");
    assert!(words.contains(&says), "{words}");

    let files: [(&[u8], &str); 1] = [(&theirs, "theirs.gba")];
    let room = Link::open(offer(&theirs, Vec::new(), &files)).unwrap();
    let code = waits(&room);
    person.does(|b, cx| b.join_with(&code, cx));
    person.until(|b| b.has_failed());
    let words = person.is(|b| b.link_words());
    let says = "你们的「Hill Story」版本不一样：朋友的是美版 1.1（AHSE），你的是欧版（AHSP）。";
    assert!(words.contains(says), "{words}");

    // It is found too when something else is played, and another program had the file until they were connected.
    let other = own.0.join("games/Other.gba");
    fs::write(&other, tiny::gba()).unwrap();
    person.does(|b, cx| b.close_link(cx));
    person.gives(other);
    assert_eq!(person.name(), "Other");
    person.until(|b| b.done);
    let busy = held(&file);
    person.does(|b, cx| {
        b.kept.known.values_mut().for_each(|k| k.make = None);
        b.open_link(cx);
    });
    person.until(|b| b.done);
    let room = Link::open(offer(&theirs, Vec::new(), &files)).unwrap();
    let code = waits(&room);
    person.does(|b, cx| b.join_with(&code, cx));
    drop(busy);
    person.until(|b| b.has_failed() && b.done);
    let words = person.is(|b| b.link_words());
    let says = "你的游戏库里没有一样的文件，找到的是欧版（AHSP）。";
    assert!(words.contains(says), "{words}");

    // It is taken away while they connect, and is not spoken of any more.
    person.does(|b, cx| b.open_link(cx));
    let room = Link::open(offer(&theirs, Vec::new(), &files)).unwrap();
    let code = waits(&room);
    person.does(|b, cx| b.join_with(&code, cx));
    fs::remove_file(&file).unwrap();
    person.until(|b| b.has_failed() && b.done);
    let words = person.is(|b| b.link_words());
    assert!(words.contains("你的游戏库里没有一样的文件。"), "{words}");

    // The right one is put there while they connect.
    person.does(|b, cx| b.open_link(cx));
    let room = Link::open(offer(&theirs, Vec::new(), &files)).unwrap();
    let code = waits(&room);
    person.does(|b, cx| b.join_with(&code, cx));
    fs::write(&file, &theirs).unwrap();
    person.until(|b| b.has_failed() && b.done);
    let words = person.is(|b| b.link_words());
    assert!(words.contains("你的游戏库里现在有一样的文件了"), "{words}");
}

#[gpui::test]
fn playing_with_a_friend_is_in_english_too(cx: &mut TestAppContext) {
    use crate::edition::{tests::make, Lack};
    use crate::link::{End, Phase};
    let lack = Lack {
        game: make("HILL", "AHSE", 0),
        near: Some(make("HILL", "AHSP", 0)),
    };
    lang::with(lang::Lang::En, || {
        let own = Temporary::new();
        let (mut person, _) = for_two(&own, cx);
        let waits = |near| Phase::Waits {
            code: "gbalink-".into(),
            near,
        };
        let all = [
            (false, Phase::Opens),
            (false, waits(true)),
            (false, waits(false)),
            (true, waits(false)),
            (true, Phase::Swaps(7)),
            (true, Phase::Ready),
            (true, Phase::Ends(End::Lacks(lack, [0; 12]))),
            (false, Phase::Ends(End::Lacked(lack))),
        ];
        let words = person.is(|b| b.link_words());
        assert!(
            words.contains("Open a Room") && !lang::has_chinese(&words),
            "{words}"
        );
        for (guest, phase) in all {
            person.does(|b, cx| b.pretends_to_wait(guest, phase, cx));
            let words = person.is(|b| b.link_words());
            assert!(!lang::has_chinese(&words), "{words}");
        }
        for text in ["nothing", "gbalink-nothing"] {
            person.does(|b, cx| b.answer_with(text, cx));
            person.does(|b, cx| b.join_with(text, cx));
            let said = person.is(|b| b.said().unwrap());
            assert!(said.starts_with("Copy the invitation code"), "{said}");
        }
    });
    for end in [
        End::Offline,
        End::Left,
        End::Gone,
        End::Lacks(lack, [0; 12]),
        End::Lacked(lack),
        End::Version,
        End::Apart,
        End::Stuck,
    ] {
        lang::with(lang::Lang::En, || {
            assert!(!lang::has_chinese(crate::play::words(end).s()));
        });
    }
}

#[gpui::test]
fn what_was_not_written_is_said_before_why_it_ended(cx: &mut TestAppContext) {
    let own = Temporary::new();
    let (mut person, id) = for_two(&own, cx);
    let room = Link::open(friends_offer(&own)).unwrap();
    let code = waits(&room);
    person.does(|b, cx| b.join_with(&code, cx));
    person.until(|b| b.page == Page::Play);
    let other = friend(&own, room);
    person.until(|b| {
        let play = b.session.as_ref().unwrap().play.as_ref().unwrap();
        play.now().number > 20
    });
    // Nothing can be written there from now on.
    let left = own.0.join("own/games").join(id).join("left.moment");
    fs::remove_file(&left).unwrap();
    fs::create_dir_all(left.join("in the way")).unwrap();
    other.end();
    // Nobody looks until both are known.
    let began = Instant::now();
    while person.is(|b| {
        let now = b.session.as_ref().unwrap().play.as_ref().unwrap().now();
        now.apart.is_none() || now.state != crate::play::State::Stands
    }) {
        assert!(began.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(5));
    }
    std::thread::sleep(Duration::from_millis(500));
    person.until(|b| b.page == Page::Wall);
    assert!(person.is(|b| reads(b, "没能写下进度")));
}

/// Who has ES-DE as the panel and pressed the button for a friend. Two games are for two, and one is not.
fn from_es_de<'a>(own: &Temporary, cx: &'a mut TestAppContext) -> Person<'a> {
    let place = own.0.join("games");
    fs::create_dir_all(&place).unwrap();
    let mut another = tiny::gba();
    another[0x300] = 1;
    fs::write(place.join("Another.gba"), another).unwrap();
    fs::write(place.join("Two.gba"), tiny::gba()).unwrap();
    fs::write(place.join("One.gb"), tiny::gb(1)).unwrap();
    let mut person = Person::come(own, None, true, cx);
    person.gives(place);
    person
}

fn for_friends(board: &Board) -> Vec<&str> {
    let names = board.matches.iter();
    names.map(|n| &*board.games[*n].found.name).collect()
}

#[gpui::test]
fn whoever_comes_from_es_de_chooses_a_game_for_two(cx: &mut TestAppContext) {
    let own = Temporary::new();
    let mut person = from_es_de(&own, cx);
    assert_eq!(person.is(|b| b.page), Page::Friends);
    assert!(person.is(|b| for_friends(b) == ["Another", "Two"]));
    assert_eq!(person.name(), "Another");
    person.press("left");
    assert_eq!(person.name(), "Another");
    person.press("right");
    person.press("right");
    assert_eq!(person.name(), "Two");
    // What is found later does not take the place of what is picked.
    let mut third = tiny::gba();
    third[0x300] = 2;
    fs::write(own.0.join("games/A third.gba"), third).unwrap();
    person.does(|b, _| {
        b.all = false;
        b.look_for_games();
    });
    person.until(|b| b.all && b.matches.len() == 3);
    assert_eq!(person.name(), "Two");

    person.types("one");
    assert!(person.is(|b| b.matches.is_empty() && b.page == Page::Friends));
    person.press("enter");
    assert_eq!(person.is(|b| b.page), Page::Friends);
    person.types("two");
    assert!(person.is(|b| for_friends(b) == ["Two"]));
    person.press("enter");
    assert_eq!(person.is(|b| b.page), Page::Link);
    // Back one page at a time.
    person.press("escape");
    assert!(person.is(|b| b.page == Page::Friends && !b.went_back));
    person.types("");
    assert_eq!(person.is(|b| b.matches.len()), 3);
    person.press("escape");
    assert!(person.is(|b| b.went_back));
}

#[gpui::test]
fn it_is_back_to_es_de_when_the_person_ends_it(cx: &mut TestAppContext) {
    let own = Temporary::new();
    let mut person = from_es_de(&own, cx);
    for ends in [false, true] {
        person.types("two");
        person.press("enter");
        let room = Link::open(friends_offer(&own)).unwrap();
        let code = waits(&room);
        person.does(|b, cx| b.join_with(&code, cx));
        person.until(|b| b.page == Page::Play);
        let other = friend(&own, room);
        person.until(|b| {
            let play = b.session.as_ref().unwrap().play.as_ref().unwrap();
            play.now().number > 20
        });
        if ends {
            person.press("escape");
            person.until(|b| b.page == Page::Pause);
            person.press("escape");
            assert!(person.is(|b| b.went_back && b.session.is_none()));
        } else {
            // Why it ended is to be read first, and they may want to go on.
            other.end();
            // What the friend offers next has no save in it.
            fs::remove_dir_all(own.0.join("friend")).unwrap();
            person.until(|b| b.page == Page::Friends);
            assert!(person.reads("对方结束了联机"));
            assert!(person.is(|b| !b.went_back));
        }
    }
    // The one that was played last is the first of them.
    person.types("");
    assert!(person.is(|b| for_friends(b) == ["Two", "Another"]));
}

/// An EmuDeck whose RetroArch may have saves, and where it has that of this game.
fn deck_with_saves(own: &Temporary, name: &str) -> (EmuDeck, PathBuf) {
    let saves = own.0.join("saves/retroarch/saves");
    fs::create_dir_all(&saves).unwrap();
    let deck = EmuDeck {
        saves: Some(own.0.join("saves")),
        ..crate::esde::tests::bare_deck(own)
    };
    (deck, saves.join(format!("{name}.srm")))
}

fn a_save(byte: u8) -> Vec<u8> {
    let mut save = vec![0xff; 0x8000];
    save[0] = byte;
    save
}

#[gpui::test]
fn a_game_goes_on_from_what_another_emulator_saved(cx: &mut TestAppContext) {
    let own = Temporary::new();
    let (deck, theirs) = deck_with_saves(&own, "Two");
    let place = own.0.join("games");
    fs::create_dir_all(&place).unwrap();
    fs::write(place.join("Two.gba"), tiny::gba()).unwrap();
    fs::write(&theirs, a_save(40)).unwrap();
    let mut person = Person::with(&own, Some(deck), cx);
    person.gives(place);
    let id = person.is(|b| b.games[0].id.to_string());
    let folder = Folder::new(&own.0.join("own"));

    // It was never played here, and begins with theirs. The game counts how often it was switched on.
    person.press("enter");
    person.plays();
    assert!(person.reads("RetroArch 里的进度"));
    person.press("escape");
    assert_eq!(fs::read(&theirs).unwrap()[0], 41);

    // It was left here, and they went on since: what was left becomes a spot.
    fs::write(&theirs, a_save(70)).unwrap();
    person.press("enter");
    person.until(|b| b.page == Page::Play);
    person.plays();
    assert!(person.reads("原来停下的地方在「存档」里"));
    person.press("escape");
    assert_eq!(folder.save(&id).unwrap()[0], 71);
    assert_eq!(fs::read(&theirs).unwrap()[0], 71);
    assert_eq!(folder.read().games[&id].spots.len(), 1);
    // And from now on it goes on from where it was left here.
    person.press("enter");
    person.plays();
    person.press("escape");
    assert_eq!(folder.save(&id).unwrap()[0], 71);
}

#[gpui::test]
fn the_person_says_which_save_it_is(cx: &mut TestAppContext) {
    let own = Temporary::new();
    let (deck, theirs) = deck_with_saves(&own, "Two");
    let place = own.0.join("games");
    fs::create_dir_all(&place).unwrap();
    fs::write(place.join("Two.gba"), tiny::gba()).unwrap();
    let mut person = Person::with(&own, Some(deck), cx);
    person.gives(place);
    let id = person.is(|b| b.games[0].id.to_string());
    let folder = Folder::new(&own.0.join("own"));
    person.press("enter");
    person.plays();
    person.press("escape");
    // Both went on.
    folder.put_save(&id, &a_save(9)).unwrap();
    std::thread::sleep(Duration::from_millis(1100));
    fs::write(&theirs, a_save(50)).unwrap();
    let asks = |person: &mut Person| {
        person.press("enter");
        person.until(|b| b.page == Page::Which);
        assert!(person.is(|b| b.session.is_none()));
    };
    asks(&mut person);
    // Nothing happens to either until it is said.
    person.press("escape");
    assert_eq!(person.is(|b| b.page), Page::Wall);
    assert_eq!(folder.save(&id).unwrap()[0], 9);
    asks(&mut person);
    // Theirs is the newer one and comes first. The one from here:
    person.press("right");
    person.press("enter");
    person.plays();
    person.press("escape");
    assert_eq!(folder.save(&id).unwrap()[0], 9);
    assert_eq!(fs::read(&theirs).unwrap()[0], 9);
    let lost = || {
        let all = fs::read_dir(folder.backups().join("Two")).unwrap();
        let names = all.map(|f| f.unwrap().file_name().into_string().unwrap());
        names.filter(|n| n.contains("没选的")).count()
    };
    assert_eq!(lost(), 1);

    folder.put_save(&id, &a_save(10)).unwrap();
    std::thread::sleep(Duration::from_millis(1100));
    fs::write(&theirs, a_save(60)).unwrap();
    asks(&mut person);
    for (side, whose) in [(1., None), (-1., Some(Who::RetroArch))] {
        person.click(LARGE.0 / 2. + side * 124., LARGE.1 / 2. + 50.);
        assert_eq!(person.is(|b| b.which_is_picked()), whose);
    }
    person.press("enter");
    person.plays();
    person.press("escape");
    assert_eq!(folder.save(&id).unwrap()[0], 61);
    assert_eq!(lost(), 2);
}

#[gpui::test]
fn a_room_is_opened_with_the_save_that_is_wanted(cx: &mut TestAppContext) {
    let own = Temporary::new();
    let (mut person, id) = for_two(&own, cx);
    let folder = Folder::new(&own.0.join("own"));
    // What the person put into the folder that they can open.
    let open = folder.saves().join("Two.sav");
    assert!(open.is_file());
    folder.put_save(&id, &a_save(9)).unwrap();
    fs::write(&open, a_save(50)).unwrap();
    person.press("enter");
    assert_eq!(person.is(|b| b.page), Page::Which);
    person.press("escape");
    assert_eq!(person.is(|b| b.page), Page::Link);
    person.press("enter");
    let first = person.is(|b| b.which_is_picked());
    if first.is_none() {
        person.press("right");
    }
    person.press("enter");
    person.until(|b| b.code().is_some());
    assert_eq!(folder.save(&id).unwrap()[0], 50);
    assert_eq!(folder.read().games[&id].spots.len(), 1);
    assert_eq!(folder.left(&id).unwrap(), None);
}
