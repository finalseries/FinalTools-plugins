//! A person at a window that is not on the screen, with a player that notes what it is asked, and a library to search.

use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

use gpui::{point, Modifiers, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext};
use serde_json::{json, Value};

use super::*;
use crate::core::library::Library;
use crate::core::zone;
use crate::finder::tests::SONGS;
use crate::here::Standing;
use crate::keys::Keys;
use crate::link::{Input, News};
use crate::sood::Server;
use crate::zones::Zones;

mod panel;
mod tube;

struct Test {
    player: Arc<Mutex<Player>>,
    inputs: Sender<Input>,
    orders: Receiver<Order>,
    library: Arc<Mutex<Library>>,
    zones: Zones,
}

/// Asks the test's own thread, and no server.
const MARK: &str = "mark";

impl Test {
    /// What the server says, and then the window draws.
    fn news(&self, news: News, board: &Entity<Board>, cx: &mut VisualTestContext) {
        lock(&self.player).news(news);
        changed(board, cx);
    }

    fn zones(&mut self, zones: Value, board: &Entity<Board>, cx: &mut VisualTestContext) {
        self.zones.hear("Subscribed", &json!({"zones": zones}));
        self.news(News::Zones(self.zones.clone()), board, cx);
    }

    /// What it was asked since, but for what every window asks.
    fn ordered(&self) -> Vec<Order> {
        // The orders come by way of a thread, which answers this after all that was sent before.
        let (answer, answered) = channel();
        let mark = Input::Call {
            method: MARK,
            body: Value::Null,
            answer,
            opening: None,
        };
        self.inputs.send(mark).unwrap();
        answered.recv_timeout(Duration::from_secs(10)).unwrap();
        let quiet = |o: &Order| {
            matches!(
                o,
                Order::Picture { .. }
                    | Order::Queue { .. }
                    | Order::Shown(_)
                    | Order::Look(_)
                    | Order::Watch(_)
            )
        };
        self.orders.try_iter().filter(|o| !quiet(o)).collect()
    }

    fn done(&self) -> Vec<String> {
        std::mem::take(&mut lock(&self.library).done)
    }
}

fn changed(board: &Entity<Board>, cx: &mut VisualTestContext) {
    board.update_in(cx, Board::changed);
    cx.run_until_parked();
}

/// Draws until it is as `is` says: a search has threads of its own.
fn until(board: &Entity<Board>, cx: &mut VisualTestContext, is: impl Fn(&mut Board) -> bool) {
    let by = Instant::now() + Duration::from_secs(10);
    while !board.update(cx, |b, _| is(b)) {
        assert!(Instant::now() < by);
        std::thread::sleep(Duration::from_millis(5));
        changed(board, cx);
    }
    changed(board, cx);
}

fn open(cx: &mut TestAppContext) -> (Test, Entity<Board>, &mut VisualTestContext) {
    open_as(None, (WIDE, HIGH), cx)
}

fn open_as(
    place: Option<Place>,
    (wide, high): (f32, f32),
    cx: &mut TestAppContext,
) -> (Test, Entity<Board>, &mut VisualTestContext) {
    let (to, inputs) = channel::<Input>();
    let (say, orders) = channel();
    let library = Arc::new(Mutex::new(Library::new(&SONGS)));
    let own = library.clone();
    std::thread::spawn(move || {
        for input in inputs {
            match input {
                Input::Call { method, answer, .. } if method == MARK => {
                    let _ = answer.send(Value::Null);
                }
                Input::Call {
                    method,
                    body,
                    answer,
                    ..
                } => {
                    if let Some(body) = lock(&own).answer(method, &body) {
                        let _ = answer.send(body);
                    }
                }
                Input::Order(order) => {
                    let _ = say.send(order);
                }
                _ => {}
            }
        }
    });
    let player = Player::new(to.clone(), Arc::new(|| ()));
    let player = Arc::new(Mutex::new(player));
    let running = Running {
        player: player.clone(),
        orders: to.clone(),
    };
    let (board, cx) = cx.add_window_view(|window, cx| {
        Board::new(running, Arc::new(|| ()), Rc::default(), place, window, cx)
    });
    cx.simulate_resize(size(px(wide), px(high)));
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let zones = Zones::default();
    let test = Test {
        player,
        inputs: to,
        orders,
        library,
        zones,
    };
    (test, board, cx)
}

#[gpui::test]
fn opening_on_a_quiet_player_requests_its_cover(cx: &mut TestAppContext) {
    let (orders, inputs) = channel();
    let mut player = Player::new(orders.clone(), Arc::new(|| ()));
    let mut zones = Zones::default();
    zones.hear("Subscribed", &json!({"zones": [zone(1, "paused", "A", 1)]}));
    player.news(News::Zones(zones));
    let running = Running {
        player: Arc::new(Mutex::new(player)),
        orders,
    };
    let (_board, _cx) = cx.add_window_view(|window, cx| {
        Board::new(running, Arc::new(|| ()), Rc::default(), None, window, cx)
    });
    assert!(inputs.try_iter().any(|i| matches!(i, Input::Order(Order::Picture { side: Side::Large, key, .. }) if key == "cover of A")));
}

