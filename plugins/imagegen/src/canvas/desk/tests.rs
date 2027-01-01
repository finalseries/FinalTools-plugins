//! A person at a window that is not on the screen, and a service that is a function.

use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Mutex;

use gpui::{Modifiers, MouseButton, TestAppContext, VisualTestContext};
use serde_json::{json, Value};

use super::*;
use crate::canvas::book::tests::png;
use crate::canvas::library::tests::made as in_library;
use crate::canvas::net::{Answer, Lost};
use crate::canvas::work::tests::{drawn, say, ways, words};
use crate::wallet::tests::Folder;

type Cx<'a> = &'a mut VisualTestContext;
/// What was asked for, how many pictures went with it and whether some of the first is painted, and who waits for it.
type Asked = (String, usize, bool, Sender<Option<Answer>>);

/// Each request for a picture waits here until the test answers it. What is rewritten comes back at once.
fn service(folder: &Folder) -> (Ways, Receiver<Asked>) {
    let (tx, rx) = channel::<Asked>();
    let tx = Mutex::new(tx);
    let ways = ways(folder, move |url, _, body| {
        let body: Value = serde_json::from_slice(body).unwrap();
        if url.ends_with("/responses") {
            return Ok(words("说得更清楚"));
        }
        let prompt = body["prompt"].as_str().unwrap().to_string();
        let pictures = body["images"].as_array().map_or(0, Vec::len);
        let (answer, answered) = channel();
        let tx = tx.lock().unwrap().clone();
        let painted = prompt.contains("magenta");
        tx.send((prompt, pictures, painted, answer)).unwrap();
        answered.recv().ok().flatten().ok_or(Lost::Silent)
    });
    (ways, rx)
}

fn open<'a>(ways: &Ways, cx: &'a mut TestAppContext) -> (Entity<Desk>, Cx<'a>) {
    open_with(ways, false, cx)
}

/// `apart`: FinalTools has a page for who pays.
fn open_with<'a>(ways: &Ways, apart: bool, cx: &'a mut TestAppContext) -> (Entity<Desk>, Cx<'a>) {
    cx.executor().allow_parking();
    cx.update(|cx| cx.set_reduce_motion(true));
    let ways = ways.clone();
    let (desk, cx) = cx.add_window_view(|window, cx| Desk::new(ways, apart, window, cx));
    cx.simulate_resize(gpui::size(gpui::px(1400.), gpui::px(900.)));
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    (desk, cx)
}

/// With words on the canvas, a drawing of them, and one that goes on from that, which are drawn as they are said.
fn begin<'a>(ways: &Ways, cx: &'a mut TestAppContext) -> (Entity<Desk>, Cx<'a>) {
    let (desk, cx) = open(ways, cx);
    desk.update(cx, |d, cx| {
        let draw = Draw {
            rewrite: false,
            ..d.usual()
        };
        let path = d.path.clone();
        d.put(path, Board::new(Graph::example(&draw)));
        cx.notify();
    });
    cx.run_until_parked();
    (desk, cx)
}

fn see<T>(desk: &Entity<Desk>, cx: Cx, what: impl FnOnce(&mut Desk) -> T) -> T {
    desk.update(cx, |d, _| what(d))
}

/// Where a place on the canvas is in the window.
fn on(desk: &Entity<Desk>, at: (f32, f32), cx: Cx) -> Point<Pixels> {
    let (x, y) = see(desk, cx, |d| d.eye.screen(at));
    gpui::point(gpui::px(x), gpui::px(y))
}

fn middle(desk: &Entity<Desk>, id: Id, cx: Cx) -> Point<Pixels> {
    let at = see(desk, cx, |d| {
        let a = layout::area(&d.board, d.board.graph.node(id).unwrap());
        (a.x + a.w / 2., a.y + a.h / 2.)
    });
    on(desk, at, cx)
}

/// The button that goes on from the box that is picked.
fn out(desk: &Entity<Desk>, id: Id, cx: Cx) -> Point<Pixels> {
    let at = see(desk, cx, |d| {
        layout::out(&layout::area(&d.board, d.board.graph.node(id).unwrap()))
    });
    on(desk, at, cx)
}

fn click(at: Point<Pixels>, cx: Cx) {
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
}

#[track_caller]
fn drag(from: Point<Pixels>, to: Point<Pixels>, cx: Cx) {
    let none = Modifiers::default();
    cx.simulate_mouse_down(from, MouseButton::Left, none);
    let half = gpui::point((from.x + to.x) / 2., (from.y + to.y) / 2.);
    cx.simulate_mouse_move(half, MouseButton::Left, none);
    cx.simulate_mouse_move(to, MouseButton::Left, none);
    cx.simulate_mouse_up(to, MouseButton::Left, none);
    cx.run_until_parked();
}

