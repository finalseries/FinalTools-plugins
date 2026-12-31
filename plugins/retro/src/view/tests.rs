//! A person at a window that is not on the screen, with FinalTools played here.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use ft_plugin_guest::core::ui::Event;
use gpui::{point, px, Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext};
use own_window::hosted::LARGE;

use super::{Begin, Board, Page};
use crate::hands::{Button, Keys};
use crate::kept::tests::Temporary;
use crate::kept::Folder;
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
        let begin = Begin {
            folder: own.0.join("own"),
            remote: Default::default(),
            emudeck: None,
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

fn games(own: &Temporary, count: u8) -> PathBuf {
    let place = own.0.join("games");
    fs::create_dir_all(&place).unwrap();
    for n in 0..count {
        fs::write(place.join(format!("Game {n:02}.gb")), tiny::gb(n)).unwrap();
    }
    place
}

#[gpui::test]
fn games_are_given_found_and_taken_away(cx: &mut TestAppContext) {
    let own = Temporary::new();
    let mut person = Person::new(&own, cx);
    assert!(person.is(|b| b.games.is_empty()));
    person.gives(own.0.join("nothing"));
    assert!(person.is(|b| b.said.clone().unwrap().contains("没有能玩的游戏")));

    let place = games(&own, 3);
    person.gives(place.clone());
    assert_eq!(person.is(|b| b.games.len()), 3);
    assert!(person.is(|b| b.said.clone().unwrap().contains("3 个游戏")));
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

    person.does(|b, cx| b.keep_spot(cx));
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
    assert!(folder.spot(&id, 1).is_some() && folder.left(&id).is_some());

    // From the beginning: where it was is a spot now.
    person.does(|b, cx| b.start_over(cx));
    person.plays();
    assert_eq!(folder.read().games[&id].spots.len(), 2);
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

    // The next time it is the first.
    let mut person = Person::new(&own, person.cx);
    person.until(|b| b.games.len() == 3);
    assert_eq!(person.name(), name);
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
    assert!(person.is(|b| b.said.clone().unwrap().contains("移走")));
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
    person.does(|b, cx| b.reset_keys(cx));
    assert!(Folder::new(&own.0.join("own")).read().keys.is_empty());
}