#[gpui::test]
fn only_the_window_waiting_for_a_thumbnail_redraws_when_it_is_ready(cx: &mut TestAppContext) {
    let (_test, board, cx) = open(cx);
    let notified = Rc::new(Cell::new(false));
    let seen = notified.clone();
    let _observe = cx.update(|_, cx| cx.observe(&board, move |_, _| seen.set(true)));
    let key = middle("a");
    let other = Covers::default().small(&key).1.unwrap();
    let own = board.update(cx, |b, _| b.covers.small(&key).1.unwrap());
    let mut answer = |ask| {
        notified.set(false);
        let photo = include_bytes!("../../../../testdata/photo.jpg");
        let picture = ("a".into(), Side::Middle, ask, Some(photo.to_vec()));
        board.update_in(cx, |b, w, cx| b.read(picture, w, cx));
        cx.run_until_parked();
        notified.get()
    };
    assert!(!answer(other));
    assert!(answer(own));
    assert!(!answer(own), "already received");
    assert!(board.update(cx, |b, _| b.covers.there(&key).is_some()));
}

/// With two zones, the first of them playing, and a queue of three.
fn playing(cx: &mut TestAppContext) -> (Test, Entity<Board>, &mut VisualTestContext) {
    let (mut t, board, cx) = open(cx);
    plays(&mut t, &board, cx);
    (t, board, cx)
}

fn plays(t: &mut Test, board: &Entity<Board>, cx: &mut VisualTestContext) {
    let mut first = zone(1, "playing", "歌", 30);
    first["is_seek_allowed"] = json!(true);
    first["is_next_allowed"] = json!(true);
    first["queue_items_remaining"] = json!(3);
    first["outputs"][0]["can_group_with_output_ids"] = json!(["o1", "o2"]);
    t.zones(json!([first, zone(2, "paused", "B", 40)]), board, cx);
    let items: Vec<Value> = (7..10).map(|n| json!({"queue_item_id": n})).collect();
    let items = Some(crate::queue::items(&json!({"items": items})));
    t.news(News::Queue { ask: 1, items }, board, cx);
    assert_eq!(t.ordered(), []);
}

fn at(id: &'static str, cx: &mut VisualTestContext) -> Bounds<Pixels> {
    let bounds = cx.debug_bounds(id);
    bounds.unwrap_or_else(|| panic!("no {id}"))
}

fn click(id: &'static str, cx: &mut VisualTestContext) {
    let at = at(id, cx).center();
    // As a pointer comes: what is there only while it is on a row is there then.
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.simulate_click(at, Modifiers::none());
    cx.run_until_parked();
}

/// Presses a button that is there only while the pointer is on the row.
fn click_in(row: &'static str, id: &'static str, cx: &mut VisualTestContext) {
    let title = at(row, cx).origin + point(px(70.), px(20.));
    cx.simulate_mouse_move(title, None, Modifiers::none());
    cx.run_until_parked();
    click(id, cx);
}

/// Presses twice, fast, beside the buttons of the row.
fn click_twice(row: &'static str, cx: &mut VisualTestContext) {
    let position = at(row, cx).origin + point(px(120.), px(20.));
    cx.simulate_mouse_move(position, None, Modifiers::none());
    for click_count in 1..=2 {
        let (button, modifiers) = (MouseButton::Left, Modifiers::none());
        cx.simulate_event(gpui::MouseDownEvent {
            button,
            position,
            modifiers,
            click_count,
            first_mouse: false,
        });
        cx.simulate_event(MouseUpEvent {
            button,
            position,
            modifiers,
            click_count,
        });
    }
    cx.run_until_parked();
}

/// The place this far along a bar.
fn along(id: &'static str, part: f32, cx: &mut VisualTestContext) -> Point<Pixels> {
    let bar = at(id, cx);
    point(bar.left() + bar.size.width * part, bar.center().y)
}

fn type_in(text: &str, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input(text);
    cx.executor().advance_clock(PAUSE);
    cx.run_until_parked();
}

fn search(text: &str, board: &Entity<Board>, cx: &mut VisualTestContext) {
    type_in(text, cx);
    until(board, cx, |b| b.finder.found().is_some_and(|f| !f.busy));
}

fn control(what: &'static str) -> Order {
    let zone = "z1".into();
    Order::Control { zone, what }
}

fn play_from(item: u64) -> Order {
    let zone = "z1".into();
    Order::PlayFrom { zone, item }
}

#[gpui::test]
fn it_plays_pauses_and_skips(cx: &mut TestAppContext) {
    let (t, _board, cx) = playing(cx);
    click("main", cx);
    click("previous", cx);
    click("next", cx);
    let three = [control("pause"), control("previous"), control("next")];
    assert_eq!(t.ordered(), three);
    cx.simulate_keystrokes("space ctrl-p enter ctrl-b ctrl-n");
    let keys = ["pause", "pause", "pause", "previous", "next"].map(control);
    assert_eq!(t.ordered(), keys);
}