#[track_caller]
fn until(desk: &Entity<Desk>, cx: Cx, what: impl Fn(&Desk) -> bool) {
    for _ in 0..500 {
        cx.run_until_parked();
        if desk.update(cx, |d, _| what(d)) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("it never came to that");
}

fn links(desk: &Entity<Desk>, cx: Cx) -> Vec<(Id, Id)> {
    see(desk, cx, |d| {
        let links = d.board.graph.links.iter();
        links.map(|l| (l.from, l.to)).collect()
    })
}

fn text(id: Id) -> impl Fn(&mut Desk) -> String {
    move |d| d.board.graph.text(id).unwrap().to_string()
}

const LONG: Duration = Duration::from_secs(10);
const NOWHERE: Point<Pixels> = Point {
    x: gpui::px(420.),
    y: gpui::px(690.),
};

#[gpui::test]
fn a_wire_highlights_only_the_top_box_and_checks_again_on_release(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let (ways, _asked) = service(&folder);
    let (desk, cx) = begin(&ways, cx);
    desk.update(cx, |d, cx| {
        let graph = &mut d.board.graph;
        let x = graph.node(2).unwrap().x;
        graph.node_mut(3).unwrap().x = x;
        d.hold = Some(Hold::Wire(Wire {
            id: 1,
            from: (0., 0.),
            at: (x + 20., 20.),
        }));
        cx.notify();
    });
    cx.run_until_parked();
    desk.update(cx, |d, cx| {
        // At the instant the ring starts to fade it still has its drawn value.
        assert_eq!(d.moves.to(Key::Ring(3), 0.), 1.);
        assert_eq!(d.moves.to(Key::Ring(2), 0.), 0.);
        // The words are already linked to the box now on top.
        d.board.graph.raise(2);
        cx.notify();
    });
    cx.run_until_parked();
    desk.update(cx, |d, cx| {
        assert_eq!(d.moves.to(Key::Ring(3), 0.), 0.);
        assert_eq!(d.moves.to(Key::Ring(2), 0.), 0.);
        d.board.graph.raise(3);
        d.release(NOWHERE, true, cx);
    });
    assert_eq!(links(&desk, cx), [(1, 2), (2, 3), (1, 3)]);
}

#[gpui::test]
fn boxes_are_moved_and_linked_and_it_all_goes_back(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let (ways, _asked) = service(&folder);
    let (desk, cx) = begin(&ways, cx);
    assert_eq!(links(&desk, cx), [(1, 2), (2, 3)]);
    let first = see(&desk, cx, |d| d.board.graph.clone());

    let from = middle(&desk, 1, cx);
    let k = see(&desk, cx, |d| d.eye.k);
    let to = gpui::point(from.x - gpui::px(30. * k), from.y);
    drag(from, to, cx);
    let x = see(&desk, cx, |d| d.board.graph.node(1).unwrap().x);
    assert_eq!((x, see(&desk, cx, |d| d.picked.len())), (-30., 0));

    // Words into the second drawing as well.
    let at = middle(&desk, 1, cx);
    click(at, cx);
    assert_eq!(see(&desk, cx, |d| d.picked.clone()), [1]);
    let (from, to) = (out(&desk, 1, cx), middle(&desk, 3, cx));
    drag(from, to, cx);
    assert_eq!(links(&desk, cx), [(1, 2), (2, 3), (1, 3)]);
    // It cannot go round. Without a picture there is nothing to pull.
    desk.update(cx, |d, cx| {
        d.hold = Some(Hold::Wire(Wire {
            id: 3,
            from: (0., 0.),
            at: (400., 100.),
        }));
        assert_eq!(d.aimed(), None);
        d.release(NOWHERE, true, cx);
        assert!(d.said.contains("绕成一圈"));
    });
    // A press on a link picks it, and it can be taken away.
    let on_link = see(&desk, cx, |d| {
        let link = Link { from: 1, to: 2 };
        let [a, b] = layout::ends(&d.board, link).unwrap();
        ((a.0 + b.0) / 2., (a.1 + b.1) / 2.)
    });
    let at = on(&desk, on_link, cx);
    click(at, cx);
    cx.simulate_keystrokes("delete");
    assert_eq!(links(&desk, cx), [(2, 3), (1, 3)]);
    // Let go on nothing, a link makes the drawing it needs.
    let at = middle(&desk, 1, cx);
    click(at, cx);
    let from = out(&desk, 1, cx);
    drag(from, NOWHERE, cx);
    assert_eq!(links(&desk, cx), [(2, 3), (1, 3), (1, 4)]);
    assert!(see(&desk, cx, |d| d.board.graph.draw(4).is_some()));

    cx.simulate_keystrokes("escape ctrl-z ctrl-z ctrl-z ctrl-z");
    let mut nodes = see(&desk, cx, |d| d.board.graph.nodes.clone());
    // The one that was touched last lies on top.
    nodes.sort_by_key(|n| n.id);
    assert_eq!(nodes, first.nodes);
    assert_eq!(links(&desk, cx), [(1, 2), (2, 3)]);
    cx.simulate_keystrokes("ctrl-y ctrl-y ctrl-y ctrl-shift-z");
    assert_eq!(links(&desk, cx), [(2, 3), (1, 3), (1, 4)]);
}

#[gpui::test]
fn what_is_typed_is_one_step_and_is_there_next_time(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let (ways, _asked) = service(&folder);
    let (desk, cx) = begin(&ways, cx);
    let at = middle(&desk, 1, cx);
    click(at, cx);
    // The box at the bottom has its words, and they are written there.
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("雪地里的狐狸f");
    assert_eq!(see(&desk, cx, text(1)), "雪地里的狐狸f");
    // Once somebody types, keys that do something to a card are only for the text.
    cx.simulate_keystrokes("backspace");
    assert_eq!(see(&desk, cx, text(1)), "雪地里的狐狸");
    cx.simulate_keystrokes("escape ctrl-z");
    assert!(see(&desk, cx, text(1)).contains("橘猫"));
    cx.simulate_keystrokes("ctrl-y");
    let at = middle(&desk, 1, cx);
    click(at, cx);
    cx.simulate_keystrokes("delete");
    assert_eq!(see(&desk, cx, |d| d.board.graph.nodes.len()), 2);
    // What was typed for nothing yet is not what the card said.
    assert_eq!(
        cx.update(|_, cx| desk.read(cx).field.read(cx).text().to_string()),
        ""
    );
    desk.update(cx, |d, cx| d.do_after(cx));
    assert_eq!(see(&desk, cx, text(1)), "雪地里的狐狸");
    cx.executor().advance_clock(SAVE * 2);
    cx.run_until_parked();
    let list = ways.book.list();
    assert_eq!((list.len(), list[0].title.as_str()), (1, "雪地里的狐狸"));
    let (again, cx) = open(&ways, cx);
    assert_eq!(see(&again, cx, text(1)), "雪地里的狐狸");
}

#[gpui::test]
fn a_line_on_an_empty_canvas_is_drawn_and_then_changed(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let (ways, asked) = service(&folder);
    let (desk, cx) = open(&ways, cx);
    assert!(see(&desk, cx, |d| d.board.graph.nodes.is_empty()));
    cx.simulate_input("一只猫");
    cx.simulate_keystrokes("enter");
    let (prompt, pictures, painted, answer) = asked.recv_timeout(LONG).unwrap();
    assert_eq!(
        (prompt.as_str(), pictures, painted),
        ("说得更清楚", 0, false)
    );
    answer
        .send(Some(drawn(&png(40, 40, [200, 10, 10]))))
        .unwrap();
    until(&desk, cx, |d| d.queue.is_empty());
    see(&desk, cx, |d| {
        let made = d.made(1).unwrap();
        assert_eq!(made.said.as_deref(), Some("说得更清楚"));
        assert_eq!(made.origin.prompt, "一只猫", "the person's own words stay");
        assert_eq!(d.board.graph.text(1), Some("一只猫"));
        assert!(d.board.right(1) && d.picked == [1]);
    });
    // The button beside it goes on from it, and the box is for that one.
    let at = out(&desk, 1, cx);
    click(at, cx);
    assert_eq!(links(&desk, cx), [(1, 2)]);
    cx.simulate_input("戴上帽子");
    cx.simulate_keystrokes("enter");
    let (_, pictures, _, answer) = asked.recv_timeout(LONG).unwrap();
    assert_eq!(pictures, 1);
    answer.send(Some(drawn(&png(40, 40, [9; 3])))).unwrap();
    until(&desk, cx, |d| d.queue.is_empty());
    assert_eq!(see(&desk, cx, text(2)), "戴上帽子");
    // In the words as they are, once that is wanted.
    desk.update(cx, |d, cx| {
        d.set(|own| own.rewrite = false, cx);
        d.draw(2, cx);
    });
    let (prompt, _, _, answer) = asked.recv_timeout(LONG).unwrap();
    assert_eq!(prompt, "戴上帽子");
    answer.send(None).unwrap();
    until(&desk, cx, |d| d.queue.is_empty());
    assert!(!see(&desk, cx, |d| d.usual().rewrite), "it stays so");
}

#[gpui::test]
fn keys_that_are_for_the_text_take_nothing_away(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let (ways, _asked) = service(&folder);
    let (desk, cx) = begin(&ways, cx);
    let at = middle(&desk, 3, cx);
    click(at, cx);
    cx.simulate_keystrokes("backspace");
    assert_eq!(see(&desk, cx, text(3)), "换成下雪的晚上，猫和构图不");
    // From then on that one is for the text as well.
    cx.simulate_keystrokes("delete");
    assert_eq!(see(&desk, cx, |d| d.board.graph.nodes.len()), 3);
    // Shift takes one more, and it is all taken away at once and had back.
    let at = middle(&desk, 2, cx);
    cx.simulate_click(at, Modifiers::shift());
    cx.run_until_parked();
    assert_eq!(see(&desk, cx, |d| d.picked.clone()), [3, 2]);
    cx.simulate_keystrokes("backspace");
    assert_eq!(see(&desk, cx, |d| d.board.graph.nodes.len()), 1);
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(see(&desk, cx, |d| d.board.graph.nodes.len()), 3);
    cx.simulate_keystrokes("escape ctrl-a");
    assert_eq!(see(&desk, cx, |d| d.picked.len()), 3);
}

#[gpui::test]
fn only_what_is_painted_over_becomes_another_one(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let (ways, asked) = service(&folder);
    let (desk, cx) = open(&ways, cx);
    let file = folder.0.join("mine.png");
    std::fs::write(&file, png(400, 400, [200, 10, 10])).unwrap();
    desk.update(cx, |d, cx| d.add_files(vec![file], None, None, cx));
    until(&desk, cx, |d| d.board.graph.nodes.len() == 1);
    assert_eq!(see(&desk, cx, |d| d.picked.clone()), [1]);
    cx.simulate_keystrokes("space");
    desk.update(cx, |d, cx| {
        assert!(d.large.is_some());
        d.set(|own| own.rewrite = false, cx);
        d.begin_paint(cx);
    });
    cx.run_until_parked();
    cx.simulate_input("一只鸟");
    cx.simulate_keystrokes("enter");
    assert!(see(&desk, cx, |d| d.said.contains("先在图上涂")));
    let at = |x: f32| gpui::point(gpui::px(x), gpui::px(430.));
    drag(at(640.), at(760.), cx);
    cx.simulate_keystrokes("enter");
    let (prompt, pictures, painted, answer) = asked.recv_timeout(LONG).unwrap();
    assert!(prompt.starts_with("一只鸟") && pictures == 2 && painted);
    answer
        .send(Some(drawn(&png(400, 400, [10, 10, 200]))))
        .unwrap();
    until(&desk, cx, |d| d.queue.is_empty());
    let made = see(&desk, cx, |d| d.own_file(2).unwrap());
    let made = image::open(made).unwrap().into_rgb8();
    let (w, h) = made.dimensions();
    let far = |p: [u8; 3], q: [u8; 3]| p.iter().zip(q).all(|(a, b)| a.abs_diff(b) < 12);
    assert!(far(made.get_pixel(w / 2, h / 2).0, [10, 10, 200]));
    assert!(
        far(made.get_pixel(4, 4).0, [200, 10, 10]),
        "it is as it was"
    );

    // It can be painted again, with what was painted there. Esc leaves that, and then the picture.
    desk.update(cx, |d, cx| d.paint_again(2, cx));
    cx.run_until_parked();
    assert!(see(&desk, cx, |d| d.large.as_ref().unwrap().is_painted()));
    cx.simulate_keystrokes("ctrl-z");
    assert!(!see(&desk, cx, |d| d.large.as_ref().unwrap().is_painted()));
    cx.simulate_keystrokes("escape");
    assert!(see(&desk, cx, |d| d
        .large
        .as_ref()
        .is_some_and(|l| !l.paints())));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(see(&desk, cx, |d| d.large.is_none()));
    // Taken off, there is nothing painted any more.
    desk.update(cx, |d, cx| d.take_off(Link { from: 1, to: 2 }, cx));
    assert!(see(&desk, cx, |d| d
        .board
        .graph
        .draw(2)
        .unwrap()
        .paint
        .is_none()));
}

#[gpui::test]
fn pictures_go_from_the_library_onto_the_canvas(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let (ways, _asked) = service(&folder);
    let downloads = ways.downloads.clone().unwrap();
    let old = in_library(&downloads, "old.png", "旧的狐狸", Some(1_000));
    let new = in_library(&downloads, "new.png", "新的猫", Some(200_000));
    let (desk, cx) = begin(&ways, cx);
    until(&desk, cx, |d| d.shelf.all.len() == 2);
    assert!(!see(&desk, cx, |d| d.shelf.open));
    desk.update(cx, |d, cx| d.open_shelf(true, false, cx));
    cx.run_until_parked();
    // The newest one is the first.
    let first = gpui::point(gpui::px(50.), gpui::px(130.));
    let at = middle(&desk, 3, cx);
    drag(first, at, cx);
    until(&desk, cx, |d| d.board.graph.nodes.len() == 4);
    see(&desk, cx, |d| {
        assert_eq!(d.board.graph.references(3), [2, 4]);
        assert_eq!(d.file_of(4), Some(new.clone()));
    });
    // The same one once more is the one that is there.
    let at = middle(&desk, 2, cx);
    drag(first, at, cx);
    until(&desk, cx, |d| d.board.graph.references(2) == [4]);
    assert_eq!(see(&desk, cx, |d| d.board.graph.nodes.len()), 4);
    // On nothing it is a box of its own, and on a picture it is in its place.
    let second = gpui::point(first.x, gpui::px(130. + 94. + 36.));
    drag(second, gpui::point(gpui::px(1250.), gpui::px(690.)), cx);
    until(&desk, cx, |d| d.board.graph.nodes.len() == 5);
    assert_eq!(see(&desk, cx, |d| d.file_of(5)), Some(old.clone()));
    let at = middle(&desk, 4, cx);
    drag(second, at, cx);
    until(&desk, cx, |d| d.file_of(4) == Some(old.clone()));
    assert!(see(&desk, cx, |d| d.said == "换好了"));
    // A press looks at it.
    click(first, cx);
    assert!(see(&desk, cx, |d| d.large.is_some()));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();

    // It is searched, and marked.
    desk.update(cx, |d, cx| d.like(std::slice::from_ref(&old), cx));
    assert!(ways.book.kept().liked.contains("old.png"));
    // What is thrown away can be had back.
    desk.update(cx, |d, cx| d.throw_away(vec![old.clone()], cx));
    until(&desk, cx, |d| d.shelf.all.len() == 1);
    assert!(!old.exists() && see(&desk, cx, |d| d.board.picture(5).is_some()));
    until(&desk, cx, |d| d.said.contains("回收站"));
    desk.update(cx, |d, cx| d.do_after(cx));
    until(&desk, cx, |d| d.shelf.all.len() == 2);
    assert!(old.exists() && see(&desk, cx, |d| d.likes(&old)));
}

#[gpui::test]
fn a_press_draws_what_goes_into_it_first(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let (ways, asked) = service(&folder);
    let (desk, cx) = begin(&ways, cx);
    let at = middle(&desk, 3, cx);
    click(at, cx);
    cx.simulate_keystrokes("ctrl-enter");
    let (prompt, pictures, _, answer) = asked.recv_timeout(LONG).unwrap();
    assert!(prompt.contains("橘猫") && pictures == 0);
    assert!(asked.try_recv().is_err(), "the other one waits for it");
    answer
        .send(Some(drawn(&png(30, 20, [200, 10, 10]))))
        .unwrap();
    until(&desk, cx, |d| d.made(2).is_some());
    let (prompt, pictures, _, answer) = asked.recv_timeout(LONG).unwrap();
    assert!(prompt.contains("下雪") && pictures == 1);
    // Pictures on their way are not left behind.
    assert!(!desk.update(cx, |d, cx| d.may_close(cx)));
    assert!(see(&desk, cx, |d| std::mem::take(&mut d.asks)));
    // The canvas is another one meanwhile.
    let path = see(&desk, cx, |d| d.path.clone());
    desk.update(cx, |d, cx| d.new_board(cx));
    answer
        .send(Some(drawn(&png(30, 20, [10, 10, 200]))))
        .unwrap();
    until(&desk, cx, |d| d.queue.is_empty());
    assert!(see(&desk, cx, |d| d.board.results.is_empty()));
    desk.update(cx, |d, cx| d.open(&path, cx));
    assert!(see(&desk, cx, |d| d.board.right(2) && d.board.right(3)));
    assert!(see(&desk, cx, |d| d.plan_all().is_empty()));
    let kept = std::fs::read_dir(folder.0.join("downloads")).unwrap();
    assert_eq!(kept.count(), 2);

    // Other words, and both are to be made again. The pictures stay, whatever is taken back.
    desk.update(cx, |d, cx| {
        d.keep(cx);
        *d.board.graph.text_mut(1).unwrap() = "黑猫".into();
        assert_eq!(d.plan_all(), [2, 3]);
        assert_eq!(d.plan(3), [3], "the one that is there was chosen");
        d.step(true, cx);
        assert!(d.plan_all().is_empty() && d.made(3).is_some());
        assert!(d.may_close(cx));
    });
}

#[gpui::test]
fn a_canvas_gets_its_picture_even_if_nothing_was_changed(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let (ways, asked) = service(&folder);
    let (desk, cx) = begin(&ways, cx);
    desk.update(cx, |d, cx| d.draw(2, cx));
    let (_, _, _, answer) = asked.recv_timeout(LONG).unwrap();
    // At once, before it is saved by itself.
    let path = see(&desk, cx, |d| d.path.clone());
    desk.update(cx, |d, cx| d.new_board(cx));
    answer.send(Some(drawn(&png(30, 20, [9; 3])))).unwrap();
    until(&desk, cx, |d| d.queue.is_empty());
    desk.update(cx, |d, cx| d.open(&path, cx));
    assert!(see(&desk, cx, |d| d.path == path && d.made(2).is_some()));
}

#[gpui::test]
fn who_comes_back_keeps_the_window(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let (ways, _asked) = service(&folder);
    let (desk, cx) = open(&ways, cx);
    see(&desk, cx, |d| d.leaves = true);
    cx.deactivate_window();
    cx.run_until_parked();
    assert!(see(&desk, cx, |d| d.leaves), "it is out of sight");
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    assert!(!see(&desk, cx, |d| d.leaves));
}

#[gpui::test]
fn a_failure_is_said_where_it_is_and_what_is_lacking_before(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let (ways, asked) = service(&folder);
    let (desk, cx) = begin(&ways, cx);
    cx.simulate_keystrokes("ctrl-shift-enter");
    let (_, _, _, answer) = asked.recv_timeout(LONG).unwrap();
    let error =
        json!({"message": "no", "code": "moderation_blocked", "type": "invalid_request_error"});
    answer
        .send(Some(say(400, json!({ "error": error }))))
        .unwrap();
    until(&desk, cx, |d| d.queue.is_empty());
    see(&desk, cx, |d| {
        let why = |id| d.failed.get(&(d.path.clone(), id)).unwrap().clone();
        assert!(!why(2).is_empty() && why(3).contains("前面"));
        assert_eq!(d.plan_all(), [2, 3]);
    });
    // Without words nothing is asked for.
    desk.update(cx, |d, cx| {
        let id = d.board.graph.add(0., 900., Kind::Draw(d.usual()));
        assert_eq!(d.plan_all(), [2, 3], "that one is left out");
        d.draw(id, cx);
        assert!(d.said.contains("先写下") && d.queue.is_empty());
    });
    ways.safe.change(|w| w.session = None).unwrap();
    desk.update(cx, |d, cx| d.draw_all(cx));
    assert!(see(&desk, cx, |d| d.sheet.is_some() && d.queue.is_empty()));
    assert!(asked.try_recv().is_err());
}

fn picks(d: &mut Desk, id: Id) -> (Lane, String) {
    let draw = d.board.graph.draw(id).unwrap();
    (draw.lane, draw.model.clone())
}

#[gpui::test]
fn who_has_nothing_to_pay_with_signs_in_and_it_is_drawn(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let openai = crate::canvas::sign_in::tests::openai(2);
    let (tx, asked) = channel();
    let tx = Mutex::new(tx);
    let ways = ways(&folder, move |url, headers, _| {
        if let Some(answer) = openai(url) {
            return Ok(answer);
        }
        let who = crate::api::header(headers, "authorization").unwrap();
        tx.lock().unwrap().send(who.to_string()).unwrap();
        Ok(drawn(&png(30, 20, [9; 3])))
    });
    ways.safe.change(|w| *w = Wallet::default()).unwrap();
    let (desk, cx) = open(&ways, cx);
    desk.update(cx, |d, _| {
        d.kept.draw = Some(Draw {
            rewrite: false,
            ..Draw::default()
        });
    });
    cx.simulate_input("猫");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(see(&desk, cx, |d| d.sheet.is_some() && d.queue.is_empty()));
    // What is typed now is not for the box behind the card.
    cx.simulate_keystrokes("delete");
    desk.update(cx, |d, cx| d.begin_sign_in(cx));
    until(&desk, cx, |d| d.board.picture(1).is_some());
    see(&desk, cx, |d| {
        assert!(d.sheet.is_none() && d.can_pay(Lane::Account) && !d.can_pay(Lane::Key));
    });
    assert_eq!(asked.recv_timeout(LONG).unwrap(), "Bearer access-9");
    assert_eq!(ways.safe.load().session.unwrap().refresh, "refresh-9");
}

#[gpui::test]
fn a_key_is_pasted_and_what_it_costs_is_seen_first(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let (ways, asked) = service(&folder);
    ways.safe.change(|w| *w = Wallet::default()).unwrap();
    let (desk, cx) = open(&ways, cx);
    cx.simulate_input("猫");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    desk.update(cx, |d, cx| d.open_sheet_to(Lane::Gemini, cx));
    cx.run_until_parked();
    let paste = |text: &str, cx: Cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(text.into()));
        cx.simulate_keystrokes("ctrl-v");
        cx.run_until_parked();
    };
    paste("sk-0123456789012345678901234567890", cx);
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(see(&desk, cx, |d| d.sheet.is_some() && !d.can_pay(Lane::Gemini)));
    cx.simulate_keystrokes("ctrl-a delete");
    paste("AIza0123456789012345678901234567890", cx);
    see(&desk, cx, |d| {
        assert!(d.can_pay(Lane::Gemini) && d.sheet.is_none());
        assert_eq!(picks(d, 1).0, Lane::Gemini);
        assert_eq!(d.usual().lane, Lane::Gemini);
        assert!(d.queue.is_empty(), "it was to be the subscription");
        assert_eq!(d.board.graph.text(1), Some("猫"));
    });
    assert!(asked.try_recv().is_err());
    // Taking it away is asked for twice.
    desk.update(cx, |d, cx| {
        d.open_sheet(cx);
        d.take_away(Lane::Gemini, cx);
        assert!(d.can_pay(Lane::Gemini));
        d.take_away(Lane::Gemini, cx);
        assert!(!d.can_pay(Lane::Gemini));
    });
    cx.simulate_keystrokes("escape");
    assert!(see(&desk, cx, |d| d.sheet.is_none()));
}

