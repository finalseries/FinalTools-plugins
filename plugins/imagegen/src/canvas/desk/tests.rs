//! A person at a window that is not on the screen, and a service that is a function.

use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Mutex;

use gpui::{Modifiers, MouseButton, TestAppContext, VisualTestContext};
use serde_json::{json, Value};

use super::*;
use crate::canvas::book::tests::png;
use crate::canvas::net::{Answer, Lost};
use crate::canvas::work::tests::{drawn, say, ways};
use crate::shared::tests::Folder;

type Cx<'a> = &'a mut VisualTestContext;
type Asked = (String, usize, Sender<Option<Answer>>);

/// Each request waits here until the test answers it.
fn service(folder: &Folder) -> (Ways, Receiver<Asked>) {
    let (tx, rx) = channel::<Asked>();
    let tx = Mutex::new(tx);
    let ways = ways(folder, move |_, _, body| {
        let body: Value = serde_json::from_slice(body).unwrap();
        let prompt = body["prompt"].as_str().unwrap().to_string();
        let pictures = body["images"].as_array().map_or(0, Vec::len);
        let (answer, answered) = channel();
        let tx = tx.lock().unwrap().clone();
        tx.send((prompt, pictures, answer)).unwrap();
        answered.recv().ok().flatten().ok_or(Lost::Silent)
    });
    (ways, rx)
}

fn open<'a>(ways: &Ways, folder: &Folder, cx: &'a mut TestAppContext) -> (Entity<Desk>, Cx<'a>) {
    cx.executor().allow_parking();
    let (ways, place) = (ways.clone(), app::place(&folder.0));
    let (desk, cx) =
        cx.add_window_view(|window, cx| Desk::new(ways, place, PathBuf::new(), window, cx));
    cx.simulate_resize(gpui::size(gpui::px(1400.), gpui::px(900.)));
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    (desk, cx)
}

fn see<T>(desk: &Entity<Desk>, cx: Cx, what: impl FnOnce(&mut Desk) -> T) -> T {
    desk.update(cx, |d, _| what(d))
}

/// Where a place on the canvas is in the window.
fn on(desk: &Entity<Desk>, at: (f32, f32), cx: Cx) -> Point<Pixels> {
    let (x, y) = see(desk, cx, |d| d.view.screen(at));
    gpui::point(gpui::px(x), gpui::px(y))
}

fn socket(desk: &Entity<Desk>, id: Id, which: Socket, cx: Cx) -> Point<Pixels> {
    let at = see(desk, cx, |d| {
        layout::socket(&d.board, d.board.graph.node(id).unwrap(), which).unwrap()
    });
    on(desk, at, cx)
}

fn drag(from: Point<Pixels>, to: Point<Pixels>, cx: Cx) {
    let none = Modifiers::default();
    cx.simulate_mouse_down(from, MouseButton::Left, none);
    let half = gpui::point((from.x + to.x) / 2., (from.y + to.y) / 2.);
    cx.simulate_mouse_move(half, MouseButton::Left, none);
    cx.simulate_mouse_move(to, MouseButton::Left, none);
    cx.simulate_mouse_up(to, MouseButton::Left, none);
    cx.run_until_parked();
}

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

const LONG: Duration = Duration::from_secs(10);

#[gpui::test]
fn boxes_are_moved_and_linked_and_it_all_goes_back(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let (ways, _asked) = service(&folder);
    let (desk, cx) = open(&ways, &folder, cx);
    // The example: words into a drawing, and that into another.
    assert_eq!(links(&desk, cx), [(1, 2), (2, 3)]);
    let first = see(&desk, cx, |d| d.board.graph.clone());

    let head = |d: &mut Desk, id| {
        let n = d.board.graph.node(id).unwrap();
        (n.x + 120., n.y + 15.)
    };
    let from = see(&desk, cx, |d| head(d, 1));
    let (from, to) = (
        on(&desk, from, cx),
        on(&desk, (from.0 - 30., from.1 + 60.), cx),
    );
    drag(from, to, cx);
    let moved = see(&desk, cx, |d| {
        (d.board.graph.node(1).unwrap().x, d.picked.clone())
    });
    assert_eq!(moved, (-30., vec![1]));

    // Words into the second drawing as well.
    let (from, to) = (
        socket(&desk, 1, Socket::Out, cx),
        socket(&desk, 3, Socket::Words, cx),
    );
    drag(from, to, cx);
    assert_eq!(links(&desk, cx), [(1, 2), (2, 3), (1, 3)]);
    // It cannot go round.
    let (from, to) = (
        socket(&desk, 3, Socket::Out, cx),
        socket(&desk, 2, Socket::Pictures, cx),
    );
    drag(from, to, cx);
    assert!(see(&desk, cx, |d| d.said.contains("绕成一圈")));
    // Its end is taken off.
    let (from, to) = (
        socket(&desk, 3, Socket::Words, cx),
        gpui::point(gpui::px(500.), gpui::px(700.)),
    );
    drag(from, to, cx);
    assert_eq!(links(&desk, cx), [(1, 2), (2, 3)]);
    // Let go on nothing, a wire makes the box it needs.
    let from = socket(&desk, 1, Socket::Out, cx);
    drag(from, to, cx);
    assert_eq!(links(&desk, cx), [(1, 2), (2, 3), (1, 4)]);
    assert!(see(&desk, cx, |d| d.board.graph.draw(4).is_some()));

    cx.simulate_keystrokes("escape ctrl-z ctrl-z ctrl-z ctrl-z");
    let mut nodes = see(&desk, cx, |d| d.board.graph.nodes.clone());
    // The one that was touched last lies on top.
    nodes.sort_by_key(|n| n.id);
    assert_eq!(nodes, first.nodes);
    assert_eq!(links(&desk, cx), [(1, 2), (2, 3)]);
    cx.simulate_keystrokes("ctrl-y ctrl-y ctrl-y ctrl-shift-z");
    assert_eq!(links(&desk, cx), [(1, 2), (2, 3), (1, 4)]);
}