#[gpui::test]
fn a_space_in_a_search_is_a_space(cx: &mut TestAppContext) {
    let (t, board, cx) = playing(cx);
    cx.simulate_input("a");
    cx.simulate_keystrokes("space");
    cx.simulate_input("b");
    let text = board.update(cx, |b, cx| b.search.read(cx).text().to_string());
    assert_eq!((text.as_str(), t.ordered()), ("a b", vec![]));
}

#[gpui::test]
fn what_plays_next_is_chosen_by_its_button_or_by_keys(cx: &mut TestAppContext) {
    let (t, _board, cx) = playing(cx);
    // What plays is not in the list.
    assert!(cx.debug_bounds("row-1").is_some() && cx.debug_bounds("row-2").is_none());
    click_in("row-1", "play-from-1", cx);
    assert_eq!(t.ordered(), [play_from(9)]);
    let title = at("row-0", cx).origin + point(px(70.), px(20.));
    cx.simulate_click(title, Modifiers::none());
    assert_eq!(t.ordered(), [], "one press on the name does not play");
    click_twice("row-1", cx);
    assert_eq!(t.ordered(), [play_from(9)]);
    cx.simulate_keystrokes("down enter up enter");
    assert_eq!(t.ordered(), [play_from(8), control("pause")]);
    // What was chosen is not what is typed then.
    cx.simulate_keystrokes("down");
    cx.simulate_input("x");
    cx.simulate_keystrokes("enter");
    assert_eq!(t.ordered(), []);
}

#[gpui::test]
fn the_first_readable_item_is_next_when_what_plays_is_missing(cx: &mut TestAppContext) {
    let (t, board, cx) = playing(cx);
    let items = Some(crate::queue::items(&json!({"items": [
        {}, {"queue_item_id": 8}, {"queue_item_id": 9}
    ]})));
    t.news(News::Queue { ask: 1, items }, &board, cx);
    click_in("row-0", "play-from-0", cx);
    cx.simulate_keystrokes("down enter");
    assert_eq!(t.ordered(), [play_from(8), play_from(8)]);
}

#[gpui::test]
fn what_was_chosen_stays_chosen_when_the_next_song_begins(cx: &mut TestAppContext) {
    let (t, board, cx) = playing(cx);
    let queue = |ids: &[u64]| {
        let items: Vec<Value> = ids.iter().map(|n| json!({"queue_item_id": n})).collect();
        let items = Some(crate::queue::items(&json!({"items": items})));
        News::Queue { ask: 1, items }
    };
    t.news(queue(&[7, 8, 9, 10]), &board, cx);
    cx.simulate_keystrokes("down down");
    t.news(queue(&[8, 9, 10]), &board, cx);
    cx.simulate_keystrokes("enter");
    assert_eq!(t.ordered(), [play_from(9)]);
    // It is what plays now, and no row any more.
    t.news(queue(&[9, 10]), &board, cx);
    assert!(board.update(cx, |b, _| b.chosen.is_none()));
}

#[gpui::test]
fn all_of_the_best_matches_can_be_seen(cx: &mut TestAppContext) {
    let (t, board, cx) = playing(cx);
    let songs: Vec<_> = (0..6).map(|_| ("月", "A", "B", 1, "1")).collect();
    *lock(&t.library) = Library::new(&songs);
    lock(&t.library).direct = 6;
    search("月", &board, cx);
    click("all-0", cx);
    until(&board, cx, |b| b.finder.opened().is_some_and(|o| !o.busy));
    board.update(cx, |b, _| assert_eq!(b.rows.len(), 6));
}

#[gpui::test]
fn the_choice_follows_the_way_even_when_two_songs_look_alike(cx: &mut TestAppContext) {
    let (_t, board, cx) = playing(cx);
    search("月光", &board, cx);
    let entries = board.update(cx, |b, _| {
        let Rows::Entries(entries) = &b.rows else {
            panic!()
        };
        entries.clone()
    });
    let (a, b) = (&entries[1], &entries[2]);
    assert_eq!(
        (&a.title, &a.subtitle, &a.image),
        (&b.title, &b.subtitle, &b.image)
    );
    assert_ne!(a, b);
    let old = Rows::Entries(entries.clone());
    let rows = |items| Rows::Entries(Arc::new(items));
    let moved = rows(vec![b.clone(), a.clone()]);
    assert_eq!(old.chosen(&old, 2), Some(2));
    assert_eq!(moved.chosen(&old, 2), Some(0));
    assert_eq!(rows(vec![a.clone()]).chosen(&old, 2), None);
    assert_eq!(rows(vec![]).chosen(&old, 2), None);
    assert_eq!(Rows::Empty.chosen(&old, 2), None);
}