#[gpui::test]
fn what_was_typed_before_the_window_was_there_is_a_new_drawing(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let (ways, _asked) = service(&folder);
    let (desk, cx) = begin(&ways, cx);
    desk.update(cx, |d, cx| {
        d.pick(2);
        d.write(" 一只猫 ", cx);
    });
    cx.run_until_parked();
    let said = |d: &mut Desk| (d.edits, d.draft.clone(), d.picked.len());
    assert_eq!(see(&desk, cx, said), (Edits::New, "一只猫".into(), 0));
    desk.update(cx, |d, cx| {
        d.write("  ", cx);
        d.write("戴帽子", cx);
        assert_eq!(d.field.read(cx).text(), "一只猫\n戴帽子");
    });
}

#[gpui::test]
fn pictures_from_elsewhere_become_boxes(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let (ways, _asked) = service(&folder);
    let (desk, cx) = begin(&ways, cx);
    let files: Vec<PathBuf> = (0..5u8)
        .map(|n| {
            let path = folder.0.join(format!("{n}.png"));
            std::fs::write(&path, png(8, 6, [n; 3])).unwrap();
            path
        })
        .chain([folder.0.join("none.png")])
        .collect();
    desk.update(cx, |d, cx| d.add_files(files, Some(2), None, cx));
    until(&desk, cx, |d| d.board.graph.nodes.len() == 8);
    see(&desk, cx, |d| {
        assert_eq!(d.board.graph.references(2).len(), 4, "no more go into one");
        assert!(d.said.contains("none.png"));
        let given = d.board.graph.references(2)[0];
        assert!(d.board.picture(given).is_some());
    });
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(see(&desk, cx, |d| d.board.graph.nodes.len()), 3);
}