#[gpui::test]
fn what_is_typed_is_one_step_and_is_there_next_time(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let (ways, _asked) = service(&folder);
    let (desk, cx) = open(&ways, &folder, cx);
    let inside = see(&desk, cx, |d| {
        let n = d.board.graph.node(1).unwrap();
        (n.x + 100., n.y + 100.)
    });
    let at = on(&desk, inside, cx);
    cx.simulate_click(at, Modifiers::default());
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("雪地里的狐狸f");
    let text = |d: &mut Desk| d.board.graph.text(1).unwrap().to_string();
    assert_eq!(see(&desk, cx, text), "雪地里的狐狸f");
    // Keys that do something to a box are only letters here.
    cx.simulate_keystrokes("backspace");
    assert_eq!(see(&desk, cx, text), "雪地里的狐狸");
    cx.simulate_keystrokes("escape ctrl-z");
    assert!(see(&desk, cx, text).contains("橘猫"));
    cx.simulate_keystrokes("ctrl-y delete");
    assert_eq!(see(&desk, cx, |d| d.board.graph.nodes.len()), 2);
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(see(&desk, cx, text), "雪地里的狐狸");
    cx.executor().advance_clock(SAVE * 2);
    cx.run_until_parked();
    let list = ways.book.list();
    assert_eq!((list.len(), list[0].title.as_str()), (1, "雪地里的狐狸"));
    let (again, cx) = open(&ways, &folder, cx);
    assert_eq!(see(&again, cx, text), "雪地里的狐狸");
}

#[gpui::test]
fn a_press_draws_what_goes_into_it_first(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let (ways, asked) = service(&folder);
    let (desk, cx) = open(&ways, &folder, cx);
    see(&desk, cx, |d| d.pick(3));
    cx.simulate_keystrokes("ctrl-enter");
    let (prompt, pictures, answer) = asked.recv_timeout(LONG).unwrap();
    assert!(prompt.contains("橘猫") && pictures == 0);
    assert!(asked.try_recv().is_err(), "the other one waits for it");
    answer
        .send(Some(drawn(&png(30, 20, [200, 10, 10]))))
        .unwrap();
    until(&desk, cx, |d| d.made(2).is_some());
    let (prompt, pictures, answer) = asked.recv_timeout(LONG).unwrap();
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
fn the_example_gets_its_picture_even_if_nothing_was_changed(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let (ways, asked) = service(&folder);
    let (desk, cx) = open(&ways, &folder, cx);
    see(&desk, cx, |d| d.pick(2));
    cx.simulate_keystrokes("ctrl-enter");
    let (_, _, answer) = asked.recv_timeout(LONG).unwrap();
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
    let (desk, cx) = open(&ways, &folder, cx);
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
    let (desk, cx) = open(&ways, &folder, cx);
    cx.simulate_keystrokes("ctrl-shift-enter");
    let (_, _, answer) = asked.recv_timeout(LONG).unwrap();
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
    cx.update(|window, cx| {
        desk.update(cx, |d, cx| {
            let id = d.board.graph.add(0., 900., Kind::Draw(d.usual()));
            assert_eq!(d.plan_all(), [2, 3], "that one is left out");
            d.draw(id, window, cx);
            assert!(d.said.contains("先写下") && d.queue.is_empty());
            d.handed.session = None;
        });
    });
    let mut handed = ways.shared.load().unwrap();
    handed.sign(None, true);
    let lock = ways.shared.lock(LONG).unwrap();
    ways.shared.write(&lock, &handed).unwrap();
    drop(lock);
    desk.update(cx, |d, cx| d.draw_all(cx));
    assert!(see(&desk, cx, |d| d.said.contains("还没登录")
        && d.queue.is_empty()));
    assert!(asked.try_recv().is_err());
}

#[gpui::test]
fn pictures_from_elsewhere_become_boxes(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let (ways, _asked) = service(&folder);
    let (desk, cx) = open(&ways, &folder, cx);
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
fn the_window_goes_with_the_plug_in(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let (ways, _asked) = service(&folder);
    let (desk, cx) = open(&ways, &folder, cx);
    desk.update(cx, |d, cx| d.changed(cx));
    std::fs::remove_dir_all(&folder.0).unwrap();
    cx.update(|window, cx| {
        desk.update(cx, |d, cx| {
            d.look(window, cx);
            assert!(d.may_close(cx));
        });
    });
    assert!(!folder.0.exists(), "nothing makes it again");
}