#[gpui::test]
fn an_open_list_keeps_its_choice_across_a_reconnection(cx: &mut TestAppContext) {
    let (t, board, cx) = playing(cx);
    search("叶惠美", &board, cx);
    cx.simulate_keystrokes("down enter");
    until(&board, cx, |b| b.finder.opened().is_some_and(|o| !o.busy));
    cx.simulate_keystrokes("down down");
    t.news(News::Lost, &board, cx);
    assert!(cx.debug_bounds("play-1").is_none());
    cx.simulate_keystrokes("enter");
    assert!(!board.update(cx, |b, _| b.finder.acting()));
    assert!(t.done().is_empty());
    t.news(News::Zones(t.zones.clone()), &board, cx);
    cx.simulate_keystrokes("enter");
    until(&board, cx, |b| !b.finder.acting());
    assert_eq!(t.done(), ["Play Now: 东风破"]);
}

#[gpui::test]
fn a_menu_keeps_the_song_that_was_drawn_and_lets_go_of_its_page(cx: &mut TestAppContext) {
    let (t, board, cx) = playing(cx);
    search("叶惠美", &board, cx);
    cx.simulate_keystrokes("down enter");
    until(&board, cx, |b| b.finder.opened().is_some_and(|o| !o.busy));
    cx.simulate_keystrokes("down");
    let at = at("entry-more", cx).center();
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    // The finder has moved on before the next draw.
    let page = board.update(cx, |b, _| {
        let opened = b.finder.opened().unwrap();
        let Rows::Entries(rows) = &b.rows else {
            panic!()
        };
        assert!(Arc::ptr_eq(rows, &opened.entries));
        assert!(b.finder.back());
        Arc::downgrade(rows)
    });
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    changed(&board, cx);
    assert!(cx.debug_bounds("after").is_some());
    assert!(page.upgrade().is_none());
    click("after", cx);
    until(&board, cx, |b| !b.finder.acting());
    assert_eq!(t.done(), ["Add Next: 晴天"]);
}

#[gpui::test]
fn both_scripts_are_searched_and_a_song_is_played(cx: &mut TestAppContext) {
    let (t, board, cx) = playing(cx);
    search("周杰伦", &board, cx);
    let titles = board.update(cx, |b, _| {
        let Rows::Entries(entries) = &b.rows else {
            panic!()
        };
        entries.iter().map(|e| e.title.clone()).collect::<Vec<_>>()
    });
    for title in ["晴天", "夜曲", "周杰伦", "周杰倫"] {
        assert!(titles.iter().any(|t| t == title), "{title} in {titles:?}");
    }
    click_in("row-0", "play-0", cx);
    until(&board, cx, |b| b.toast.is_some() || !b.finder.acting());
    assert_eq!(t.done(), [format!("Play Now: {}", titles[0])]);
    click_in("row-0", "play-next", cx);
    until(&board, cx, |b| b.toast.is_some());
    assert!(cx.debug_bounds("toast").is_some());
    assert!(t.done()[0].starts_with("Add Next: "));
    cx.executor().advance_clock(SAID);
    cx.run_until_parked();
    assert!(cx.debug_bounds("toast").is_none());
    assert_eq!(t.ordered(), [], "nothing else was pressed");
}

#[gpui::test]
fn an_album_opens_and_escape_goes_back_one_at_a_time(cx: &mut TestAppContext) {
    let (t, board, cx) = playing(cx);
    search("叶惠美", &board, cx);
    // An album, which the keys open too.
    cx.simulate_keystrokes("down enter");
    let songs = |b: &mut Board| b.finder.opened().is_some_and(|o| !o.busy);
    until(&board, cx, songs);
    board.update(cx, |b, _| assert_eq!(b.rows.len(), 2));
    cx.simulate_keystrokes("down down enter");
    until(&board, cx, |b| !b.finder.acting());
    assert_eq!(t.done(), ["Play Now: 东风破"]);
    click_in("row-0", "entry-more", cx);
    assert!(cx.debug_bounds("similar").is_some());
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(cx.debug_bounds("similar").is_none());
    assert!(board.update(cx, |b, _| b.finder.opened().is_some()));
    cx.simulate_keystrokes("escape");
    assert!(board.update(cx, |b, _| b.finder.opened().is_none()));
    click("row-0", cx);
    until(&board, cx, songs);
    click("back", cx);
    cx.simulate_keystrokes("escape");
    let left = board.update(cx, |b, cx| {
        (b.finder.found().is_none(), b.search.read(cx).text().len())
    });
    assert_eq!(left, (true, 0));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(cx.windows().is_empty());
}

#[gpui::test]
fn what_was_typed_before_there_is_a_zone_is_searched_for_then(cx: &mut TestAppContext) {
    let (mut t, board, cx) = open(cx);
    board.update_in(cx, |b, window, cx| {
        assert!(b.own.is_focused(window));
        b.enter("月光", window, cx);
    });
    changed(&board, cx);
    assert!(lock(&t.library).searched.is_empty());
    let two = json!([zone(1, "paused", "A", 1), zone(2, "paused", "B", 1)]);
    t.zones(two, &board, cx);
    assert!(lock(&t.library).searched.is_empty());
    board.update_in(cx, |b, window, _| assert!(b.own.is_focused(window)));
    t.news(News::Lost, &board, cx);
    assert!(cx.debug_bounds("plain-1").is_none());
    t.news(News::Zones(t.zones.clone()), &board, cx);
    click("plain-1", cx);
    board.update_in(cx, |b, window, cx| {
        assert!(b.search.focus_handle(cx).is_focused(window))
    });
    until(&board, cx, |b| b.finder.found().is_some_and(|f| !f.busy));
    assert_eq!(lock(&t.library).searched, ["月光"]);
    assert_eq!(t.ordered(), [Order::Keep("o2".into())]);
}