#[gpui::test]
fn it_is_saved_at_the_end_and_closed_all_the_same_when_it_cannot_be(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let (ways, _asked) = service(&folder);
    let (desk, cx) = begin(&ways, cx);
    desk.update(cx, |d, cx| {
        d.changed(cx);
        assert!(!d.path.exists() && d.keep_latest(cx) && d.path.exists());
        d.changed(cx);
        std::fs::remove_dir_all(&folder.0).unwrap();
        assert!(!d.may_close(cx) && d.said.contains("没存下来"));
        assert!(d.may_close(cx), "that was said");
    });
    assert!(!folder.0.exists(), "nothing makes it again");
}

#[gpui::test]
fn what_lies_over_the_canvas_keeps_the_mouse(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let (ways, _asked) = service(&folder);
    in_library(&ways.downloads.clone().unwrap(), "a.png", "猫", Some(1_000));
    let (desk, cx) = begin(&ways, cx);
    until(&desk, cx, |d| d.shelf.all.len() == 1);
    let none = Modifiers::default();
    let wheel = |at, cx: Cx| {
        cx.simulate_event(gpui::ScrollEvent {
            position: at,
            delta: gpui::ScrollDelta::Lines(gpui::point(0., 3.)),
            ..Default::default()
        });
        cx.run_until_parked();
    };
    let zoom = |d: &mut Desk| d.view.k;
    // The line at the bottom.
    let line = gpui::point(gpui::px(700.), gpui::px(855.));
    let k = see(&desk, cx, zoom);
    wheel(line, cx);
    assert_eq!(see(&desk, cx, zoom), k);
    cx.simulate_mouse_down(line, MouseButton::Right, none);
    cx.simulate_mouse_down(line, MouseButton::Middle, none);
    assert!(see(&desk, cx, |d| d.menu.is_none() && d.hold.is_none()));
    // Beside it they are the canvas's.
    cx.simulate_mouse_down(NOWHERE, MouseButton::Right, none);
    assert!(see(&desk, cx, |d| d.menu.take().is_some()));
    wheel(NOWHERE, cx);
    assert_ne!(see(&desk, cx, zoom), k);

    // So it is with a menu and the library.
    desk.update(cx, |d, cx| {
        d.open_shelf(true, false, cx);
        d.menu = Some(Menu::Boards {
            all: d.book().list(),
            sure: false,
        });
        cx.notify();
    });
    cx.run_until_parked();
    let k = see(&desk, cx, zoom);
    let menu = gpui::point(gpui::px(330.), gpui::px(80.));
    for at in [menu, gpui::point(gpui::px(100.), gpui::px(600.))] {
        wheel(at, cx);
        cx.simulate_mouse_down(at, MouseButton::Right, none);
        cx.simulate_mouse_down(at, MouseButton::Middle, none);
        see(&desk, cx, |d| {
            assert!(matches!(d.menu, Some(Menu::Boards { .. })) && d.hold.is_none());
            assert_eq!(d.view.k, k);
        });
    }

    // Some lie over all of it.
    type Over = fn(&mut Desk, &mut Context<Desk>);
    let all: [Over; 3] = [
        |d, cx| d.open_sheet(cx),
        |d, _| d.asks = true,
        |d, cx| d.look_at_file(d.shelf.all[0].path.clone(), cx),
    ];
    for over in all {
        desk.update(cx, |d, cx| {
            d.open_shelf(false, false, cx);
            (d.sheet, d.asks) = (None, false);
            d.pick(2);
            over(d, cx);
            cx.notify();
        });
        cx.run_until_parked();
        for at in [NOWHERE, gpui::point(gpui::px(700.), gpui::px(450.))] {
            wheel(at, cx);
            cx.simulate_mouse_down(at, MouseButton::Right, none);
            cx.simulate_mouse_down(at, MouseButton::Middle, none);
            see(&desk, cx, |d| {
                assert!(d.menu.is_none() && d.hold.is_none());
                assert_eq!((&d.picked[..], d.view.k), (&[2][..], k));
            });
        }
    }
    assert!(see(&desk, cx, |d| d.large.is_some()));
}

#[gpui::test]
fn what_comes_late_is_for_nobody_who_is_gone(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let (ways, _asked) = service(&folder);
    let (desk, cx) = begin(&ways, cx);
    let file = folder.0.join("a.png");
    std::fs::write(&file, png(8, 6, [1; 3])).unwrap();
    desk.update(cx, |d, cx| {
        d.add_files(vec![file], Some(2), None, cx);
        d.board.graph.remove(&[2]);
    });
    until(&desk, cx, |d| d.board.graph.nodes.len() == 3);
    see(&desk, cx, |d| {
        let one = d.one().expect("only the new one is picked");
        assert!(d.board.picture(one).is_some());
    });
}

#[gpui::test]
fn a_canvas_that_cannot_be_deleted_is_still_to_be_saved(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let (ways, _asked) = service(&folder);
    let (desk, cx) = begin(&ways, cx);
    desk.update(cx, |d, cx| {
        d.changed(cx);
        // Not a file, so it is not removed as one.
        std::fs::create_dir_all(&d.path).unwrap();
        d.delete_board(cx);
        assert!(d.dirty && d.said.contains("没删掉"));
        assert_eq!(d.board.graph.nodes.len(), 3);
    });
}

#[gpui::test]
fn on_an_empty_canvas_a_press_with_ctrl_looks_at_the_picture(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let (ways, _asked) = service(&folder);
    let downloads = ways.downloads.clone().unwrap();
    let file = in_library(&downloads, "a.png", "猫", Some(1_000));
    let (desk, cx) = open(&ways, cx);
    until(&desk, cx, |d| d.shelf.all.len() == 1);
    desk.update(cx, |d, cx| {
        d.press_on_shelf(file, true, cx);
        assert!(d.large.is_some() && !d.shelf.picking && d.shelf.picks.is_empty());
    });
}