#[gpui::test]
fn a_volume_goes_to_where_it_is_clicked_or_pulled(cx: &mut TestAppContext) {
    let (mut t, board, cx) = playing(cx);
    // The server takes what it is asked.
    let sent = |t: &Test| match &t.ordered()[..] {
        [Order::Volume { output, to, ask }] if output == "o1" => {
            let (ask, done) = (*ask, true);
            lock(&t.player).news(News::Volume { ask, done });
            *to
        }
        other => panic!("{other:?}"),
    };
    // It is where it was clicked, louder or not.
    let far = along("volume", 0.95, cx);
    cx.simulate_click(far, Modifiers::none());
    assert_eq!(sent(&t), 95.);
    let first = |value| json!([zone(1, "playing", "歌", value)]);
    t.zones(first(95), &board, cx);
    // To take the knob, a little beside its middle, is not to move it.
    let beside =
        |part, cx: &mut VisualTestContext| along("volume", part, cx) + point(px(4.), px(0.));
    let (from, to) = (beside(0.95, cx), beside(0.1, cx));
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    assert_eq!(t.ordered(), []);
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    assert_eq!(sent(&t), 10.);
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    t.zones(first(10), &board, cx);
    t.ordered();
    let wheel = |by: f32| ScrollEvent {
        position: from,
        delta: ScrollDelta::Lines(point(0., by)),
        ..Default::default()
    };
    cx.simulate_mouse_move(from, None, Modifiers::none());
    // A notch is three lines. Less than a step waits for the rest of it.
    cx.simulate_event(wheel(1.));
    assert_eq!(t.ordered(), []);
    cx.simulate_event(wheel(2.));
    assert_eq!(sent(&t), 12.);
    cx.simulate_event(wheel(-3.));
    assert_eq!(sent(&t), 10.);
    click("mute", cx);
    let (output, on) = ("o1".into(), true);
    assert_eq!(t.ordered(), [Order::Mute { output, on }]);
}

#[gpui::test]
fn the_song_goes_to_where_its_bar_is_let_go(cx: &mut TestAppContext) {
    let (t, _board, cx) = playing(cx);
    let (from, to) = (along("song", 0.1, cx), along("song", 0.5, cx));
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    assert_eq!(t.ordered(), []);
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    let Some(Order::Seek { to, .. }) = t.ordered().pop() else {
        panic!()
    };
    assert!((99..=101).contains(&to), "{to}");
}

#[gpui::test]
fn it_is_chosen_where_to_play(cx: &mut TestAppContext) {
    let (mut t, board, cx) = playing(cx);
    click("devices", cx);
    click("join-0", cx);
    let both = vec!["o1".to_string(), "o2".into()];
    assert_eq!(t.ordered(), [Order::Group(both)]);
    click("move-0", cx);
    let moved = t.ordered();
    assert!(
        matches!(&moved[..], [Order::Transfer { from, to, .. }] if from == "o1" && to == "o2"),
        "{moved:?}"
    );
    assert!(cx.debug_bounds("zone-0").is_none(), "it is done");
    click("devices", cx);
    let name = at("zone-0", cx).center();
    cx.simulate_click(name, Modifiers::none());
    assert_eq!(t.ordered(), [Order::Keep("o2".into())]);
    // Two of them play the same.
    let mut group = zone(1, "playing", "歌", 30);
    let other = zone(2, "playing", "歌", 40)["outputs"][0].clone();
    group["outputs"].as_array_mut().unwrap().push(other);
    t.zones(json!([group]), &board, cx);
    click("devices", cx);
    click("part-1", cx);
    assert_eq!(t.ordered()[0], Order::Ungroup("o2".into()));
    // A press beside it closes it, and does nothing else.
    let beside = at("more", cx).center();
    cx.simulate_click(beside, Modifiers::none());
    cx.run_until_parked();
    assert!(cx.debug_bounds("part-1").is_none() && cx.debug_bounds("keys").is_none());
    assert_eq!(t.ordered(), []);
}

#[gpui::test]
fn this_computer_is_made_a_speaker_in_the_list(cx: &mut TestAppContext) {
    let (t, board, cx) = playing(cx);
    click("devices", cx);
    click("here", cx);
    assert_eq!(t.ordered(), [Order::Here(true)]);
    for standing in [Standing::Silent, Standing::Known, Standing::On] {
        t.news(News::Here(Some(standing)), &board, cx);
        // Only its own button switches it off.
        click("here", cx);
        assert_eq!(t.ordered(), []);
    }
    click("here-off", cx);
    assert_eq!(t.ordered(), [Order::Here(false)]);
    assert!(cx.debug_bounds("here-off").is_none());
    t.news(News::Lost, &board, cx);
    assert!(cx.debug_bounds("here").is_none(), "there is no server");
}