#[gpui::test]
fn a_box_is_lifted_while_the_mouse_has_it(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let (ways, _asked) = service(&folder);
    let (desk, cx) = begin(&ways, cx);
    let from = middle(&desk, 2, cx);
    let lift = |d: &mut Desk| {
        let up = d.held(2);
        d.moves.to(Key::Lift(2), f32::from(u8::from(up)))
    };
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    let to = gpui::point(from.x + gpui::px(40.), from.y);
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
    see(&desk, cx, |d| {
        d.moves.still = false;
        d.moves.now += Duration::from_secs(1);
    });
    // Drawn twice, it is as high as before.
    desk.update(cx, |d, cx| {
        for _ in 0..2 {
            d.show_box(2, false, cx);
            d.moves.now += Duration::from_millis(200);
        }
    });
    assert!(see(&desk, cx, lift) > 0.5);
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
}

#[gpui::test]
fn whoever_is_signed_in_to_codex_draws_at_once(cx: &mut TestAppContext) {
    use crate::codex::{tests::sign_in, Codex};
    let (folder, home) = (Folder::new(), Folder::new());
    let (mut ways, asked) = service(&folder);
    ways.safe
        .change(|w| *w = crate::wallet::Wallet::default())
        .unwrap();
    ways.safe = ways.safe.with(Codex::of(Some(home.0.clone()), || ()));
    let (desk, cx) = open(&ways, cx);
    assert!(!see(&desk, cx, |d| d.can_pay(Lane::Account)));
    // They sign in there, and come back.
    sign_in(&home.0, "codex-1", "acc");
    cx.deactivate_window();
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    assert!(see(&desk, cx, |d| d.can_pay(Lane::Account)));
    cx.simulate_input("猫");
    cx.simulate_keystrokes("enter");
    let (_, _, _, answer) = asked.recv_timeout(LONG).unwrap();
    assert!(see(&desk, cx, |d| d.sheet.is_none()));
    answer.send(Some(drawn(&png(8, 8, [3; 3])))).unwrap();
    until(&desk, cx, |d| d.queue.is_empty());

    // An own sign-in is chosen and left, and signing out leaves Codex's.
    ways.safe
        .change(|w| w.session = Some(crate::wallet::tests::session(1)))
        .unwrap();
    desk.update(cx, |d, cx| {
        d.open_sheet(cx);
        assert!(d.change_wallet(|w| w.own = true, cx) && !d.wallet.by_codex());
        d.take_away(Lane::Account, cx);
        d.take_away(Lane::Account, cx);
        assert!(d.wallet.session.is_none() && d.wallet.by_codex());
    });
    assert!(home.0.join("auth.json").is_file());
}