#[gpui::test]
fn lyrics_are_switched_off_in_the_menu_which_says_what_that_sends(cx: &mut TestAppContext) {
    let (_t, board, cx) = playing(cx);
    click("more", cx);
    assert!(
        cx.debug_bounds("lyrics").is_none(),
        "without a strip there is no place for them"
    );
    board.update(cx, |b, cx| {
        b.over = None;
        b.player().want_covers();
        cx.notify();
    });
    for on in [false, true] {
        click("more", cx);
        let (menu, told) = (at("lyrics", cx), at("told-lyrics", cx));
        assert!(told.top() >= menu.bottom() && told.size.height > px(16.));
        click("lyrics", cx);
        assert_eq!(board.update(cx, |b, _| b.player().look().lyrics), on);
        assert!(cx.debug_bounds("lyrics").is_none());
    }
}

#[gpui::test]
fn the_strip_is_chosen_in_the_menu(cx: &mut TestAppContext) {
    let (_t, board, cx) = playing(cx);
    click("more", cx);
    assert!(cx.debug_bounds("strip-classic").is_none(), "there is none");
    board.update(cx, |b, cx| {
        b.over = None;
        b.player().want_covers();
        cx.notify();
    });
    for (id, classic) in [("strip-classic", true), ("strip-words", false)] {
        click("more", cx);
        click(id, cx);
        assert_eq!(
            board.update(cx, |b, _| b.player().look().classic),
            classic,
            "{id}"
        );
        assert!(cx.debug_bounds(id).is_none());
    }
    // All of it is to be reached, however low the window is.
    cx.simulate_resize(gpui::size(px(super::WIDE), px(300.)));
    click("more", cx);
    let (menu, last) = (at("menu", cx), at("leave", cx));
    assert!(menu.bottom() <= px(300.) && last.top() > menu.bottom());
    cx.simulate_event(ScrollEvent {
        position: menu.center(),
        delta: ScrollDelta::Lines(point(0., -40.)),
        ..Default::default()
    });
    cx.run_until_parked();
    assert!(at("leave", cx).bottom() <= menu.bottom());
}

#[gpui::test]
fn the_keys_that_are_missing_are_filled_in_with_a_press(cx: &mut TestAppContext) {
    let (t, board, cx) = playing(cx);
    let own = Keys {
        play: "Ctrl+Alt+M".into(),
        ..Keys::default()
    };
    let news = News::Keys {
        keys: own.clone(),
        taken: vec![Press::Play],
        kept: None,
    };
    t.news(news, &board, cx);
    click("more", cx);
    click("keys", cx);
    click("keys-fill", cx);
    assert_eq!(t.ordered(), [Order::Keys(own.filled())]);
    assert!(cx.debug_bounds("keys-fill").is_none(), "none is missing");
    // The one that was there is as it was.
    assert_eq!(lock(&t.player).keys().unwrap().1, [Press::Play]);
}

#[gpui::test]
fn the_media_keys_are_for_other_places_once_that_is_chosen(cx: &mut TestAppContext) {
    let (t, _board, cx) = playing(cx);
    for on in [true, false] {
        click("more", cx);
        click("afar", cx);
        assert_eq!(lock(&t.player).look().afar, on);
    }
}

#[gpui::test]
fn hotkeys_are_set_by_pressing_them(cx: &mut TestAppContext) {
    let (t, board, cx) = playing(cx);
    let keys = |keys: Keys| News::Keys {
        keys,
        taken: vec![],
        kept: None,
    };
    t.news(keys(Keys::default()), &board, cx);
    click("more", cx);
    click("keys", cx);
    click("key-play", cx);
    let wrong = |cx: &mut VisualTestContext| board.update(cx, |b, _| b.wrong.take().is_some());
    for no in ["p", "ctrl-p", "ctrl-alt-;"] {
        cx.simulate_keystrokes(no);
        assert!(wrong(cx), "{no}");
    }
    assert_eq!(t.ordered(), [], "and nothing is played or paused");
    cx.simulate_keystrokes("ctrl-alt-p");
    let set = Keys {
        play: "Ctrl+Alt+P".into(),
        ..Keys::default()
    };
    assert_eq!(t.ordered(), [Order::Keys(set.clone())]);
    t.news(keys(set), &board, cx);
    click("key-next", cx);
    cx.simulate_keystrokes("ctrl-alt-p");
    assert!(wrong(cx), "one is for one");
    cx.simulate_keystrokes("escape");
    assert_eq!(t.ordered(), []);
    click("key-play", cx);
    cx.simulate_keystrokes("backspace");
    assert_eq!(t.ordered(), [Order::Keys(Keys::default())]);
    // Without the list nobody sees what the keys are for.
    click("key-play", cx);
    cx.simulate_resize(size(px(SMALL), px(HIGH)));
    cx.run_until_parked();
    cx.simulate_keystrokes("backspace space");
    assert_eq!(t.ordered(), [control("pause")]);
    cx.simulate_resize(size(px(WIDE), px(HIGH)));
    cx.run_until_parked();
    cx.simulate_keystrokes("escape");
    assert!(!board.update(cx, |b, _| b.keys));
}