#[gpui::test]
fn where_there_is_a_page_the_card_is_for_who_cannot_pay_yet(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let (ways, asked) = service(&folder);
    ways.safe.change(|w| *w = Wallet::default()).unwrap();
    let (desk, cx) = open_with(&ways, true, cx);
    cx.simulate_input("猫");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    see(&desk, cx, |d| {
        assert!(d.sheet.is_some() && d.queue.is_empty());
        assert_eq!(d.lanes(), [Lane::Account, Lane::Key, Lane::Gemini]);
    });
    // They fill in another one than was to draw, on the page: it is seen before it costs something.
    ways.safe
        .change(|w| w.gemini_key = "AIza12345678".into())
        .unwrap();
    desk.update(cx, |d, cx| {
        d.wallet_changed(cx);
        assert!(d.sheet.is_some());
        d.can_pay_now(Lane::Gemini, cx);
        assert!(d.sheet.is_none() && d.queue.is_empty());
        assert_eq!(
            (picks(d, 1).0, d.usual().lane),
            (Lane::Gemini, Lane::Gemini)
        );
        // For another one there is still the card, without what is there.
        d.open_sheet_to(Lane::Key, cx);
        assert_eq!(d.lanes(), [Lane::Account, Lane::Key]);
    });
    cx.write_to_clipboard(ClipboardItem::new_string(
        "sk-0123456789012345678901234567890".into(),
    ));
    cx.run_until_parked();
    cx.simulate_keystrokes("ctrl-v");
    cx.run_until_parked();
    assert!(see(&desk, cx, |d| d.can_pay(Lane::Key) && d.sheet.is_none()));

    // What was to be drawn is, once the one it was to be drawn by can pay.
    desk.update(cx, |d, cx| {
        if let Some(draw) = d.board.graph.draw_mut(1) {
            draw.pay_with(Lane::Account);
        }
        d.draw(1, cx);
        assert!(d.sheet.is_some() && d.queue.is_empty());
    });
    let own = Some(crate::wallet::tests::session(1));
    ways.safe.change(|w| w.session = own).unwrap();
    desk.update(cx, |d, cx| {
        d.wallet_changed(cx);
        d.can_pay_now(Lane::Account, cx);
        assert!(d.sheet.is_none() && !d.queue.is_empty());
        d.open_sheet(cx);
        assert!(d.sheet.is_none(), "there is nothing it could be for");
    });
    let (_, _, _, answer) = asked.recv_timeout(LONG).unwrap();
    answer.send(Some(drawn(&png(8, 8, [3; 3])))).unwrap();
    until(&desk, cx, |d| d.queue.is_empty());
}

#[gpui::test]
fn that_the_sign_in_is_over_is_said_though_the_wallet_told_it_first(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let (told, tells) = channel();
    let told = Mutex::new(told);
    let mut ways = ways(&folder, |url, _, _| {
        let status = if url == crate::chatgpt::TOKEN {
            400
        } else {
            401
        };
        Ok(say(status, json!({})))
    });
    ways.safe = ways.safe.telling(move || {
        let _ = told.lock().unwrap().send(());
    });
    let (desk, cx) = begin(&ways, cx);
    desk.update(cx, |d, cx| d.draw(2, cx));
    tells.recv_timeout(LONG).unwrap();
    // As it comes from the program, before the picture is heard of.
    desk.update(cx, |d, cx| d.wallet_changed(cx));
    until(&desk, cx, |d| d.queue.is_empty());
    see(&desk, cx, |d| {
        assert!(!d.can_pay(Lane::Account) && d.said.contains("登录已失效"));
        assert!(matches!(d.then, Some(After::Account)));
    });
}

#[gpui::test]
fn what_waits_for_codex_goes_on_when_they_come_back(cx: &mut TestAppContext) {
    use crate::codex::{tests::sign_in, Codex};
    let (folder, home) = (Folder::new(), Folder::new());
    let (mut ways, asked) = service(&folder);
    ways.safe
        .change(|w| (w.session, w.gemini_key) = (None, "AIza12345678".into()))
        .unwrap();
    ways.safe = ways.safe.with(Codex::of(Some(home.0.clone()), || ()));
    // The other two can pay: the card is about the subscription alone.
    let (desk, cx) = open_with(&ways, true, cx);
    cx.simulate_input("猫");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(see(&desk, cx, |d| d.lanes()), [Lane::Account]);
    let back = |cx: Cx| {
        cx.deactivate_window();
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
    };
    back(cx);
    assert!(see(&desk, cx, |d| d.sheet.is_some()), "nothing came of it");
    sign_in(&home.0, "codex-1", "acc");
    back(cx);
    assert!(see(&desk, cx, |d| d.sheet.is_none() && !d.queue.is_empty()));
    let (_, _, _, answer) = asked.recv_timeout(LONG).unwrap();
    answer.send(Some(drawn(&png(8, 8, [3; 3])))).unwrap();
    until(&desk, cx, |d| d.queue.is_empty());
}

#[gpui::test]
fn all_of_it_is_in_english_too(cx: &mut TestAppContext) {
    lang::with(lang::Lang::En, || {
        let folder = Folder::new();
        let (ways, asked) = service(&folder);
        let (desk, cx) = begin(&ways, cx);
        let said = |desk: &Entity<Desk>, cx: Cx| {
            let said = see(desk, cx, |d| d.said.to_string());
            assert!(!lang::has_chinese(&said), "{said}");
            said
        };
        let hint = |desk: &Entity<Desk>, edits: Edits, cx: Cx| {
            let hint = see(desk, cx, |d| {
                d.edits = edits;
                d.hint()
            });
            assert!(!lang::has_chinese(hint), "{hint}");
        };
        for edits in [
            Edits::First,
            Edits::New,
            Edits::Several,
            Edits::Change(2),
            Edits::Own(1),
            Edits::Own(2),
            Edits::Own(3),
            Edits::Paint,
        ] {
            hint(&desk, edits, cx);
        }
        let fee = |lane: Lane, model: &str, count: u32| {
            let mut draw = Draw {
                count,
                ..Draw::default()
            };
            draw.take_model(lane, model);
            talk::fee(&draw)
        };
        assert_eq!(fee(Lane::Account, "", 1), "Plan · 1 image");
        let paid = fee(Lane::Gemini, crate::api::GEMINI_MODELS[0].0, 2);
        assert!(paid.starts_with("2 images · ~$"), "{paid}");

        // One that is refused, and the one that needed it.
        cx.simulate_keystrokes("ctrl-shift-enter");
        let (_, _, _, answer) = asked.recv_timeout(LONG).unwrap();
        answer.send(Some(say(500, json!({})))).unwrap();
        until(&desk, cx, |d| d.queue.is_empty());
        see(&desk, cx, |d| {
            let why = |id| d.failed.get(&(d.path.clone(), id)).unwrap().clone();
            assert_eq!(&*why(2), "OpenAI is having a problem. Try again later.");
            assert_eq!(
                &*why(3),
                "An image this one needs wasn’t created, so this one wasn’t either."
            );
        });

        // Stopped while one is on its way.
        cx.simulate_keystrokes("ctrl-shift-enter");
        let (_, _, _, answer) = asked.recv_timeout(LONG).unwrap();
        desk.update(cx, |d, cx| d.stop(None, cx));
        assert_eq!(
            said(&desk, cx),
            "Stopped 1 image. 1 image already sent will still be saved."
        );
        answer.send(Some(drawn(&png(30, 20, [9; 3])))).unwrap();
        until(&desk, cx, |d| d.queue.is_empty());

        // What opens over the canvas is drawn, and said anew once the language is another.
        for menu in [Menu::Add, Menu::More, Menu::Set, Menu::Model, Menu::Better] {
            desk.update(cx, |d, cx| {
                (d.picked, d.menu) = (vec![2], Some(menu));
                cx.notify();
            });
            cx.run_until_parked();
        }
        desk.update(cx, |d, cx| {
            d.open_shelf(true, false, cx);
            d.open_sheet(cx);
        });
        cx.run_until_parked();
        desk.update(cx, |d, _| {
            let all = d.book().list();
            d.menu = Some(Menu::Boards { all, sure: false });
        });
        let empty = crate::canvas::graph::Graph::default();
        assert_eq!(empty.title(), None);
        lang::with(lang::Lang::Zh, || {
            cx.update(|window, cx| desk.update(cx, |d, cx| d.say_again(window, cx)));
            cx.run_until_parked();
        });
    });
}

#[gpui::test]
fn what_was_said_before_the_language_changed_is_read_in_the_new_one(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let (ways, asked) = service(&folder);
    let (desk, cx) = begin(&ways, cx);
    cx.simulate_keystrokes("ctrl-shift-enter");
    let (_, _, _, answer) = asked.recv_timeout(LONG).unwrap();
    answer.send(None).unwrap();
    until(&desk, cx, |d| d.queue.is_empty());
    desk.update(cx, |d, cx| {
        d.pick_none();
        d.edits = Edits::New;
        cx.notify();
    });
    cx.simulate_input("猫");
    let bad = vec![
        (String::new(), None, Ok(b"GIF89a".to_vec())),
        ("a.png".to_string(), None, Err(crate::TOO_LARGE.into())),
    ];
    lang::with(lang::Lang::Zh, || {
        desk.update(cx, |d, cx| d.add_pictures(|| bad, None, None, cx));
        until(&desk, cx, |d| !d.said.is_empty());
        assert!(see(&desk, cx, |d| d.said.contains("粘贴的图片：只能用")));
    });
    lang::with(lang::Lang::En, || {
        cx.update(|window, cx| desk.update(cx, |d, cx| d.say_again(window, cx)));
        cx.run_until_parked();
        see(&desk, cx, |d| {
            let why = d.failed[&(d.path.clone(), 2)].to_string();
            assert!(!lang::has_chinese(&why), "{why}");
            assert!(why.contains("This image may still "), "{why}");
            assert_eq!(
                &*d.said,
                "Pasted image: Only PNG, JPG, and WebP images can be used"
            );
            assert_eq!(d.draft, "猫", "what is typed stays");
        });
    });
}