#[test]
fn keys_are_written_as_they_are_kept() {
    let held = |control, alt, shift| Modifiers {
        control,
        alt,
        shift,
        ..Modifiers::none()
    };
    let write = |mods: Modifiers, key: &str| over::combo(&mods, key).ok();
    let both = held(true, true, false);
    for (key, written) in [
        ("pageup", "Ctrl+Alt+PageUp"),
        ("space", "Ctrl+Alt+Space"),
        ("f13", "Ctrl+Alt+F13"),
        ("5", "Ctrl+Alt+5"),
    ] {
        assert_eq!(write(both, key).as_deref(), Some(written));
    }
    // A letter with Shift is a letter, and a digit with it comes as a sign.
    let shift = held(true, false, true);
    assert_eq!(write(shift, "a").as_deref(), Some("Ctrl+Shift+A"));
    assert_eq!(write(held(true, false, false), "a"), None);
    if let Some(digit) = crate::win::digit('%') {
        let one = write(held(true, false, false), "%");
        assert_eq!(one, Some(format!("Ctrl+Shift+{digit}")));
    }
}

#[gpui::test]
fn without_the_list_the_keys_are_for_what_plays(cx: &mut TestAppContext) {
    let (t, board, cx) = playing(cx);
    cx.simulate_resize(size(px(SMALL), px(HIGH)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("row-0").is_none());
    assert!(lock(&t.player).look().small);
    cx.simulate_keystrokes("space enter");
    assert_eq!(t.ordered(), [control("pause"), control("pause")]);
    click("main", cx);
    assert_eq!(t.ordered(), [control("pause")]);
    cx.simulate_resize(size(px(WIDE), px(HIGH)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("row-0").is_some());
    assert!(!lock(&t.player).look().small);
    cx.simulate_input("x");
    let text = board.update(cx, |b, cx| b.search.read(cx).text().to_string());
    assert_eq!(text, "x");
}

#[gpui::test]
fn a_server_is_chosen_or_its_address_typed(cx: &mut TestAppContext) {
    let (t, board, cx) = open(cx);
    let server = Server {
        id: "a".into(),
        name: "书房".into(),
        at: ([192, 168, 1, 10], 9330).into(),
    };
    let found = |servers: Vec<Server>| News::Found {
        servers,
        failed: None,
    };
    t.news(found(vec![server.clone()]), &board, cx);
    click("plain-0", cx);
    assert_eq!(t.ordered(), [Order::Choose(server)]);
    t.news(found(vec![]), &board, cx);
    cx.simulate_input("192.168.1.9");
    cx.simulate_keystrokes("enter");
    let address = || Order::Address("192.168.1.9".into());
    assert_eq!(t.ordered(), [address()]);
    click("connect", cx);
    assert_eq!(t.ordered(), [address()]);
}

#[gpui::test]
fn without_the_server_nothing_can_be_pressed(cx: &mut TestAppContext) {
    let (t, board, cx) = playing(cx);
    t.news(News::Lost, &board, cx);
    for id in ["main", "next"] {
        click(id, cx);
    }
    cx.simulate_keystrokes("space ctrl-n down enter");
    assert_eq!(t.ordered(), []);
}

/// Whether the small window is there still, after so long.
fn stays(seconds: u64, cx: &mut VisualTestContext) -> bool {
    cx.executor().advance_clock(Duration::from_secs(seconds));
    cx.run_until_parked();
    !cx.windows().is_empty()
}

/// The small window beside the panel, with a zone that is as `state` says. The pointer is on it while the cell says so.
fn beside_the_panel<'a>(
    state: &str,
    cx: &'a mut TestAppContext,
) -> (
    Test,
    Entity<Board>,
    Rc<Cell<bool>>,
    &'a mut VisualTestContext,
) {
    let (mut t, board, cx) = open_as(None, (SMALL, HIGH), cx);
    t.zones(json!([zone(1, state, "歌", 30)]), &board, cx);
    let pointed = Rc::new(Cell::new(false));
    let is = pointed.clone();
    board.update_in(cx, |board, window, cx| {
        let alone = Alone {
            frame: None,
            rest: Some(Rest::begun()),
        };
        board.stands_alone(alone, window, cx);
        board.pointed = Box::new(move || is.get());
    });
    (t, board, pointed, cx)
}

#[gpui::test]
fn the_small_window_goes_soon_after_the_music_stopped(cx: &mut TestAppContext) {
    let (mut t, board, _, cx) = beside_the_panel("playing", cx);
    assert!(stays(3600, cx));
    t.zones(json!([zone(1, "stopped", "歌", 30)]), &board, cx);
    assert!(stays(4, cx));
    // The next song.
    t.zones(json!([zone(1, "playing", "二", 30)]), &board, cx);
    assert!(stays(60, cx));
    t.news(News::Lost, &board, cx);
    assert!(stays(4, cx));
    assert!(!stays(2, cx));
}

#[gpui::test]
fn the_small_window_stays_for_three_minutes_of_pause(cx: &mut TestAppContext) {
    let (t, _board, _, cx) = beside_the_panel("paused", cx);
    assert!(stays(170, cx));
    click("main", cx);
    assert_eq!(t.ordered(), [control("play")], "it can go on all the while");
    assert!(stays(9, cx));
    assert!(!stays(2, cx));
}

#[gpui::test]
fn the_small_window_does_not_go_from_under_the_pointer(cx: &mut TestAppContext) {
    let (_t, board, pointed, cx) = beside_the_panel("stopped", cx);
    pointed.set(true);
    assert!(stays(60, cx));
    // Held, the pointer may be anywhere.
    pointed.set(false);
    board.update(cx, |b, _| b.held = Some(Held::Song(0, 0.5)));
    assert!(stays(60, cx));
    board.update(cx, |b, _| b.held = None);
    assert!(!stays(3, cx));
}

#[gpui::test]
fn with_the_list_the_window_stays(cx: &mut TestAppContext) {
    let (_t, _board, _, cx) = beside_the_panel("stopped", cx);
    cx.simulate_resize(size(px(WIDE), px(HIGH)));
    assert!(stays(600, cx));
    cx.simulate_resize(size(px(SMALL), px(HIGH)));
    assert!(stays(4, cx), "it begins anew");
    assert!(!stays(2, cx));
}

#[gpui::test]
fn the_only_window_there_is_does_not_go_by_itself(cx: &mut TestAppContext) {
    let (t, board, cx) = open_as(None, (SMALL, HIGH), cx);
    t.news(News::Lost, &board, cx);
    assert!(stays(600, cx));
}

#[gpui::test]
fn while_it_unfolds_nothing_in_it_moves(cx: &mut TestAppContext) {
    let (t, board, cx) = playing(cx);
    let (cover, row) = (at("main", cx), at("row-0", cx));
    for (wide, part) in [(340., 0.1), (600., 0.7), (750., 0.98)] {
        board.update(cx, |board, _| {
            board.fold = Some(Fold {
                small: false,
                part,
                left: SMALL,
                edge: wide,
            });
        });
        cx.simulate_resize(size(px(wide), px(HIGH)));
        cx.run_until_parked();
        assert_eq!((at("main", cx), at("row-0", cx)), (cover, row));
        assert_eq!(board.update(cx, |b, _| b.wide), WIDE, "no width of its own");
    }
    // What is typed meanwhile is for the search already.
    cx.simulate_input("x");
    let text = board.update(cx, |b, cx| b.search.read(cx).text().to_string());
    assert_eq!(text, "x");
    assert!(!lock(&t.player).look().small);
}

#[test]
fn it_unfolds_fast_at_first() {
    assert_eq!((eased(0.), eased(1.), eased(3.)), (0., 1., 1.));
    assert!(eased(0.5) > 0.8);
    assert_eq!(between(SMALL, WIDE, 0.5), 540.);
    assert_eq!(between(WIDE, SMALL, 1.), SMALL);
}

#[gpui::test]
fn a_tv_is_chosen_to_show_it_and_told_about(cx: &mut TestAppContext) {
    use crate::cast::{find::Tv, How, Why};
    let (_t, board, cx) = playing(cx);
    click("more", cx);
    click("screens", cx);
    assert!(cx.debug_bounds("told-looks").is_some());
    let tv = Tv {
        id: "abc".into(),
        name: "客厅".into(),
        at: ([192, 0, 2, 7], 8009).into(),
    };
    let screen = |change: &dyn Fn(&mut crate::cast::Screens), cx: &mut VisualTestContext| {
        board.update(cx, |b, cx| {
            b.player().screen(change);
            cx.notify();
        });
        cx.run_until_parked();
    };
    screen(&|s| (s.looks, s.found) = (false, vec![tv.clone()]), cx);
    assert!(cx.debug_bounds("told-looks").is_none() && cx.debug_bounds("told-none").is_none());
    let wanted =
        |cx: &mut VisualTestContext| board.update(cx, |b, _| b.player().screens().wanted.is_some());
    click("screen-0", cx);
    assert!(wanted(cx) && cx.debug_bounds("told-screen").is_some());
    // It is there also when it did not answer this time.
    screen(&|s| (s.how, s.found) = (How::Shows, vec![]), cx);
    click("screen-0", cx);
    assert!(!wanted(cx));
    screen(
        &|s| (s.how, s.last) = (How::Not(Why::Silent), Some(tv.clone())),
        cx,
    );
    assert!(cx.debug_bounds("told-screen").is_some());
    click("under-first", cx);
    assert!(board.update(cx, |b, _| b.player().look().under_first));
    assert!(cx.debug_bounds("under-first").is_some(), "it stays open");
}
