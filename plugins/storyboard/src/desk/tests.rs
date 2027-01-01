//! A person at a window that is not on the screen.

use std::fs;

use gpui::{Entity, Image, ImageFormat, Modifiers, MouseButton, TestAppContext, VisualTestContext};
use serde_json::json;

use super::*;
use crate::board::{Depth, Layout, Light};
use crate::file::tests::{png, Folder};
use crate::ink::Layers;
use crate::pen::Touch;
use crate::sheet::{Entry, Sheet};

mod sound;

type Cx<'a> = &'a mut VisualTestContext;

fn open<'a>(folder: &Folder, cx: &'a mut TestAppContext) -> (Entity<Desk>, Cx<'a>) {
    let data = folder.0.join("data");
    fs::create_dir_all(&data).unwrap();
    let settings = data.join("settings.json");
    if !settings.exists() {
        let text = json!({ "folder": folder.0.join("boards") }).to_string();
        fs::write(settings, text).unwrap();
    }
    let store = Store::new(&data);
    let (desk, cx) = cx.add_window_view(|window, cx| Desk::new(store, window, cx));
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    (desk, cx)
}

/// Where something in the picture of a shot is in the window: parts of its size from its corner. Goes there first.
fn spot(desk: &Entity<Desk>, n: usize, (x, y): (f32, f32), cx: Cx) -> Point<Pixels> {
    desk.update(cx, |d, cx| {
        if d.slot.shot != n {
            d.go(
                Slot {
                    shot: n,
                    last: false,
                },
                cx,
            );
        }
    });
    cx.run_until_parked();
    desk.update(cx, |d, _| {
        let at = d.place(d.sheet());
        at.origin + point(at.size.width * x, at.size.height * y)
    })
}

fn draw(desk: &Entity<Desk>, n: usize, line: &[(f32, f32)], how: Modifiers, cx: Cx) {
    let line: Vec<_> = line.iter().map(|p| spot(desk, n, *p, cx)).collect();
    cx.simulate_mouse_down(line[0], MouseButton::Left, how);
    for at in &line[1..] {
        cx.simulate_mouse_move(*at, MouseButton::Left, how);
    }
    cx.simulate_mouse_up(line[line.len() - 1], MouseButton::Left, how);
    cx.run_until_parked();
}

const WAVE: [(f32, f32); 5] = [(0.1, 0.2), (0.3, 0.6), (0.5, 0.3), (0.7, 0.8), (0.9, 0.4)];
const NONE: Modifiers = Modifiers {
    control: false,
    alt: false,
    shift: false,
    platform: false,
    function: false,
};

fn marks(desk: &Entity<Desk>, shot: usize, cx: Cx) -> Vec<Arc<Mark>> {
    desk.update(cx, |d, _| d.board.shot(shot).first.marks.clone())
}

/// What is on the screen of a picture is what it would be if it were made anew.
fn assert_shown(desk: &Entity<Desk>, slot: Slot, cx: Cx) {
    desk.update(cx, |d, _| {
        let (layers, tiles) = d.cells[&slot].shown().expect("a picture that is made");
        let whole = Layers::of(d.board.picture(slot), layers.size());
        for (layer, name) in [(Layer::Draft, "draft"), (Layer::Ink, "ink")] {
            assert!(layers.layer(layer) == whole.layer(layer), "{name}");
        }
        for (at, image) in tiles {
            let new = whole.tile(*at, d.show.draft, d.show.ink);
            let bytes = |i: &Option<Arc<gpui::RenderImage>>| {
                i.as_ref().map(|i| i.as_bytes(0).unwrap().to_vec())
            };
            assert!(bytes(image) == bytes(&new), "{at:?}");
        }
    });
}

#[gpui::test]
fn what_is_drawn_is_there_and_goes_step_by_step(cx: &mut TestAppContext) {
    let folder = Folder::new("draw");
    let (desk, cx) = open(&folder, cx);
    draw(&desk, 1, &WAVE, NONE, cx);
    let slot = |shot| Slot { shot, last: false };
    assert_shown(&desk, slot(1), cx);
    let first = marks(&desk, 1, cx);
    let Mark::Stroke(stroke) = &*first[0] else {
        panic!("another mark");
    };
    assert_eq!(
        (stroke.layer, stroke.erase, stroke.dots.len()),
        (Layer::Ink, false, 5)
    );
    let (from, to) = (stroke.dots[0], stroke.dots[4]);
    assert!(
        (from.x - 100.).abs() < 3. && (to.x - 900.).abs() < 3.,
        "{from:?} {to:?}"
    );
    assert!((from.y + 0.3 * 562.5).abs() < 3., "{from:?}");

    cx.simulate_keystrokes("1");
    draw(&desk, 1, &WAVE, NONE, cx);
    cx.simulate_keystrokes("2 e");
    draw(&desk, 1, &[(0.2, 0.5), (0.8, 0.5)], NONE, cx);
    assert_shown(&desk, slot(1), cx);
    let all = marks(&desk, 1, cx);
    let kinds = all.iter().map(|m| match &**m {
        Mark::Stroke(s) => (s.layer, s.erase),
        _ => panic!("another mark"),
    });
    let kinds: Vec<_> = kinds.collect();
    let want = [
        (Layer::Ink, false),
        (Layer::Draft, false),
        (Layer::Ink, true),
    ];
    assert_eq!(kinds, want);

    cx.simulate_keystrokes("ctrl-z ctrl-z");
    cx.run_until_parked();
    assert_eq!(marks(&desk, 1, cx), all[..1]);
    assert_shown(&desk, slot(1), cx);
    cx.simulate_keystrokes("ctrl-y ctrl-shift-z ctrl-y");
    cx.run_until_parked();
    assert_eq!(marks(&desk, 1, cx), all);
    assert_shown(&desk, slot(1), cx);
}

#[gpui::test]
fn the_other_tools_draw_theirs_and_slips_leave_nothing(cx: &mut TestAppContext) {
    let folder = Folder::new("tools");
    let (desk, cx) = open(&folder, cx);
    for (key, y) in [("a", 0.2), ("s", 0.5), ("r", 0.7)] {
        cx.simulate_keystrokes(key);
        draw(&desk, 0, &[(0.2, y), (0.6, y + 0.1)], NONE, cx);
        draw(&desk, 0, &[(0.8, y), (0.801, y)], NONE, cx);
    }
    let all = marks(&desk, 0, cx);
    assert!(matches!(
        &*all.iter().map(|m| &**m).collect::<Vec<_>>(),
        [Mark::Camera(..), Mark::Subject(_), Mark::Frame(..)]
    ));
    assert_eq!(desk.update(cx, |d, _| d.changes), 3);
    // A picture has marks, and its layers are the new picture's, too.
    let slot = Slot::default();
    assert_shown(&desk, slot, cx);
}

#[gpui::test]
fn with_alt_a_line_is_straight(cx: &mut TestAppContext) {
    let folder = Folder::new("straight");
    let (desk, cx) = open(&folder, cx);
    draw(&desk, 0, &WAVE, Modifiers::alt(), cx);
    let all = marks(&desk, 0, cx);
    let Mark::Stroke(stroke) = &*all[0] else {
        panic!("another mark");
    };
    assert_eq!(stroke.dots.len(), 2);
    assert_shown(&desk, Slot::default(), cx);
}

#[gpui::test]
fn the_pen_has_its_pressure_and_its_other_end_erases(cx: &mut TestAppContext) {
    let folder = Folder::new("pen");
    let (desk, cx) = open(&folder, cx);
    let line: Vec<_> = WAVE.iter().map(|p| spot(&desk, 0, *p, cx)).collect();
    // On the row of shots, which is no paper.
    let outside = desk.update(cx, |d, _| d.bounds.bottom_right() - point(px(300.), px(5.)));
    for eraser in [false, true] {
        cx.update(|window, cx| {
            let scale = window.scale_factor();
            let touch = |at: Point<Pixels>, p| Touch {
                x: f32::from(at.x) * scale,
                y: f32::from(at.y) * scale,
                p,
                eraser,
            };
            desk.update(cx, |d, cx| {
                assert!(!d.pen(&[Pen::Down(touch(outside, 0.5))], window, cx));
                assert!(d.pen(&[Pen::Down(touch(line[0], 0.1))], window, cx));
                // Not all of it is erased.
                let rest = line[1..if eraser { 2 } else { 5 }].iter();
                let rest = rest.zip([0.3, 0.6, 0.9, 0.2]);
                let rest: Vec<_> = rest.map(|(at, p)| Pen::Move(touch(*at, p))).collect();
                d.pen(&rest, window, cx);
                d.pen(&[Pen::Up(None)], window, cx);
                assert!(d.live.is_none());
            });
        });
        cx.run_until_parked();
        assert_shown(&desk, Slot::default(), cx);
    }
    let all = marks(&desk, 0, cx);
    let (Mark::Stroke(ink), Mark::Stroke(erased)) = (&*all[0], &*all[1]) else {
        panic!("other marks");
    };
    let pressures: Vec<_> = ink.dots.iter().map(|d| d.p).collect();
    for (p, want) in pressures.iter().zip([0.1, 0.3, 0.6, 0.9, 0.2]) {
        assert!((p - want).abs() < 0.01, "{pressures:?}");
    }
    assert!(!ink.erase && erased.erase);
}

/// What the window hears of the pen, and where the card that says it has no pressure lies then.
fn hear(desk: &Entity<Desk>, news: News, cx: Cx) -> Option<Bounds<Pixels>> {
    cx.update(|window, cx| desk.update(cx, |d, cx| d.pen(&[Pen::Is(news)], window, cx)));
    cx.run_until_parked();
    warning(desk, cx)
}

fn warning(desk: &Entity<Desk>, cx: Cx) -> Option<Bounds<Pixels>> {
    desk.update(cx, |d, _| {
        let solid = d.solid.borrow();
        // Within its line, which is a pixel wide.
        let near = |a: Pixels, b: f32| (f32::from(a) - b).abs() < 3.;
        let card = |b: &&Bounds<Pixels>| near(b.size.width, 470.) && near(b.origin.y, 60.);
        solid.iter().find(card).copied()
    })
}

#[gpui::test]
fn a_pen_without_pressure_is_said_until_it_has_some(cx: &mut TestAppContext) {
    let folder = Folder::new("mute");
    let (desk, cx) = open(&folder, cx);
    // A mouse alone says nothing, and neither does a pen that is one from the start.
    draw(&desk, 0, &WAVE, NONE, cx);
    assert_eq!(warning(&desk, cx), None);
    assert_eq!(hear(&desk, News::Ink, cx), None);
    assert!(desk.update(cx, |d, _| d.said.is_empty()));

    // It waits until the hand rests.
    draw(&desk, 0, &WAVE, NONE, cx);
    assert_eq!(hear(&desk, News::Mute(Maker::Wacom), cx), None);
    cx.executor().advance_clock(CALM * 2);
    cx.run_until_parked();
    assert!(warning(&desk, cx).is_some());

    for maker in [Maker::Wacom, Maker::Huion, Maker::XpPen, Maker::Other] {
        let card = hear(&desk, News::Mute(maker), cx).expect("a card");
        // Nothing is drawn below it.
        let before = marks(&desk, 0, cx).len();
        click(card.center(), cx);
        assert_eq!(marks(&desk, 0, cx).len(), before);
    }
    // The setting was turned on: it goes by itself and says so, once.
    assert_eq!(hear(&desk, News::Ink, cx), None);
    let said = desk.update(cx, |d, _| std::mem::take(&mut d.said));
    assert!(said.contains("收到笔的压力"), "{said}");
    hear(&desk, News::Ink, cx);
    assert!(desk.update(cx, |d, _| d.said.is_empty() && !d.store.knows));
}

/// The program was too slow, and Windows tells only where the stroke began and where it ended.
#[gpui::test]
fn a_stroke_of_which_the_middle_is_lost_goes_to_its_end(cx: &mut TestAppContext) {
    let folder = Folder::new("lost");
    let (desk, cx) = open(&folder, cx);
    let from = spot(&desk, 0, (0.3, 0.4), cx);
    // The last is no more than the pen moves while it is lifted.
    for far in [200., 3.] {
        cx.update(|window, cx| {
            let scale = window.scale_factor();
            let touch = |x: f32, p| Touch {
                x: (f32::from(from.x) + x) * scale,
                y: f32::from(from.y) * scale,
                p,
                eraser: false,
            };
            desk.update(cx, |d, cx| {
                d.pen(&[Pen::Down(touch(0., 0.4))], window, cx);
                d.pen(&[Pen::Up(Some(touch(far, 0.)))], window, cx);
            });
        });
        cx.run_until_parked();
        assert_shown(&desk, Slot::default(), cx);
    }
    let all = marks(&desk, 0, cx);
    let k = desk.update(cx, |d, _| d.view.k);
    let long = all.iter().map(|mark| {
        let Mark::Stroke(stroke) = &**mark else {
            panic!("another mark");
        };
        let (first, last) = (stroke.dots[0], stroke.dots[stroke.dots.len() - 1]);
        // It is not pressed when it is lifted, and the line does not end in nothing for that.
        assert!((last.p - 0.4).abs() < 0.01, "{:?}", stroke.dots);
        (last.x - first.x) * k
    });
    let long: Vec<_> = long.collect();
    assert!((long[0] - 200.).abs() < 1. && long[1] == 0., "{long:?}");
}

#[gpui::test]
fn the_card_about_the_pen_goes_for_now_or_for_good(cx: &mut TestAppContext) {
    let folder = Folder::new("later");
    let (desk, cx) = open(&folder, cx);
    for (from_right, for_good) in [(45., false), (120., true)] {
        let card = hear(&desk, News::Mute(Maker::Wacom), cx).expect("a card");
        click(card.bottom_right() - point(px(from_right), px(30.)), cx);
        assert_eq!(warning(&desk, cx), None);
        assert_eq!(desk.update(cx, |d, _| d.store.knows), for_good);
        assert_eq!(Store::new(&folder.0.join("data")).knows, for_good);
        // It is told all the same when the pressure comes.
        hear(&desk, News::Ink, cx);
        assert!(!desk
            .update(cx, |d, _| std::mem::take(&mut d.said))
            .is_empty());
    }
}

#[gpui::test]
fn the_mouse_that_moves_along_with_a_pen_does_not_lift_it(cx: &mut TestAppContext) {
    let folder = Folder::new("along");
    let (desk, cx) = open(&folder, cx);
    let line: Vec<_> = WAVE.iter().map(|p| spot(&desk, 0, *p, cx)).collect();
    for (n, at) in line.iter().enumerate() {
        cx.update(|window, cx| {
            let scale = window.scale_factor();
            let touch = Touch {
                x: f32::from(at.x) * scale,
                y: f32::from(at.y) * scale,
                p: 0.7,
                eraser: false,
            };
            let what = if n == 0 {
                Pen::Down(touch)
            } else {
                Pen::Move(touch)
            };
            desk.update(cx, |d, cx| d.pen(&[what], window, cx));
        });
        cx.simulate_mouse_move(*at, None, NONE);
        cx.simulate_mouse_up(*at, MouseButton::Left, NONE);
    }
    assert!(marks(&desk, 0, cx).is_empty(), "it still touches");
    cx.update(|window, cx| desk.update(cx, |d, cx| d.pen(&[Pen::Up(None)], window, cx)));
    let all = marks(&desk, 0, cx);
    let Mark::Stroke(stroke) = &*all[0] else {
        panic!("another mark");
    };
    assert_eq!((all.len(), stroke.dots.len()), (1, WAVE.len()));
}

#[gpui::test]
fn a_board_is_saved_by_itself_and_open_the_next_time(cx: &mut TestAppContext) {
    let folder = Folder::new("save");
    let (desk, cx) = open(&folder, cx);
    let boards = folder.0.join("boards");
    cx.executor().advance_clock(SAVE * 3);
    cx.run_until_parked();
    assert!(
        !boards.exists(),
        "nothing is made before something is drawn"
    );
    draw(&desk, 0, &WAVE, NONE, cx);
    cx.executor().advance_clock(SAVE);
    cx.run_until_parked();
    let files = file::list(&boards);
    assert_eq!(files.len(), 1);
    assert_eq!(file::open(&files[0]).unwrap().used(), 1);
    draw(&desk, 2, &WAVE, NONE, cx);
    assert!(desk.update(cx, |d, cx| d.keep_now(cx)));
    assert_eq!(file::list(&boards), files);

    let mut other = cx.cx.clone();
    let (again, cx) = open(&folder, &mut other);
    again.update(cx, |d, _| {
        assert_eq!(d.path, files[0]);
        assert_eq!(d.board.used(), 3);
        assert_eq!((d.changes, d.saved), (0, 0));
    });
}

#[gpui::test]
fn a_board_that_cannot_be_read_is_left_alone(cx: &mut TestAppContext) {
    let folder = Folder::new("broken");
    let boards = folder.0.join("boards");
    let data = folder.0.join("data");
    fs::create_dir_all(&boards).unwrap();
    fs::create_dir_all(&data).unwrap();
    let broken = boards.join("旧的.ftboard");
    fs::write(&broken, "not a board").unwrap();
    let text = json!({ "folder": boards, "last": broken }).to_string();
    fs::write(data.join("settings.json"), text).unwrap();
    let (desk, cx) = open(&folder, cx);
    desk.update(cx, |d, _| assert!(d.said.contains("旧的")));
    draw(&desk, 0, &WAVE, NONE, cx);
    assert!(desk.update(cx, |d, cx| d.keep_now(cx)));
    assert_eq!(fs::read(&broken).unwrap(), b"not a board");
    assert_eq!(file::list(&boards).len(), 2);
}

#[gpui::test]
fn a_window_that_could_not_save_asks_once(cx: &mut TestAppContext) {
    let folder = Folder::new("full");
    let (desk, cx) = open(&folder, cx);
    // A file where the folder should be.
    fs::write(folder.0.join("boards"), "").unwrap();
    draw(&desk, 0, &WAVE, NONE, cx);
    desk.update(cx, |d, cx| {
        assert!(!d.goes(cx) && d.alarm);
        assert!(d.goes(cx));
        d.begin_new(cx);
        assert_eq!(d.board.used(), 1, "the drawing stays on the desk");
    });
    fs::remove_file(folder.0.join("boards")).unwrap();
    cx.executor().advance_clock(AGAIN + SAVE);
    cx.run_until_parked();
    desk.update(cx, |d, _| assert!(!d.alarm && d.saved == d.changes));
    assert_eq!(file::list(&folder.0.join("boards")).len(), 1);
}

fn image(cx: Cx) -> image::RgbImage {
    cx.run_until_parked();
    let item = cx.read_from_clipboard().expect("a copy");
    let Some(ClipboardEntry::Image(image)) = item.entries().first() else {
        panic!("no picture");
    };
    image::load_from_memory(&image.bytes).unwrap().into_rgb8()
}

#[gpui::test]
fn copies_are_pictures_of_the_shot_and_of_the_page(cx: &mut TestAppContext) {
    let folder = Folder::new("copy");
    let (desk, cx) = open(&folder, cx);
    draw(&desk, 0, &WAVE, NONE, cx);
    cx.simulate_keystrokes("ctrl-c");
    let one = image(cx);
    assert_eq!(one.dimensions(), (1920, 1080));
    // The lines that help are only for the hand.
    desk.update(cx, |d, _| (d.store.thirds, d.store.safe) = (true, true));
    cx.simulate_keystrokes("ctrl-c");
    assert!(image(cx) == one);
    cx.simulate_keystrokes("ctrl-e ctrl-c");
    let sheet = Sheet::new(&Board::default(), 0, true);
    let page = ((sheet.w * 2.).round() as u32, (sheet.h * 2.).round() as u32);
    assert_eq!(image(cx).dimensions(), page);
}

#[gpui::test]
fn a_picture_is_put_under_the_drawing(cx: &mut TestAppContext) {
    let folder = Folder::new("reference");
    let (desk, cx) = told(&folder, cx);
    cx.simulate_keystrokes("tab");
    let image = Image::from_bytes(ImageFormat::Png, png(64, 48));
    cx.write_to_clipboard(gpui::ClipboardItem::new_image(&image));
    cx.simulate_keystrokes("ctrl-v");
    cx.run_until_parked();
    desk.update(cx, |d, cx| {
        let at = d.board.shot(1).first.reference.clone().unwrap();
        assert_eq!((at.width, at.height), (64, 48));
        d.edit(d.slot, cx, |p| p.opacity = 25);
        d.step(true, cx);
        assert_eq!(d.board.shot(1).first.opacity, 50);
        d.step(true, cx);
        assert!(d.board.shot(1).first.blank());
        d.show_all(true, cx);
    });
    cx.run_until_parked();
    // On the wall it goes to the shot it is let go on.
    let file = folder.0.join("a.png");
    fs::write(&file, png(20, 20)).unwrap();
    let at = on_wall(&desk, 3, cx).center();
    let paths = ExternalPaths([file].into_iter().collect());
    desk.update(cx, |d, cx| d.dropped(&paths, at, cx));
    cx.run_until_parked();
    desk.update(cx, |d, _| {
        assert!(d.board.shot(3).first.reference.is_some());
        assert_eq!(d.slot.shot, 3);
    });
}

/// Where a shot is on the wall.
fn on_wall(desk: &Entity<Desk>, n: usize, cx: Cx) -> Bounds<Pixels> {
    desk.update(cx, |d, _| {
        assert!(d.wall);
        let other = d.others().into_iter().find(|o| o.0 == n);
        other.map_or_else(|| d.place(d.sheet()), |o| o.1)
    })
}

#[gpui::test]
fn the_wall_keeps_the_new_shot_out_of_reordering_until_it_is_used(cx: &mut TestAppContext) {
    let folder = Folder::new("wall-new");
    let (desk, cx) = open(&folder, cx);
    desk.update(cx, |d, _| {
        d.wall = true;
        d.view = d.home();
        let next = d.others()[0].1;
        assert_eq!(d.shot_at(next.center()), Some(1));
        assert_eq!(d.nearest_on_wall(next.center()), Some(0));
        assert_eq!(d.name_at(next.bottom_left() + point(px(5.), px(4.))), None);

        d.board.shot_mut(1).act = "b".into();
        d.sounds.mixes = true;
        d.view = d.home();
        let others = d.others();
        assert_eq!(others.iter().map(|a| a.0).collect::<Vec<_>>(), [1, 2]);
        let second = others[0].1;
        assert_eq!(d.nearest_on_wall(second.center()), Some(1));
        let name = second.bottom_left() + point(px(5.), px(4.));
        assert_eq!(d.name_at(name), Some(1));
        assert_eq!(d.shot_at(others[1].1.center()), Some(2));
    });
}

#[gpui::test]
fn keys_go_from_shot_to_shot_and_to_all_of_them(cx: &mut TestAppContext) {
    let folder = Folder::new("keys");
    let (desk, cx) = open(&folder, cx);
    let where_ = |cx: Cx| desk.update(cx, |d, _| (d.slot.shot, d.wall));
    // The next one is there once this one is used.
    cx.simulate_keystrokes("tab");
    assert_eq!(where_(cx), (0, false));
    assert!(desk.update(cx, |d, _| d.said.contains("空的")));
    draw(&desk, 0, &WAVE, NONE, cx);
    cx.simulate_keystrokes("tab tab");
    assert_eq!(where_(cx), (1, false));
    cx.simulate_keystrokes("shift-tab left right pageup 0");
    assert_eq!(where_(cx), (0, true));
    let far = desk.update(cx, |d, _| d.view.k);
    cx.simulate_keystrokes("escape");
    assert_eq!(where_(cx), (0, false));
    assert!(desk.update(cx, |d, _| d.view.k) > far * 1.5);
    draw(&desk, 4, &WAVE, NONE, cx);
    cx.simulate_keystrokes("home");
    assert_eq!(where_(cx), (0, false));
    cx.simulate_keystrokes("end");
    assert_eq!(where_(cx), (4, false));
    // What a step takes back is seen.
    cx.simulate_keystrokes("home ctrl-z");
    assert_eq!(where_(cx), (4, false));
}

#[gpui::test]
fn the_wall_shows_all_and_takes_the_shot_that_is_meant(cx: &mut TestAppContext) {
    let folder = Folder::new("wall");
    let (desk, cx) = told(&folder, cx);
    let middle = desk.update(cx, |d, _| d.bounds.center());
    // Farther than the whole picture are all of them.
    desk.update(cx, |d, cx| d.zoom(middle, 0.9, cx));
    cx.run_until_parked();
    assert!(desk.update(cx, |d, _| d.wall));
    // The first line on another one is drawn there.
    let at = on_wall(&desk, 2, cx);
    let line = [at.center(), at.center() + point(px(40.), px(9.))];
    cx.simulate_mouse_down(line[0], MouseButton::Left, NONE);
    cx.simulate_mouse_move(line[1], MouseButton::Left, NONE);
    cx.simulate_mouse_up(line[1], MouseButton::Left, NONE);
    cx.run_until_parked();
    assert_eq!(marks(&desk, 2, cx).len(), 1);
    assert_eq!(desk.update(cx, |d, _| (d.slot.shot, d.wall)), (2, true));
    // It has not moved by that.
    let now = on_wall(&desk, 2, cx);
    assert!(f32::from((now.origin.x - at.origin.x).abs()) < 0.1);
    // By its name it is put elsewhere, and is there before it is let go.
    let name = |n: usize, cx: Cx| on_wall(&desk, n, cx).bottom_left() + point(px(20.), px(16.));
    let (from, to) = (name(2, cx), on_wall(&desk, 0, cx).center());
    cx.simulate_mouse_down(from, MouseButton::Left, NONE);
    cx.simulate_mouse_move(from + (to - from) * 0.5, MouseButton::Left, NONE);
    cx.simulate_mouse_move(to, MouseButton::Left, NONE);
    assert_eq!(acts(&desk, cx), ["c", "a", "b", "d"]);
    cx.simulate_mouse_up(to, MouseButton::Left, NONE);
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(acts(&desk, cx), ["a", "b", "c", "d"]);
    // A tap goes into it, and one after the last makes another.
    let at = on_wall(&desk, 3, cx).center();
    click(at, cx);
    assert_eq!(desk.update(cx, |d, _| (d.slot.shot, d.wall)), (3, false));
    assert!(marks(&desk, 3, cx).is_empty());
    cx.simulate_keystrokes("0");
    let at = on_wall(&desk, 4, cx).center();
    click(at, cx);
    assert_eq!(desk.update(cx, |d, _| (d.slot.shot, d.count())), (4, 5));
    // A pad moves a little at a time, and that is enough to come nearer.
    desk.update(cx, |d, cx| {
        d.go(Slot::default(), cx);
        let was = d.view.k;
        d.zoom(middle, 1.02, cx);
        d.zoom(middle, 1.02, cx);
        assert!((d.view.k / was - 1.0404).abs() < 0.001);
    });
    // Near to one on the wall is that one.
    desk.update(cx, |d, cx| d.show_all(true, cx));
    let at = on_wall(&desk, 1, cx).center();
    desk.update(cx, |d, cx| d.zoom(at, 9., cx));
    assert_eq!(desk.update(cx, |d, _| (d.slot.shot, d.wall)), (1, false));
}

#[gpui::test]
fn what_is_beside_the_picture_is_kept(cx: &mut TestAppContext) {
    let folder = Folder::new("beside");
    let (desk, cx) = told(&folder, cx);
    desk.update(cx, |d, cx| {
        assert_eq!((d.skin(), d.others().len()), (Skin::One, 0));
        d.go_by(1, cx);
        d.set_beside(Beside::Near, cx);
        assert_eq!(d.skin(), Skin::Near);
    });
    cx.run_until_parked();
    // A press on the next one goes there, and draws nothing.
    let next = desk.update(cx, |d, _| d.others().into_iter().find(|o| o.0 == 2));
    let at = next.unwrap().1.origin + point(px(20.), px(80.));
    click(at, cx);
    assert_eq!(desk.update(cx, |d, _| (d.slot.shot, d.changes)), (2, 1));
    // A picture that is let go on one beside goes there, and that one is in the middle then.
    cx.run_until_parked();
    let next = desk.update(cx, |d, _| d.others().into_iter().find(|o| o.0 == 1));
    let at = next.unwrap().1.origin + point(px(60.), px(80.));
    let file = folder.0.join("a.png");
    fs::write(&file, png(20, 20)).unwrap();
    let paths = ExternalPaths([file].into_iter().collect());
    desk.update(cx, |d, cx| d.dropped(&paths, at, cx));
    cx.run_until_parked();
    desk.update(cx, |d, cx| {
        assert!(d.board.shot(1).first.reference.is_some());
        assert_eq!((d.slot.shot, d.fits), (1, true));
        d.go_by(1, cx);
    });
    desk.update(cx, |d, cx| d.set_beside(Beside::List, cx));
    assert!(Store::new(&folder.0.join("data")).beside == Beside::List);
    types(&desk, What::Act, cx);
    cx.simulate_input("!");
    assert_eq!(acts(&desk, cx)[2], "c!");
    // It is typed in the list itself.
    assert!(desk.update(cx, |d, _| d.card.is_none()));
    draw(&desk, 2, &WAVE, NONE, cx);
    assert_eq!(marks(&desk, 2, cx).len(), 1);
}

/// Something that opens a card.
fn opener(desk: &Entity<Desk>, name: &'static str, cx: Cx) -> Point<Pixels> {
    cx.run_until_parked();
    desk.update(cx, |d, _| d.spots.borrow()[name].center())
}

#[gpui::test]
fn one_card_is_open_at_a_time_and_a_press_elsewhere_closes_it(cx: &mut TestAppContext) {
    let folder = Folder::new("cards");
    let (desk, cx) = told(&folder, cx);
    let card = |cx: Cx| desk.update(cx, |d, _| d.card);
    let places = [
        ("size", Card::Size),
        ("way", Card::Way),
        ("words", Card::Words),
        ("eye", Card::Eye),
        ("boards", Card::Boards),
        ("ratios", Card::Ratios),
    ];
    for (name, opens) in places {
        let at = opener(&desk, name, cx);
        click(at, cx);
        assert_eq!(card(cx), Some(opens), "{name}");
    }
    for (name, opens) in places {
        let at = opener(&desk, name, cx);
        click(at, cx);
        assert_eq!(card(cx), Some(opens), "{name}");
        click(at, cx);
        assert_eq!(card(cx), None, "{name}: the same button closes it");
    }
    let at = opener(&desk, "way", cx);
    click(at, cx);
    // On the picture it closes, and the line is drawn.
    draw(&desk, 0, &WAVE, NONE, cx);
    assert_eq!((card(cx), marks(&desk, 0, cx).len()), (None, 1));
    let at = opener(&desk, "way", cx);
    click(at, cx);
    cx.simulate_keystrokes("escape");
    assert_eq!(card(cx), None);
}

#[gpui::test]
fn the_seconds_are_dragged_or_typed(cx: &mut TestAppContext) {
    let folder = Folder::new("seconds");
    let (desk, cx) = told(&folder, cx);
    let time = |cx: Cx| desk.update(cx, |d, _| d.board.shot(0).time);
    let from = opener(&desk, "time", cx);
    let to = from + point(px(60.), px(0.));
    let pull = |to: Point<Pixels>, ends: &str, cx: Cx| {
        cx.simulate_mouse_down(from, MouseButton::Left, NONE);
        cx.simulate_mouse_move(from + (to - from) * 0.5, MouseButton::Left, NONE);
        cx.simulate_mouse_move(to, MouseButton::Left, NONE);
        cx.simulate_keystrokes(ends);
        cx.simulate_mouse_up(to, MouseButton::Left, NONE);
        cx.run_until_parked();
    };
    // Nobody has said how long it is: it begins at 2 seconds.
    pull(to, "", cx);
    assert_eq!(time(cx), 45);
    pull(to, "escape", cx);
    assert_eq!(time(cx), 45);
    pull(from - point(px(400.), px(0.)), "", cx);
    assert_eq!(time(cx), 5);
    cx.simulate_keystrokes("ctrl-z ctrl-z");
    assert_eq!(time(cx), 0);
    assert!(desk.update(cx, |d, _| !d.history.can().0));
    // A tap is for typing, and another one closes it.
    click(from, cx);
    assert_eq!(desk.update(cx, |d, _| d.card), Some(Card::Time));
    cx.simulate_input("2.5");
    assert_eq!(time(cx), 25);
    click(from, cx);
    assert_eq!(desk.update(cx, |d, _| d.card), None);
    cx.simulate_keystrokes("e");
    assert_eq!(desk.update(cx, |d, _| d.tool), Tool::Eraser);
}

#[gpui::test]
fn other_pages_show_the_same_shots(cx: &mut TestAppContext) {
    let folder = Folder::new("layouts");
    let (desk, cx) = open(&folder, cx);
    draw(&desk, 7, &WAVE, NONE, cx);
    cx.simulate_keystrokes("ctrl-e");
    let page = |cx: Cx| desk.update(cx, |d, _| d.give.as_ref().map(|g| (g.ai, g.page)));
    // The one with the shot that is worked on.
    assert_eq!(page(cx), Some((false, 1)));
    for (layout, last) in [
        (Layout::Grid, 1),
        (Layout::Thumbs, 0),
        (Layout::Pairs, 3),
        (Layout::Japanese, 1),
    ] {
        desk.update(cx, |d, cx| d.set_layout(layout, cx));
        cx.run_until_parked();
        assert_eq!(page(cx), Some((false, 0)));
        cx.simulate_keystrokes("pagedown pagedown pagedown pagedown pagedown");
        cx.run_until_parked();
        assert_eq!(page(cx), Some((false, last)), "{layout:?}");
    }
    // The keys of the pens do nothing here, and Escape goes back to the shot.
    cx.simulate_keystrokes("e left escape");
    assert_eq!(page(cx), None);
    desk.update(cx, |d, cx| {
        assert_eq!((d.tool, d.slot.shot), (Tool::Pen, 7));
        d.set_ratio(1, cx);
    });
    cx.run_until_parked();
    assert_shown(
        &desk,
        Slot {
            shot: 7,
            last: false,
        },
        cx,
    );
}

#[gpui::test]
fn the_picture_is_held_with_the_space_bar_and_grows_at_the_mouse(cx: &mut TestAppContext) {
    let folder = Folder::new("view");
    let (desk, cx) = open(&folder, cx);
    let view = |cx: Cx| desk.update(cx, |d, _| d.view);
    let before = view(cx);
    let at = spot(&desk, 0, (0.5, 0.5), cx);
    cx.update(|window, cx| {
        desk.update(cx, |d, cx| {
            let on = d.on_sheet(at);
            d.zoom(at, 1.5, cx);
            let now = d.on_sheet(at);
            assert!((on.0 - now.0).abs() < 0.1 && (on.1 - now.1).abs() < 0.1);
            d.space = Some(Instant::now());
            window.refresh();
        });
    });
    cx.run_until_parked();
    let zoomed = view(cx);
    assert!((zoomed.k / before.k - 1.5).abs() < 0.001);
    cx.simulate_mouse_down(at, MouseButton::Left, NONE);
    cx.simulate_mouse_move(at + point(px(30.), px(-9.)), MouseButton::Left, NONE);
    cx.simulate_mouse_up(at, MouseButton::Left, NONE);
    let held = view(cx);
    assert_eq!((held.x - zoomed.x, held.y - zoomed.y), (30., -9.));
    assert!(marks(&desk, 0, cx).is_empty());
    // It was held, so letting go of the space bar plays nothing.
    let space = |down: bool, cx: Cx| {
        let keystroke = gpui::Keystroke::parse("space").unwrap();
        if down {
            cx.simulate_keystrokes("space");
        } else {
            cx.simulate_event(KeyUpEvent { keystroke });
        }
        cx.run_until_parked();
    };
    desk.update(cx, |d, _| {
        d.board.shot_mut(0).act = "a".into();
        d.space = Some(Instant::now() - TAP * 2);
    });
    space(false, cx);
    assert!(desk.update(cx, |d, _| !d.player.timed() && d.space.is_none()));
    // A tap does.
    space(true, cx);
    space(false, cx);
    assert!(desk.update(cx, |d, _| d.player.timed()));
}

fn click(at: Point<Pixels>, cx: Cx) {
    cx.simulate_mouse_down(at, MouseButton::Left, NONE);
    cx.simulate_mouse_up(at, MouseButton::Left, NONE);
    cx.run_until_parked();
}

fn acts(desk: &Entity<Desk>, cx: Cx) -> Vec<String> {
    desk.update(cx, |d, _| {
        let used = d.board.used();
        d.board.shots[..used]
            .iter()
            .map(|s| s.act.clone())
            .collect()
    })
}

/// A board with shots that are told apart by what is done in them.
fn told<'a>(folder: &Folder, cx: &'a mut TestAppContext) -> (Entity<Desk>, Cx<'a>) {
    let (desk, cx) = open(folder, cx);
    desk.update(cx, |d, cx| {
        for (n, act) in ["a", "b", "c", "d"].into_iter().enumerate() {
            d.board.shot_mut(n).act = act.into();
        }
        d.changed(cx);
    });
    cx.run_until_parked();
    (desk, cx)
}

/// Goes to the box where this is typed.
fn types(desk: &Entity<Desk>, what: What, cx: Cx) {
    cx.update(|window, cx| desk.update(cx, |d, cx| d.focus_field(what, window, cx)));
    cx.run_until_parked();
}

#[gpui::test]
fn what_is_typed_belongs_to_the_shot_and_is_one_step(cx: &mut TestAppContext) {
    let folder = Folder::new("typed");
    let (desk, cx) = told(&folder, cx);
    let shot = |n: usize, cx: Cx| {
        desk.update(cx, |d, _| {
            let shot = d.board.shot(n);
            (shot.time, shot.act.clone(), shot.say.clone())
        })
    };
    let is = |time: u32, act: &str, say: &str| (time, act.to_string(), say.to_string());
    cx.simulate_keystrokes("tab");
    types(&desk, What::Act, cx);
    // Letters that are tools elsewhere, and numbers that are layers.
    cx.simulate_input("ear 12");
    assert_eq!(shot(1, cx), is(0, "bear 12", ""));
    desk.update(cx, |d, _| {
        assert_eq!((d.tool, d.layer, d.slot.shot), (Tool::Pen, Layer::Ink, 1));
        assert_eq!(d.changes, 7);
    });
    cx.simulate_keystrokes("tab");
    cx.simulate_input("wind");
    // From the last box to the first one of the next shot, and back.
    cx.simulate_keystrokes("tab");
    cx.simulate_input("x");
    assert_eq!(shot(1, cx), is(0, "bear 12", "wind"));
    assert_eq!(shot(2, cx), is(0, "cx", ""));
    cx.simulate_keystrokes("shift-tab");
    cx.simulate_input("s");
    assert_eq!(shot(1, cx), is(0, "bear 12", "winds"));
    types(&desk, What::Time, cx);
    cx.simulate_input("2.5");
    assert_eq!(shot(1, cx), is(25, "bear 12", "winds"));
    // The keys are for the drawing again.
    cx.simulate_keystrokes("enter e");
    desk.update(cx, |d, _| {
        assert!(d.tool == Tool::Eraser && d.card.is_none())
    });
    let steps = [
        (1, is(0, "bear 12", "winds")),
        (1, is(0, "bear 12", "wind")),
        (2, is(0, "c", "")),
        (1, is(0, "bear 12", "")),
        (1, is(0, "b", "")),
    ];
    for (n, want) in steps {
        cx.simulate_keystrokes("ctrl-z");
        cx.run_until_parked();
        assert_eq!(shot(n, cx), want);
        // The boxes have it, too.
        desk.update(cx, |d, cx| {
            assert_eq!(d.slot.shot, n);
            assert_eq!(d.fields.act.read(cx).text(), want.1);
        });
    }
    assert!(!desk.update(cx, |d, _| d.history.can().0));
}

#[gpui::test]
fn what_was_typed_in_one_shot_does_not_come_back_in_another(cx: &mut TestAppContext) {
    let folder = Folder::new("back");
    let (desk, cx) = open(&folder, cx);
    let act = |shot: usize, cx: Cx| {
        desk.update(cx, |d, cx| d.go(Slot { shot, last: false }, cx));
        types(&desk, What::Act, cx);
    };
    // Both are empty again, so nothing about the box itself says that it is of another shot.
    act(0, cx);
    cx.simulate_input("k");
    cx.simulate_keystrokes("backspace");
    act(1, cx);
    cx.simulate_keystrokes("ctrl-z");
    assert!(acts(&desk, cx).is_empty());
    // A stroke was drawn after the word: it is the first to go, and then the word.
    act(0, cx);
    cx.simulate_input("a");
    draw(&desk, 0, &WAVE, NONE, cx);
    act(0, cx);
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(acts(&desk, cx), ["a"]);
    assert!(marks(&desk, 0, cx).is_empty());
    cx.simulate_keystrokes("ctrl-z");
    assert!(acts(&desk, cx).is_empty());
    // Another board has nothing of it, either.
    act(0, cx);
    cx.simulate_input("k");
    cx.simulate_keystrokes("backspace");
    desk.update(cx, |d, cx| d.begin_new(cx));
    act(0, cx);
    cx.simulate_keystrokes("ctrl-z");
    assert!(acts(&desk, cx).is_empty());
}

#[gpui::test]
fn a_note_that_is_still_written_is_saved_under_another_name(cx: &mut TestAppContext) {
    let folder = Folder::new("save-as");
    let (desk, cx) = open(&folder, cx);
    cx.simulate_keystrokes("t");
    let at = spot(&desk, 0, (0.3, 0.5), cx);
    click(at, cx);
    cx.simulate_input("tea");
    let path = folder.0.join("other.ftboard");
    desk.update(cx, |d, cx| d.save_as(path.clone(), cx));
    let board = file::open(&path).unwrap();
    let Mark::Words(note) = &*board.shot(0).first.marks[0] else {
        panic!("another mark");
    };
    assert_eq!(note.text, "tea");
    assert!(desk.update(cx, |d, _| d.saved == d.changes));
}

#[gpui::test]
fn what_is_no_time_changes_nothing(cx: &mut TestAppContext) {
    let folder = Folder::new("time");
    let (desk, cx) = open(&folder, cx);
    let time = |cx: Cx| {
        desk.update(cx, |d, cx| {
            let text = d.fields.time.read(cx).text().to_string();
            (d.board.shot(0).time, text)
        })
    };
    types(&desk, What::Time, cx);
    cx.simulate_input("3");
    assert_eq!(time(cx), (30, "3".into()));
    cx.simulate_input("x");
    assert_eq!(time(cx), (30, "3x".into()));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(time(cx), (30, "3".into()));
    // It is typed and taken away again: that is no step.
    types(&desk, What::Act, cx);
    cx.simulate_input("k");
    cx.simulate_keystrokes("backspace escape ctrl-z");
    cx.run_until_parked();
    assert_eq!(time(cx), (0, String::new()));
}

#[gpui::test]
fn a_note_is_written_moved_changed_and_taken_away(cx: &mut TestAppContext) {
    let folder = Folder::new("note");
    let (desk, cx) = open(&folder, cx);
    let note = |cx: Cx| {
        let all = marks(&desk, 0, cx);
        assert!(all.len() <= 1, "{all:?}");
        all.first().map(|m| match &**m {
            Mark::Words(note) => (note.text.clone(), note.at.x, note.at.y),
            _ => panic!("another mark"),
        })
    };
    cx.simulate_keystrokes("t");
    let at = spot(&desk, 0, (0.3, 0.5), cx);
    click(at, cx);
    cx.simulate_input("tea");
    assert_eq!(note(cx), None, "it is still written");
    // Beside it is its end, and not another one.
    let beside = spot(&desk, 0, (0.3, 0.9), cx);
    click(beside, cx);
    assert!(desk.update(cx, |d, _| d.note.is_none()));
    let (text, x, y) = note(cx).unwrap();
    assert_eq!(text, "tea");
    assert!((x - 300.).abs() < 3. && y.abs() < 3., "{x} {y}");
    // One without text is none.
    click(beside, cx);
    assert!(desk.update(cx, |d, _| d.note.is_some()));
    cx.simulate_keystrokes("enter");
    assert_eq!(desk.update(cx, |d, _| d.changes), 1);

    // It goes with the hand, and its middle stays in the picture.
    cx.simulate_keystrokes("v");
    let on_it = spot(&desk, 0, (0.31, 0.5), cx);
    let to = spot(&desk, 0, (0.51, 0.7), cx);
    let drag = |from, to, cx: Cx| {
        cx.simulate_mouse_down(from, MouseButton::Left, NONE);
        cx.simulate_mouse_move(to, MouseButton::Left, NONE);
        cx.simulate_mouse_up(to, MouseButton::Left, NONE);
        cx.run_until_parked();
    };
    drag(on_it, to, cx);
    let (_, x, y) = note(cx).unwrap();
    assert!((x - 500.).abs() < 5. && (y - 112.5).abs() < 5., "{x} {y}");
    let far = spot(&desk, 0, (5., 5.), cx);
    drag(to, far, cx);
    let (_, x, y) = note(cx).unwrap();
    assert!(x < 1000. && y < 282., "{x} {y}");
    cx.simulate_keystrokes("ctrl-z");
    // A press picks it, and says what can be done with it.
    click(to, cx);
    desk.update(cx, |d, _| {
        assert!(d.note.is_none() && d.picked.is_some() && d.card == Some(Card::Mark));
    });
    cx.update(|window, cx| {
        desk.update(cx, |d, cx| {
            let slot = d.slot;
            d.write_note(slot, Dot::default(), Some(0), window, cx);
        });
    });
    assert!(desk.update(cx, |d, _| d.note.is_some()));
    cx.simulate_input("s");
    cx.simulate_keystrokes("enter");
    assert_eq!(note(cx).unwrap().0, "teas");
    click(to, cx);
    cx.simulate_keystrokes("delete");
    assert_eq!(note(cx), None);
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(note(cx).unwrap().0, "teas");
    // With no text left it is gone.
    cx.update(|window, cx| {
        desk.update(cx, |d, cx| {
            let slot = d.slot;
            d.write_note(slot, Dot::default(), Some(0), window, cx);
        });
    });
    cx.simulate_keystrokes("ctrl-a backspace escape");
    assert_eq!(note(cx), None);
}

#[gpui::test]
fn marks_are_picked_and_strokes_are_not(cx: &mut TestAppContext) {
    let folder = Folder::new("picked");
    let (desk, cx) = open(&folder, cx);
    let line = [(0.2, 0.5), (0.8, 0.5)];
    draw(&desk, 0, &line, NONE, cx);
    cx.simulate_keystrokes("v");
    let middle = spot(&desk, 0, (0.5, 0.5), cx);
    click(middle, cx);
    assert_eq!(desk.update(cx, |d, _| d.picked), None);
    cx.simulate_keystrokes("a");
    draw(&desk, 0, &line, NONE, cx);
    cx.simulate_keystrokes("v");
    draw(&desk, 0, &[(0.5, 0.5), (0.5, 0.7)], NONE, cx);
    let all = marks(&desk, 0, cx);
    let Mark::Camera(a, b) = &*all[1] else {
        panic!("another mark");
    };
    assert!((a.y - 112.5).abs() < 4. && (a.y - b.y).abs() < 0.1 && (a.x - 200.).abs() < 4.);
    assert_shown(&desk, Slot::default(), cx);
    // Escape lets it go where it was.
    let from = spot(&desk, 0, (0.5, 0.7), cx);
    cx.simulate_mouse_down(from, MouseButton::Left, NONE);
    cx.simulate_mouse_move(middle, MouseButton::Left, NONE);
    cx.simulate_keystrokes("escape");
    cx.simulate_mouse_up(middle, MouseButton::Left, NONE);
    assert_eq!(marks(&desk, 0, cx), all);
    // Not from another picture.
    cx.simulate_keystrokes("tab delete shift-tab delete");
    assert_eq!(marks(&desk, 0, cx), all);
    click(from, cx);
    cx.simulate_keystrokes("backspace");
    assert_eq!(marks(&desk, 0, cx).len(), 1);
    // What is not seen is not picked.
    cx.simulate_keystrokes("ctrl-z");
    desk.update(cx, |d, _| d.show.marks = false);
    click(from, cx);
    assert_eq!(desk.update(cx, |d, _| d.picked), None);
    // Nor does it stay picked when it is hidden: nobody would see what goes.
    desk.update(cx, |d, _| d.show.marks = true);
    click(from, cx);
    assert!(desk.update(cx, |d, _| d.picked.is_some()));
    desk.update(cx, |d, _| d.show_part(|s| &mut s.marks, false));
    cx.simulate_keystrokes("delete");
    assert_eq!(marks(&desk, 0, cx), all);
}

#[gpui::test]
fn after_a_note_the_keys_are_for_the_picture_again(cx: &mut TestAppContext) {
    let folder = Folder::new("keys");
    let (desk, cx) = open(&folder, cx);
    draw(&desk, 0, &WAVE, NONE, cx);
    let at = spot(&desk, 0, (0.3, 0.5), cx);
    let beside = spot(&desk, 0, (0.3, 0.9), cx);
    for ends in ["ctrl-y", "ctrl-z", "wheel"] {
        cx.simulate_keystrokes("f t");
        click(at, cx);
        assert!(desk.update(cx, |d, _| d.note.is_some()), "{ends}");
        match ends {
            "wheel" => cx.simulate_event(gpui::ScrollEvent {
                position: beside,
                delta: gpui::ScrollDelta::Lines(point(0., 1.)),
                ..Default::default()
            }),
            keys => cx.simulate_keystrokes(keys),
        }
        cx.run_until_parked();
        assert!(desk.update(cx, |d, _| d.note.is_none()), "{ends}");
        cx.simulate_keystrokes("e");
        let tool = desk.update(cx, |d, _| d.tool);
        assert_eq!(tool, Tool::Eraser, "{ends}");
        cx.simulate_keystrokes("b");
    }
}

/// The mouse is on the row of shots, so it comes up. Where a shot is in it.
fn in_row(desk: &Entity<Desk>, n: usize, cx: Cx) -> Bounds<Pixels> {
    let low = desk.update(cx, |d, _| d.bounds.bottom_right() - point(px(9.), px(5.)));
    cx.simulate_mouse_move(low, None, NONE);
    cx.run_until_parked();
    desk.update(cx, |d, _| {
        let (row, seg) = (d.frame().row(), d.segs()[n]);
        assert!(row.y + row.h < f32::from(d.bounds.size.height) + 0.1);
        Bounds {
            origin: point(px(row.x + seg.x - d.player.scroll), px(row.y + 14.)),
            size: gpui::size(px(seg.w), px(64.)),
        }
    })
}

#[gpui::test]
fn shots_change_their_order(cx: &mut TestAppContext) {
    let folder = Folder::new("order");
    let (desk, cx) = told(&folder, cx);
    draw(&desk, 0, &WAVE, NONE, cx);
    let (from, to) = (in_row(&desk, 0, cx).center(), in_row(&desk, 2, cx).center());
    let hold = |from: Point<Pixels>, to: Point<Pixels>, cx: Cx| {
        cx.simulate_mouse_down(from, MouseButton::Left, NONE);
        cx.simulate_mouse_move(from + (to - from) * 0.5, MouseButton::Left, NONE);
        cx.simulate_mouse_move(to, MouseButton::Left, NONE);
    };
    // The others make room before it is let go.
    hold(from, to, cx);
    assert_eq!(acts(&desk, cx), ["b", "c", "a", "d"]);
    cx.simulate_mouse_up(to, MouseButton::Left, NONE);
    assert_eq!(acts(&desk, cx), ["b", "c", "a", "d"]);
    let slot = Slot {
        shot: 2,
        last: false,
    };
    desk.update(cx, |d, _| {
        assert_eq!(d.slot, slot);
        // What the picture looks like went with it.
        assert!(d.cells[&slot].shown().is_some());
    });
    cx.run_until_parked();
    assert_shown(&desk, slot, cx);
    // A press alone goes to the shot, and Escape lets it be where it was.
    let from = in_row(&desk, 1, cx).center();
    let to = in_row(&desk, 3, cx).center();
    click(from, cx);
    assert_eq!(desk.update(cx, |d, _| (d.slot.shot, d.changes)), (1, 3));
    hold(from, to, cx);
    assert_eq!(acts(&desk, cx), ["b", "a", "d", "c"]);
    cx.simulate_keystrokes("escape");
    cx.simulate_mouse_up(to, MouseButton::Left, NONE);
    assert_eq!(acts(&desk, cx), ["b", "c", "a", "d"]);
    assert_eq!(desk.update(cx, |d, _| d.slot.shot), 1);

    cx.simulate_keystrokes("ctrl-right ctrl-right ctrl-right");
    assert_eq!(acts(&desk, cx), ["b", "a", "d", "c"]);
    cx.simulate_keystrokes("ctrl-left ctrl-d");
    assert_eq!(acts(&desk, cx), ["b", "a", "c", "c", "d"]);
    cx.simulate_keystrokes("ctrl-enter");
    assert_eq!(acts(&desk, cx), ["b", "a", "c", "c", "", "d"]);
    assert_eq!(desk.update(cx, |d, _| d.slot.shot), 4);
    cx.simulate_keystrokes("ctrl-delete shift-tab ctrl-delete");
    assert_eq!(acts(&desk, cx), ["b", "a", "c", "d"]);
    // At the end there is an empty one: that is no step.
    let steps = desk.update(cx, |d, _| d.changes);
    cx.simulate_keystrokes("tab ctrl-enter ctrl-delete ctrl-d ctrl-right ctrl-left");
    assert_eq!(desk.update(cx, |d, _| (d.slot.shot, d.changes)), (4, steps));
    for _ in 0..8 {
        cx.simulate_keystrokes("ctrl-z");
    }
    assert_eq!(acts(&desk, cx), ["a", "b", "c", "d"]);
    // Where the last one was there is the one before.
    cx.simulate_keystrokes("end ctrl-delete");
    assert_eq!(acts(&desk, cx), ["a", "b", "c"]);
    assert_eq!(desk.update(cx, |d, _| d.slot.shot), 2);
}

#[gpui::test]
fn the_mouse_on_the_row_shows_a_shot_and_leaves_no_trace(cx: &mut TestAppContext) {
    let folder = Folder::new("skim");
    let (desk, cx) = open(&folder, cx);
    film(&desk, cx);
    let seen = |cx: Cx| desk.update(cx, |d, _| d.film_seen().map(|s| s.slot.shot));
    let at = in_row(&desk, 3, cx).center();
    cx.simulate_mouse_move(at, None, NONE);
    assert_eq!(seen(cx), None, "not when it only comes by");
    cx.executor().advance_clock(Duration::from_millis(200));
    cx.run_until_parked();
    assert_eq!(seen(cx), Some(3));
    let away = desk.update(cx, |d, _| d.bounds.center());
    cx.simulate_mouse_move(away, None, NONE);
    cx.run_until_parked();
    assert_eq!((seen(cx), desk.update(cx, |d, _| d.slot.shot)), (None, 0));
}

#[gpui::test]
fn a_program_gets_line_art_and_words(cx: &mut TestAppContext) {
    let folder = Folder::new("plain");
    let (desk, cx) = told(&folder, cx);
    draw(&desk, 1, &WAVE, NONE, cx);
    cx.simulate_keystrokes("ctrl-shift-e");
    cx.run_until_parked();
    assert!(desk.update(cx, |d, _| d.give.as_ref().unwrap().ai));
    let text = |cx: Cx| cx.read_from_clipboard().and_then(|c| c.text()).unwrap();
    desk.update(cx, |d, cx| d.copy_prompt(1, cx));
    let said = text(cx);
    assert!(said.starts_with("@图1 是首帧。"), "{said}");
    assert!(said.ends_with("镜头 2：b。"), "{said}");
    desk.update(cx, |d, cx| {
        d.copy_prompt(0, cx);
        assert!(d.said.contains("还没有线稿"));
    });
    assert_eq!(text(cx), said);
    cx.simulate_keystrokes("ctrl-c");
    let all = text(cx);
    assert!(
        all.contains("【02.png】") && all.contains("镜头 1：a"),
        "{all}"
    );
}

/// Three shots of 1, 2 (nobody has said) and 3 seconds, with a blank one between.
fn film(desk: &Entity<Desk>, cx: Cx) {
    draw(desk, 0, &WAVE, NONE, cx);
    draw(desk, 1, &WAVE, NONE, cx);
    draw(desk, 3, &WAVE, NONE, cx);
    desk.update(cx, |d, cx| {
        d.board.shot_mut(0).time = 10;
        d.board.shot_mut(3).time = 30;
        d.go(Slot::default(), cx);
    });
    cx.run_until_parked();
}

/// The film is seen and does not run, and every picture that is needed is there.
fn still(desk: &Entity<Desk>, cx: Cx) {
    cx.simulate_keystrokes("p");
    assert!(desk.update(cx, |d, _| d.player.runs()));
    cx.simulate_keystrokes("space");
    cx.run_until_parked();
    desk.update(cx, |d, _| assert!(!d.player.runs() && d.player.timed()));
}

#[gpui::test]
fn a_film_runs_from_shot_to_shot_and_stops_at_its_end(cx: &mut TestAppContext) {
    let folder = Folder::new("film");
    let (desk, cx) = open(&folder, cx);
    // There is nothing to see yet.
    cx.simulate_keystrokes("p");
    desk.update(cx, |d, _| assert!(!d.player.timed() && !d.said.is_empty()));
    film(&desk, cx);
    still(&desk, cx);
    desk.update(cx, |d, cx| {
        cx.notify();
        let start = d.now().1;
        assert!(start < 0.5, "{start}");
        for _ in 0..4 {
            d.pass(0.1, cx);
        }
        assert_eq!(d.now().0, 0);
        // A window that was not drawn for a while has not missed any of it.
        let before = d.now().1;
        d.pass(60., cx);
        assert!(d.now().1 < before + 0.3);
    });
    cx.simulate_keystrokes("home right");
    cx.run_until_parked();
    desk.update(cx, |d, _| assert_eq!((d.now(), d.slot.shot), ((1, 1.), 1)));
    cx.simulate_keystrokes("right");
    cx.run_until_parked();
    desk.update(cx, |d, cx| {
        assert_eq!(d.now(), (3, 3.));
        for _ in 0..40 {
            d.pass(0.1, cx);
        }
        assert_eq!(d.now(), (3, 5.999));
    });
    cx.simulate_keystrokes("left left");
    desk.update(cx, |d, _| assert_eq!(d.now(), (1, 1.)));
    // Back to drawing, at the shot that was looked at.
    cx.simulate_keystrokes("escape e");
    cx.run_until_parked();
    desk.update(cx, |d, _| {
        assert!(!d.player.timed() && !d.wall);
        assert_eq!((d.slot.shot, d.tool), (1, Tool::Eraser));
    });
}

#[gpui::test]
fn the_end_of_a_shot_is_dragged_and_taken_back_in_one_step(cx: &mut TestAppContext) {
    let folder = Folder::new("drag-end");
    let (desk, cx) = open(&folder, cx);
    film(&desk, cx);
    still(&desk, cx);
    let steps = desk.update(cx, |d, _| d.history.can());
    let time = |shot: usize, cx: Cx| desk.update(cx, |d, _| d.board.shot(shot).time);
    let end = |cx: Cx| {
        let at = in_row(&desk, 1, cx);
        point(at.right(), at.center().y)
    };
    let second = desk.update(cx, |d, _| d.second_wide());
    let from = end(cx);
    let to = from + point(px(second * 1.6), px(0.));
    // Only pressed: nobody has said how long it is.
    click(from, cx);
    assert_eq!((time(1, cx), steps), (0, (true, false)));
    cx.simulate_mouse_down(from, MouseButton::Left, NONE);
    for n in 1..=5 {
        let at = from + (to - from) * (n as f32 / 5.);
        cx.simulate_mouse_move(at, MouseButton::Left, NONE);
    }
    assert_eq!(time(1, cx), 0, "not before it is let go");
    cx.simulate_mouse_up(to, MouseButton::Left, NONE);
    // By half seconds.
    assert_eq!(time(1, cx), 35);
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(time(1, cx), 0);
    cx.simulate_keystrokes("ctrl-y");
    assert_eq!(time(1, cx), 35);
    // Escape leaves it as it was, and it can only be so short.
    for (ends, want) in [("escape", 35), ("", 5)] {
        let from = end(cx);
        let to = point(px(0.), from.y);
        cx.simulate_mouse_down(from, MouseButton::Left, NONE);
        cx.simulate_mouse_move(to, MouseButton::Left, NONE);
        cx.simulate_keystrokes(ends);
        cx.simulate_mouse_up(to, MouseButton::Left, NONE);
        assert_eq!(time(1, cx), want);
    }
    // A press on the seconds above goes there.
    let last = in_row(&desk, 3, cx);
    let at = point(last.center().x, last.top() - px(8.));
    click(at, cx);
    desk.update(cx, |d, _| assert_eq!(d.now(), (3, 3.)));
}

#[gpui::test]
fn a_shot_that_is_dragged_in_the_film_is_the_one_that_is_seen(cx: &mut TestAppContext) {
    let folder = Folder::new("film order");
    let (desk, cx) = told(&folder, cx);
    film(&desk, cx);
    still(&desk, cx);
    let (from, to) = (in_row(&desk, 0, cx), in_row(&desk, 1, cx));
    let to = to.top_right() + point(px(-2.), px(9.));
    desk.update(cx, |d, cx| d.seek(0.2, cx));
    cx.simulate_keystrokes("space");
    assert!(desk.update(cx, |d, _| d.player.runs()));
    cx.simulate_mouse_down(from.center(), MouseButton::Left, NONE);
    cx.simulate_mouse_move(
        from.center() + point(px(12.), px(0.)),
        MouseButton::Left,
        NONE,
    );
    let seen = |cx: Cx| {
        desk.update(cx, |d, _| {
            assert!(!d.player.runs());
            (d.slot.shot, d.film_seen().unwrap().slot.shot)
        })
    };
    assert_eq!(seen(cx), (0, 0));
    for _ in 0..3 {
        cx.simulate_mouse_move(to, MouseButton::Left, NONE);
        assert_eq!(seen(cx), (1, 1));
        assert_eq!(acts(&desk, cx), ["b", "a", "c", "d"]);
    }
    cx.simulate_keystrokes("escape");
    cx.simulate_mouse_up(to, MouseButton::Left, NONE);
    assert_eq!(seen(cx), (0, 0));
    // All at once, to where the one is that was seen.
    desk.update(cx, |d, cx| d.skip_to(1, cx));
    assert_eq!(seen(cx), (1, 1));
    let (from, to) = (in_row(&desk, 0, cx), in_row(&desk, 1, cx));
    let to = to.top_right() + point(px(-2.), px(9.));
    cx.simulate_mouse_down(from.center(), MouseButton::Left, NONE);
    cx.simulate_mouse_move(to, MouseButton::Left, NONE);
    assert_eq!(acts(&desk, cx), ["b", "a", "c", "d"]);
    let at = desk.update(cx, |d, _| d.clock().0);
    let begins = desk.update(cx, |d, _| d.takes()[1].from as f32 / 10.);
    assert_eq!((seen(cx), at), ((1, 1), begins));
    cx.simulate_keystrokes("escape");
    cx.simulate_mouse_up(to, MouseButton::Left, NONE);
    assert_eq!(acts(&desk, cx), ["a", "b", "c", "d"]);
}

#[gpui::test]
fn a_pen_stops_the_film_and_then_draws(cx: &mut TestAppContext) {
    let folder = Folder::new("film-gone");
    let (desk, cx) = open(&folder, cx);
    draw(&desk, 0, &WAVE, NONE, cx);
    let line = WAVE.map(|p| spot(&desk, 0, p, cx));
    cx.simulate_keystrokes("p");
    pen_goes(&desk, &line, false, cx);
    desk.update(cx, |d, _| {
        assert!(!d.player.runs() && d.player.timed() && d.live.is_none());
        assert_eq!(d.changes, 1);
    });
    pen_goes(&desk, &line, false, cx);
    desk.update(cx, |d, _| assert!(!d.player.timed()));
    assert_eq!(marks(&desk, 0, cx).len(), 2);
    // Without any shot there is no film.
    still(&desk, cx);
    cx.simulate_keystrokes("ctrl-z ctrl-z");
    cx.run_until_parked();
    desk.update(cx, |d, _| assert!(!d.player.timed()));
}

#[gpui::test]
fn all_pages_go_into_one_file(cx: &mut TestAppContext) {
    let folder = Folder::new("pdf");
    let (desk, cx) = open(&folder, cx);
    cx.simulate_keystrokes("ctrl-e ctrl-p");
    desk.update(cx, |d, cx| {
        assert!(!d.prints_now, "there is nothing to print");
        d.ask_save_pdf(cx);
    });
    assert!(!cx.did_prompt_for_new_path());
    cx.simulate_keystrokes("escape");
    draw(&desk, 0, &WAVE, NONE, cx);
    desk.update(cx, |d, _| d.board.shot_mut(6).act = "x".into());
    cx.simulate_keystrokes("ctrl-e");
    desk.update(cx, |d, cx| d.ask_save_pdf(cx));
    cx.run_until_parked();
    let to = folder.0.join("all.pdf");
    cx.simulate_new_path_selection(|_| Some(to.clone()));
    cx.run_until_parked();
    let made = fs::read(&to).unwrap();
    assert!(made.starts_with(b"%PDF-") && made.ends_with(b"%%EOF\n"));
    let text = String::from_utf8_lossy(&made);
    assert!(text.contains("/Count 2 "));
    desk.update(cx, |d, _| assert!(d.said.contains("共 2 页"), "{}", d.said));
}

#[gpui::test]
fn a_step_back_leaves_the_film_within_its_length(cx: &mut TestAppContext) {
    let folder = Folder::new("film-step");
    let (desk, cx) = open(&folder, cx);
    film(&desk, cx);
    still(&desk, cx);
    let end = |n: usize, cx: Cx| {
        let at = in_row(&desk, n, cx);
        point(at.right(), at.center().y)
    };
    // The last one is 9 seconds long instead of 3, and the film is at its end.
    let from = end(3, cx);
    let second = desk.update(cx, |d, _| d.second_wide());
    let to = from + point(px(second * 6.), px(0.));
    cx.simulate_mouse_down(from, MouseButton::Left, NONE);
    cx.simulate_mouse_move(to, MouseButton::Left, NONE);
    cx.simulate_mouse_up(to, MouseButton::Left, NONE);
    cx.simulate_keystrokes("end right");
    desk.update(cx, |d, _| assert_eq!(d.now(), (3, 11.999)));
    cx.simulate_keystrokes("ctrl-z");
    desk.update(cx, |d, _| assert_eq!(d.now(), (3, 5.999)));
    // An end that is held is let go: what the mouse does then is not kept.
    cx.simulate_keystrokes("home");
    let from = end(0, cx);
    let to = from + point(px(90.), px(0.));
    cx.simulate_mouse_down(from, MouseButton::Left, NONE);
    cx.simulate_mouse_move(to, MouseButton::Left, NONE);
    cx.simulate_keystrokes("ctrl-z");
    cx.simulate_mouse_up(to, MouseButton::Left, NONE);
    desk.update(cx, |d, _| {
        let times = [0, 1, 3].map(|n| d.board.shot(n).time);
        assert_eq!(times, [10, 0, 30]);
    });
}

/// A pen that goes through these places of the window.
fn pen_goes(desk: &Entity<Desk>, line: &[Point<Pixels>], grabs: bool, cx: Cx) {
    cx.update(|window, cx| {
        let scale = window.scale_factor();
        let touch = |at: &Point<Pixels>| Touch {
            x: f32::from(at.x) * scale,
            y: f32::from(at.y) * scale,
            p: 0.5,
            eraser: false,
        };
        desk.update(cx, |d, cx| {
            let first = touch(&line[0]);
            let down = if grabs {
                Pen::Grab(first)
            } else {
                Pen::Down(first)
            };
            assert!(d.pen(&[down], window, cx));
            let rest: Vec<_> = line[1..].iter().map(|at| Pen::Move(touch(at))).collect();
            d.pen(&rest, window, cx);
            d.pen(&[Pen::Up(None)], window, cx);
        });
    });
    cx.run_until_parked();
}

#[gpui::test]
fn a_hand_that_shakes_draws_a_calm_line_to_its_end(cx: &mut TestAppContext) {
    let folder = Folder::new("steady");
    let (desk, cx) = open(&folder, cx);
    let from = spot(&desk, 0, (0.1, 0.5), cx);
    let line: Vec<_> = (0..=200)
        .map(|n| from + point(px(n as f32), px(3. * (n as f32 / 2.4).sin())))
        .collect();
    let mut shakes = Vec::new();
    for shot in 0..4 {
        desk.update(cx, |d, _| d.store.steady = shot);
        let by = spot(&desk, shot, (0.1, 0.5), cx) - from;
        let line: Vec<_> = line.iter().map(|at| *at + by).collect();
        pen_goes(&desk, &line, false, cx);
        let slot = Slot { shot, last: false };
        assert_shown(&desk, slot, cx);
        let all = marks(&desk, shot, cx);
        let Mark::Stroke(stroke) = &*all[0] else {
            panic!("another mark");
        };
        let (dots, end) = (&stroke.dots, stroke.dots.last().unwrap());
        let last = desk.update(cx, |d, _| d.dot(line[200], 0.5));
        assert!(end.far(last) < 0.6, "{shot}: {end:?} {last:?}");
        let inside = &dots[..dots.len() - 1];
        shakes.push(inside.iter().fold(0f32, |most, d| most.max(d.y.abs())));
    }
    assert!(shakes.windows(2).all(|two| two[1] < two[0]), "{shakes:?}");
}

#[gpui::test]
fn keys_change_how_wide_and_how_near(cx: &mut TestAppContext) {
    let folder = Folder::new("wide");
    let (desk, cx) = open(&folder, cx);
    let at = spot(&desk, 0, (0.5, 0.5), cx);
    cx.simulate_mouse_move(at, None, NONE);
    let tip = |cx: Cx| desk.update(cx, |d, _| d.tip());
    let wide = |cx: Cx| {
        cx.run_until_parked();
        tip(cx).map(|t| t.1)
    };
    cx.simulate_keystrokes("e");
    let usual = wide(cx).unwrap();
    cx.simulate_keystrokes("]");
    assert!(wide(cx).unwrap() > usual * 1.3);
    cx.simulate_keystrokes("[ [");
    assert!(wide(cx).unwrap() < usual);
    cx.simulate_keystrokes("[ [ [ [ [ [ [ [ [ [");
    assert_eq!(desk.update(cx, |d, _| d.widths), [3, 3, 0, 3]);
    cx.simulate_keystrokes("] ] ] ] ] ] ] ] ] ]");
    assert_eq!(desk.update(cx, |d, _| d.widths), [3, 3, 7, 3]);
    // Nearer, and what is under the mouse stays there.
    let (k, place) = desk.update(cx, |d, _| (d.view.k, d.on_sheet(at)));
    cx.simulate_keystrokes("ctrl-=");
    cx.simulate_keystrokes("ctrl-=");
    desk.update(cx, |d, _| {
        assert!((d.view.k / k - 1.5625).abs() < 0.001);
        let now = d.on_sheet(at);
        assert!((now.0 - place.0).abs() < 0.01 && (now.1 - place.1).abs() < 0.01);
    });
    cx.simulate_keystrokes("ctrl--");
    desk.update(cx, |d, _| assert!((d.view.k / k - 1.25).abs() < 0.001));
    cx.simulate_keystrokes("f");
    cx.run_until_parked();
    desk.update(cx, |d, _| assert!((d.view.k / k - 1.).abs() < 0.001));
    // Only where something would be drawn.
    assert!(tip(cx).is_some());
    cx.simulate_keystrokes("a");
    assert!(tip(cx).is_none());
    cx.simulate_keystrokes("e");
    let beside = desk.update(cx, |d, _| d.bounds.bottom_right() - point(px(9.), px(5.)));
    cx.simulate_mouse_move(beside, None, NONE);
    assert!(tip(cx).is_none());
    cx.simulate_mouse_move(point(px(-2.), px(2.)), None, NONE);
    assert_eq!(desk.update(cx, |d, _| d.over), None);
}

#[gpui::test]
fn the_button_of_a_pen_and_the_other_one_of_a_mouse_hold_the_picture(cx: &mut TestAppContext) {
    let folder = Folder::new("grab");
    let (desk, cx) = open(&folder, cx);
    let from = spot(&desk, 0, (0.4, 0.5), cx);
    let to = from + point(px(40.), px(-25.));
    let view = |cx: Cx| desk.update(cx, |d, _| d.view);
    let was = view(cx);
    pen_goes(&desk, &[from, to], true, cx);
    let now = view(cx);
    assert!((now.x - was.x - 40.).abs() < 0.01 && (now.y - was.y + 25.).abs() < 0.01);
    assert!(desk.update(cx, |d, _| d.pan.is_none() && d.changes == 0));
    cx.simulate_mouse_down(to, MouseButton::Right, NONE);
    cx.simulate_mouse_move(from, MouseButton::Right, NONE);
    cx.simulate_mouse_up(from, MouseButton::Right, NONE);
    let now = view(cx);
    assert!((now.x - was.x).abs() < 0.01 && (now.y - was.y).abs() < 0.01);
    assert!(desk.update(cx, |d, _| d.pan.is_none() && d.changes == 0));
    // Where it is not moved there is a ring with all that the pen can be.
    pen_goes(&desk, &[from, from], true, cx);
    assert!(desk.update(cx, |d, _| matches!(d.card, Some(Card::Ring(_)))));
    // Between its buttons is nothing: a press there closes it. One on a button is for that.
    cx.run_until_parked();
    let middle = desk.update(cx, |d, _| d.spots.borrow()["card"].center());
    cx.simulate_mouse_down(middle, MouseButton::Left, NONE);
    assert!(desk.update(cx, |d, _| d.card.is_none()));
    // What is around the picture hides while a line is drawn, and is there again when it is given up.
    assert!(desk.update(cx, |d, _| d.draws));
    cx.simulate_keystrokes("escape");
    cx.simulate_mouse_up(middle, MouseButton::Left, NONE);
    assert!(desk.update(cx, |d, _| !d.draws && d.changes == 0));
    pen_goes(&desk, &[from, from], true, cx);
    cx.run_until_parked();
    click(middle + point(px(74.), px(-74.)), cx);
    assert!(desk.update(cx, |d, _| d.card.is_none() && d.tool == Tool::Eraser));
    cx.simulate_keystrokes("2");
    // It does not end a line that is drawn with the first one.
    let line: Vec<_> = WAVE.iter().map(|p| spot(&desk, 0, *p, cx)).collect();
    cx.simulate_mouse_down(line[0], MouseButton::Left, NONE);
    cx.simulate_mouse_move(line[1], MouseButton::Left, NONE);
    cx.simulate_mouse_down(line[1], MouseButton::Right, NONE);
    cx.simulate_mouse_up(line[1], MouseButton::Right, NONE);
    assert!(desk.update(cx, |d, _| d.live.is_some() && d.pan.is_none()));
    cx.simulate_mouse_move(line[2], MouseButton::Left, NONE);
    cx.simulate_mouse_up(line[2], MouseButton::Left, NONE);
    let all = marks(&desk, 0, cx);
    let Mark::Stroke(stroke) = &*all[0] else {
        panic!("another mark");
    };
    let end = stroke.dots.last().unwrap();
    assert!(all.len() == 1 && (end.x - 500.).abs() < 3., "{end:?}");
}

#[gpui::test]
fn a_picture_that_is_erased_is_empty_again(cx: &mut TestAppContext) {
    let folder = Folder::new("erased");
    let (desk, cx) = open(&folder, cx);
    let line = [(0.2, 0.5), (0.4, 0.5), (0.8, 0.5)];
    // Nothing is erased where nothing is.
    cx.simulate_keystrokes("e");
    draw(&desk, 0, &line, NONE, cx);
    desk.update(cx, |d, _| assert!(d.changes == 0 && !d.history.can().0));
    cx.simulate_keystrokes("1 b");
    draw(&desk, 0, &WAVE, NONE, cx);
    cx.simulate_keystrokes("2 b");
    draw(&desk, 0, &line, NONE, cx);
    cx.simulate_keystrokes("e");
    // Half of it: the rest is there.
    draw(&desk, 0, &line[..2], NONE, cx);
    assert_eq!(marks(&desk, 0, cx).len(), 3);
    assert_shown(&desk, Slot::default(), cx);
    draw(&desk, 0, &line, NONE, cx);
    assert_shown(&desk, Slot::default(), cx);
    // The draft has not been touched.
    desk.update(cx, |d, _| {
        let first = &d.board.shot(0).first;
        assert!(!first.inked() && first.drawn(Layer::Draft));
        assert_eq!((first.marks.len(), d.board.used()), (1, 1));
    });
    // A wide one, for the line is rounder than its corners.
    cx.simulate_keystrokes("1 e ] ] ]");
    for (x, y) in WAVE.iter().zip(&WAVE[1..]) {
        draw(&desk, 0, &[*x, *y], NONE, cx);
    }
    desk.update(cx, |d, _| assert_eq!(d.board.used(), 0));
    cx.simulate_keystrokes("p");
    desk.update(cx, |d, _| assert!(!d.player.timed()));
    // All of it comes back, one step after the other.
    cx.simulate_keystrokes("ctrl-z ctrl-z ctrl-z ctrl-z ctrl-z");
    cx.run_until_parked();
    assert_eq!(marks(&desk, 0, cx).len(), 3);
    assert_shown(&desk, Slot::default(), cx);
}

#[gpui::test]
fn a_film_begins_at_the_shot_that_is_worked_on(cx: &mut TestAppContext) {
    let folder = Folder::new("film-from");
    let (desk, cx) = open(&folder, cx);
    film(&desk, cx);
    // The third one is blank, so the next is meant. After the last one it is the beginning.
    for (shot, begins) in [(0, (0, 0.)), (1, (1, 1.)), (2, (3, 3.)), (4, (0, 0.))] {
        desk.update(cx, |d, cx| d.go(Slot { shot, last: false }, cx));
        desk.update(cx, |d, cx| {
            d.play_or_pause(cx);
            assert_eq!(d.now(), begins);
            d.end_film(cx);
        });
    }
}

#[gpui::test]
fn the_last_picture_begins_as_the_first(cx: &mut TestAppContext) {
    let folder = Folder::new("pair");
    let (desk, cx) = open(&folder, cx);
    desk.update(cx, |d, cx| {
        d.last_from_first(cx);
        assert!(d.said.contains("还空着") && d.changes == 0 && !d.slot.last);
    });
    draw(&desk, 0, &WAVE, NONE, cx);
    cx.simulate_keystrokes("r");
    draw(&desk, 0, &[(0.2, 0.2), (0.7, 0.7)], NONE, cx);
    desk.update(cx, |d, cx| d.last_from_first(cx));
    let last = Slot {
        shot: 0,
        last: true,
    };
    cx.run_until_parked();
    desk.update(cx, |d, _| {
        let shot = d.board.shot(0);
        assert_eq!((shot.first.marks.len(), shot.last.marks.len()), (2, 1));
        assert_eq!(shot.first.marks[0], shot.last.marks[0]);
        assert_eq!(d.slot, last);
    });
    assert_shown(&desk, last, cx);
    // What is drawn on it is not in the first one.
    cx.simulate_keystrokes("b");
    draw(&desk, 0, &[(0.1, 0.9), (0.9, 0.9)], NONE, cx);
    assert_eq!(marks(&desk, 0, cx).len(), 2);
    desk.update(cx, |d, cx| d.last_from_first(cx));
    desk.update(cx, |d, _| {
        assert_eq!(d.board.shot(0).last.marks.len(), 1);
        assert!(d.said.contains("Ctrl+Z"));
    });
    cx.simulate_keystrokes("ctrl-z");
    desk.update(cx, |d, _| assert_eq!(d.board.shot(0).last.marks.len(), 2));
    // And it can be taken away.
    desk.update(cx, |d, cx| d.no_last(cx));
    desk.update(cx, |d, _| {
        assert!(d.board.shot(0).last.blank() && !d.slot.last);
        assert_eq!(d.board.shot(0).first.marks.len(), 2);
    });
}

#[gpui::test]
fn pictures_go_into_files_of_their_own(cx: &mut TestAppContext) {
    let folder = Folder::new("files");
    let (desk, cx) = open(&folder, cx);
    cx.simulate_keystrokes("ctrl-shift-e ctrl-s");
    assert!(!cx.did_prompt_for_paths());
    cx.simulate_keystrokes("escape");
    draw(&desk, 0, &WAVE, NONE, cx);
    draw(&desk, 2, &WAVE, NONE, cx);
    desk.update(cx, |d, _| d.board.shot_mut(2).act = "x".into());
    let out = folder.0.join("out");
    fs::create_dir(&out).unwrap();
    let mut before = Vec::new();
    // The second time nothing of the first is written over.
    for time in 1..=2 {
        cx.simulate_keystrokes("ctrl-shift-e ctrl-s");
        cx.run_until_parked();
        cx.simulate_path_prompt_response(|_| Some(vec![out.clone()]));
        cx.run_until_parked();
        desk.update(cx, |d, _| assert!(d.said.contains("2 张图"), "{}", d.said));
        let all = fs::read_dir(&out).unwrap().map(|f| f.unwrap().path());
        let new: Vec<_> = all.filter(|p| !before.contains(p)).collect();
        assert_eq!(new.len(), 1, "{time}");
        let mut names: Vec<_> = fs::read_dir(&new[0])
            .unwrap()
            .map(|f| f.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(names, ["01.png", "03.png", "提示词.txt"]);
        let made = image::open(new[0].join("03.png")).unwrap();
        assert_eq!((made.width(), made.height()), (1920, 1080));
        let words = fs::read_to_string(new[0].join("提示词.txt")).unwrap();
        assert!(
            words.contains("【03.png】") && words.contains("镜头 3：x。"),
            "{words}"
        );
        before.extend(new);
    }
    // One by itself, as it is seen.
    desk.update(cx, |d, cx| {
        d.ask_save_picture(give::Taken::Picture(d.slot), cx)
    });
    cx.run_until_parked();
    let to = folder.0.join("one.png");
    cx.simulate_new_path_selection(|_| Some(to.clone()));
    cx.run_until_parked();
    assert_eq!(image::open(&to).unwrap().width(), 1920);
}

/// The layer of a stroke, and where it begins and ends.
type Line = (Layer, [i32; 4]);

fn strokes(desk: &Entity<Desk>, shot: usize, cx: Cx) -> Vec<Line> {
    let all = marks(desk, shot, cx);
    let one = |m: &Arc<Mark>| match &**m {
        Mark::Stroke(s) => {
            let (a, b) = (s.dots[0], s.dots[s.dots.len() - 1]);
            Some((s.layer, [a.x, a.y, b.x, b.y].map(|v| v.round() as i32)))
        }
        _ => None,
    };
    all.iter().filter_map(one).collect()
}

/// A line of ink, one of the draft below it, and another one far away. The lasso is in the hand then.
fn three(desk: &Entity<Desk>, cx: Cx) {
    draw(desk, 0, &[(0.2, 0.3), (0.25, 0.3), (0.3, 0.3)], NONE, cx);
    draw(desk, 0, &[(0.7, 0.8), (0.75, 0.8), (0.8, 0.8)], NONE, cx);
    cx.simulate_keystrokes("1");
    draw(desk, 0, &[(0.2, 0.4), (0.25, 0.4), (0.3, 0.4)], NONE, cx);
    cx.simulate_keystrokes("2 l");
}

const LOOP: [(f32, f32); 5] = [
    (0.15, 0.2),
    (0.35, 0.2),
    (0.35, 0.5),
    (0.15, 0.5),
    (0.15, 0.22),
];

fn near(a: &[Line], b: &[Line]) {
    let close =
        |(a, b): (&Line, &Line)| a.0 == b.0 && a.1.iter().zip(b.1).all(|(a, b)| (a - b).abs() <= 3);
    assert!(
        a.len() == b.len() && a.iter().zip(b).all(close),
        "{a:?} {b:?}"
    );
}

#[gpui::test]
fn lines_in_a_loop_are_moved_together(cx: &mut TestAppContext) {
    let folder = Folder::new("lasso");
    let (desk, cx) = open(&folder, cx);
    three(&desk, cx);
    let ink = |x: i32, y: i32| (Layer::Ink, [x, y, x + 100, y]);
    let draft = |x: i32, y: i32| (Layer::Draft, [x, y, x + 100, y]);
    let far = ink(700, 169);
    near(
        &strokes(&desk, 0, cx),
        &[ink(200, -112), far, draft(200, -56)],
    );
    draw(&desk, 0, &LOOP, NONE, cx);
    let has = |cx: Cx| desk.update(cx, |d, _| d.has_caught());
    // The layer of the pen comes first, and nothing has changed yet.
    assert_eq!(has(cx), Some((1, 1)));
    assert_eq!(desk.update(cx, |d, _| d.changes), 3);
    desk.update(cx, |d, cx| d.catch_rest(cx));
    assert_eq!(has(cx), Some((2, 0)));
    cx.run_until_parked();
    // It is seen where it is held, before it is let go.
    let (from, to) = (
        spot(&desk, 0, (0.25, 0.35), cx),
        spot(&desk, 0, (0.35, 0.45), cx),
    );
    cx.simulate_mouse_down(from, MouseButton::Left, NONE);
    cx.simulate_mouse_move(to, MouseButton::Left, NONE);
    assert!(desk.update(cx, |d, _| d.held_tiles(Slot::default()).is_some()));
    near(
        &strokes(&desk, 0, cx),
        &[ink(200, -112), far, draft(200, -56)],
    );
    cx.simulate_mouse_up(to, MouseButton::Left, NONE);
    cx.run_until_parked();
    let moved = [far, ink(300, -56), draft(300, 0)];
    near(&strokes(&desk, 0, cx), &moved);
    assert_shown(&desk, Slot::default(), cx);
    assert_eq!(has(cx), Some((2, 0)));
    // Escape while it is held puts it back.
    cx.simulate_mouse_down(to, MouseButton::Left, NONE);
    cx.simulate_mouse_move(from, MouseButton::Left, NONE);
    cx.simulate_keystrokes("escape");
    cx.simulate_mouse_up(from, MouseButton::Left, NONE);
    near(&strokes(&desk, 0, cx), &moved);
    // The keys: a row of them is one step.
    cx.simulate_keystrokes("right right shift-down");
    near(
        &strokes(&desk, 0, cx),
        &[far, ink(302, -46), draft(302, 10)],
    );
    cx.simulate_keystrokes("ctrl-z");
    near(&strokes(&desk, 0, cx), &moved);
    cx.simulate_keystrokes("ctrl-z");
    near(
        &strokes(&desk, 0, cx),
        &[ink(200, -112), far, draft(200, -56)],
    );
    assert_eq!(has(cx), None);
}

#[gpui::test]
fn what_is_caught_is_turned_scaled_and_copied(cx: &mut TestAppContext) {
    let folder = Folder::new("lasso2");
    let (desk, cx) = open(&folder, cx);
    three(&desk, cx);
    let has = |cx: Cx| desk.update(cx, |d, _| d.has_caught());
    // A tap picks one line, and beside all of them it lets go.
    click(spot(&desk, 0, (0.75, 0.8), cx), cx);
    assert_eq!(has(cx), Some((1, 0)));
    click(spot(&desk, 0, (0.5, 0.5), cx), cx);
    assert_eq!(has(cx), None);
    click(spot(&desk, 0, (0.75, 0.8), cx), cx);
    cx.run_until_parked();
    let hold = |from: (f32, f32), to: Point<Pixels>, how: Modifiers, cx: Cx| {
        let from = point(px(from.0), px(from.1));
        cx.simulate_mouse_down(from, MouseButton::Left, how);
        cx.simulate_mouse_move(from + (to - from) * 0.5, MouseButton::Left, how);
        cx.simulate_mouse_move(to, MouseButton::Left, how);
        cx.simulate_mouse_up(to, MouseButton::Left, how);
        cx.run_until_parked();
    };
    // The knob is above it. Beside it, it stands upright, and Shift makes that exact.
    let (q, knob) = desk.update(cx, |d, _| d.corners_now()).unwrap();
    let middle = spot(&desk, 0, (0.75, 0.8), cx);
    let shift = Modifiers::shift();
    let far = f32::from(middle.y) - knob.1;
    assert!(far > 20. && q[0].1 < f32::from(middle.y));
    hold(knob, middle + point(px(far), px(3.)), shift, cx);
    let k = desk.update(cx, |d, _| d.view.k);
    near(
        &strokes(&desk, 0, cx)[2..],
        &[(Layer::Ink, [750, 119, 750, 219])],
    );
    // A corner makes it twice as large, and the one across stays.
    let (q, _) = desk.update(cx, |d, _| d.corners_now()).unwrap();
    let to = point(px(2. * q[1].0 - q[3].0), px(2. * q[1].1 - q[3].1));
    hold(q[1], to, NONE, cx);
    let now = strokes(&desk, 0, cx)[2].1;
    assert!((now[3] - now[1] - 200).abs() <= 3, "{now:?} {k}");
    let (after, _) = desk.update(cx, |d, _| d.corners_now()).unwrap();
    assert!((after[3].0 - q[3].0).abs() < 0.5 && (after[3].1 - q[3].1).abs() < 0.5);
    // Everything of the shot, and the pen from before is there again.
    cx.simulate_keystrokes("escape ctrl-z ctrl-z e ctrl-a");
    assert_eq!(has(cx), Some((3, 0)));
    cx.simulate_keystrokes("ctrl-c escape");
    assert!(desk.update(cx, |d, _| d.tool == Tool::Eraser));
    // In another shot it is at the same place, here beside what it is a copy of.
    let was = strokes(&desk, 0, cx);
    cx.simulate_keystrokes("tab ctrl-v");
    assert_eq!(
        (strokes(&desk, 1, cx), has(cx)),
        (was.clone(), Some((3, 0)))
    );
    cx.run_until_parked();
    assert_shown(
        &desk,
        Slot {
            shot: 1,
            last: false,
        },
        cx,
    );
    cx.simulate_keystrokes("shift-tab ctrl-v");
    let aside = was
        .iter()
        .map(|(l, [a, b, c, d])| (*l, [a + 36, b + 28, c + 36, d + 28]));
    near(&strokes(&desk, 0, cx)[3..], &aside.collect::<Vec<_>>());
    cx.simulate_keystrokes("delete");
    assert_eq!(strokes(&desk, 0, cx), was);
    // The other way around, and twice is as it was.
    cx.simulate_keystrokes("l ctrl-a");
    desk.update(cx, |d, cx| d.flip_caught(cx));
    let flipped = strokes(&desk, 0, cx);
    near(&flipped[1..2], &[(Layer::Ink, [300, 169, 200, 169])]);
    desk.update(cx, |d, cx| d.flip_caught(cx));
    near(&strokes(&desk, 0, cx), &was);
    cx.simulate_keystrokes("ctrl-x");
    assert!(marks(&desk, 0, cx).is_empty());
    cx.simulate_keystrokes("ctrl-v");
    near(&strokes(&desk, 0, cx), &was);
}

#[gpui::test]
fn keys_that_move_it_begin_a_step_after_anything_else(cx: &mut TestAppContext) {
    let folder = Folder::new("lasso4");
    let (desk, cx) = open(&folder, cx);
    three(&desk, cx);
    cx.simulate_keystrokes("escape l ctrl-a right right");
    let moved = strokes(&desk, 0, cx);
    desk.update(cx, |d, cx| d.flip_caught(cx));
    let flipped = strokes(&desk, 0, cx);
    cx.simulate_keystrokes("right right");
    assert!(strokes(&desk, 0, cx) != flipped);
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(strokes(&desk, 0, cx), flipped);
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(strokes(&desk, 0, cx), moved);
}

#[gpui::test]
fn the_light_at_the_end_of_a_shot_goes_on_when_it_says_so(cx: &mut TestAppContext) {
    let folder = Folder::new("light2");
    let (desk, cx) = open(&folder, cx);
    for n in 0..4 {
        draw(&desk, n, &WAVE, NONE, cx);
    }
    let whose = |n: usize, cx: Cx| {
        let whose = desk.update(cx, |d, _| d.board.lit(n).map(|l| l.0));
        whose.map(|s| (s.shot, s.last))
    };
    let at = |shot, last, cx: Cx| {
        desk.update(cx, |d, cx| d.go(Slot { shot, last }, cx));
        cx.run_until_parked();
    };
    let put = |shot, last, cx: Cx| {
        let dot = |x, y| Dot { x, y, p: 0.5 };
        let light = Light {
            sun: dot(200., -150.),
            to: dot(500., 0.),
            depth: Depth::Side,
            on: false,
        };
        desk.update(cx, |d, cx| {
            d.drop_light(Slot { shot, last }, light, false, cx)
        });
    };
    put(0, false, cx);
    desk.update(cx, |d, cx| d.light_goes_on(cx));
    assert_eq!(whose(2, cx), Some((0, false)));
    // Seen from the other side at the end of a shot, for this shot only.
    at(1, true, cx);
    desk.update(cx, |d, cx| d.light_from_behind(cx));
    assert_eq!(whose(2, cx), Some((0, false)));
    cx.simulate_keystrokes("ctrl-z");
    // One that is drawn there is how it goes on.
    put(1, true, cx);
    assert_eq!(whose(2, cx), Some((1, true)));
    cx.simulate_keystrokes("ctrl-z");
    // Each of the two in a shot says for itself whether it goes on.
    at(0, true, cx);
    put(0, true, cx);
    desk.update(cx, |d, cx| d.light_goes_on(cx));
    assert_eq!(whose(2, cx), Some((0, true)));
    cx.simulate_keystrokes("ctrl-z");
    // It ended before the second shot, and one for that shot alone does not bring it back.
    at(1, false, cx);
    desk.update(cx, |d, cx| d.edit_shot(cx, |shot| shot.plain = true));
    put(1, false, cx);
    assert_eq!((whose(1, cx), whose(2, cx)), (Some((1, false)), None));
}

#[gpui::test]
fn a_loop_in_a_long_line_cuts_a_part_out(cx: &mut TestAppContext) {
    let folder = Folder::new("lasso3");
    let (desk, cx) = open(&folder, cx);
    let line: Vec<_> = (0..=40).map(|n| (0.05 + n as f32 * 0.0225, 0.5)).collect();
    draw(&desk, 0, &line, NONE, cx);
    cx.simulate_keystrokes("l");
    let small = [
        (0.45, 0.44),
        (0.55, 0.44),
        (0.55, 0.56),
        (0.45, 0.56),
        (0.45, 0.45),
    ];
    draw(&desk, 0, &small, NONE, cx);
    assert_eq!(desk.update(cx, |d, _| d.has_caught()), Some((1, 0)));
    assert_eq!(marks(&desk, 0, cx).len(), 1);
    let (from, to) = (
        spot(&desk, 0, (0.5, 0.52), cx),
        spot(&desk, 0, (0.5, 0.82), cx),
    );
    cx.simulate_mouse_down(from, MouseButton::Left, NONE);
    cx.simulate_mouse_move(to, MouseButton::Left, NONE);
    cx.simulate_mouse_up(to, MouseButton::Left, NONE);
    cx.run_until_parked();
    assert_shown(&desk, Slot::default(), cx);
    // There is a hole in it, and the part is below.
    let dark = |x: f32, y: f32, cx: Cx| {
        cx.simulate_keystrokes("escape ctrl-c");
        let all = image(cx);
        let (w, h) = all.dimensions();
        let (x, y) = ((x * w as f32) as u32, (y * h as f32) as u32);
        (y - 8..y + 8).any(|y| all.get_pixel(x, y).0[0] < 128)
    };
    assert!(dark(0.3, 0.5, cx) && dark(0.7, 0.5, cx) && !dark(0.5, 0.5, cx));
    assert!(dark(0.5, 0.8, cx) && !dark(0.3, 0.8, cx));
}

fn light(desk: &Entity<Desk>, shot: usize, cx: Cx) -> Option<Light> {
    let slot = Slot { shot, last: false };
    desk.update(cx, |d, _| d.board.picture(slot).light().map(|l| *l.1))
}

#[gpui::test]
fn the_light_is_put_with_a_tap_and_goes_on_to_later_shots(cx: &mut TestAppContext) {
    let folder = Folder::new("light");
    let (desk, cx) = open(&folder, cx);
    for n in 0..3 {
        draw(&desk, n, &WAVE, NONE, cx);
    }
    spot(&desk, 0, (0.5, 0.5), cx);
    cx.simulate_keystrokes("g");
    // A tap puts the sun there, and it shines at the middle.
    click(spot(&desk, 0, (0.2, 0.2), cx), cx);
    let has = light(&desk, 0, cx).unwrap();
    assert!((has.sun.x - 200.).abs() < 40. && has.sun.y < -100. && has.to.x > has.sun.x);
    assert!(desk.update(cx, |d, _| d.picked_light().is_some()
        && d.card == Some(Card::Mark)));
    // Another one takes its place, and its end is dragged by itself.
    draw(&desk, 0, &[(0.8, 0.2), (0.7, 0.3), (0.6, 0.5)], NONE, cx);
    assert_eq!(marks(&desk, 0, cx).len(), 2);
    let has = light(&desk, 0, cx).unwrap();
    assert!((has.sun.x - 800.).abs() < 3. && (has.to.x - 600.).abs() < 3.);
    draw(&desk, 0, &[(0.6, 0.5), (0.5, 0.6), (0.4, 0.6)], NONE, cx);
    let turned = light(&desk, 0, cx).unwrap();
    assert!((turned.sun.x - has.sun.x).abs() < 1. && (turned.to.x - 400.).abs() < 3.);
    // The shots after it have it only when that is wanted.
    let lit = |n: usize, cx: Cx| desk.update(cx, |d, _| d.board.lit(n).map(|l| l.0.shot));
    assert_eq!((lit(0, cx), lit(1, cx)), (Some(0), None));
    cx.run_until_parked();
    desk.update(cx, |d, cx| d.light_goes_on(cx));
    assert_eq!((lit(1, cx), lit(2, cx)), (Some(0), Some(0)));
    // The sign in a later one says whose it is.
    let sign = desk.update(cx, |d, cx| {
        d.go(
            Slot {
                shot: 1,
                last: false,
            },
            cx,
        );
        d.sign_spot().unwrap()
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("g");
    click(sign, cx);
    assert!(desk.update(cx, |d, _| d.card == Some(Card::Lent)));
    assert!(light(&desk, 1, cx).is_none());
    // Seen from the other side left is right, for this shot only.
    desk.update(cx, |d, cx| d.light_from_behind(cx));
    let behind = light(&desk, 1, cx).unwrap();
    assert!(behind.sun.x < behind.to.x && !behind.on);
    assert_eq!(lit(2, cx), Some(0));
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(lit(1, cx), Some(0));
    // It is one step to take it back from there on.
    desk.update(cx, |d, cx| d.edit_shot(cx, |shot| shot.plain = true));
    assert_eq!((lit(1, cx), lit(2, cx)), (None, None));
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(lit(2, cx), Some(0));
}

#[gpui::test]
fn names_and_numbers_are_written_on_the_paper(cx: &mut TestAppContext) {
    let folder = Folder::new("paper");
    let (desk, cx) = told(&folder, cx);
    cx.simulate_keystrokes("ctrl-e");
    let write = |what: Entry, cx: Cx| {
        cx.update(|window, cx| desk.update(cx, |d, cx| d.write_on_paper(what, window, cx)));
        cx.run_until_parked();
    };
    let has = |cx: Cx| {
        desk.update(cx, |d, _| {
            let b = &d.board;
            (
                b.film.clone(),
                b.scene.clone(),
                b.number(0),
                d.give.as_ref().unwrap().writes.is_some(),
            )
        })
    };
    write(Entry::Film, cx);
    cx.simulate_input("雨夜");
    assert_eq!(has(cx), ("雨夜".into(), "".into(), 1, true));
    // Keys that do something else on this page are only letters here.
    cx.simulate_input("p");
    cx.simulate_keystrokes("enter");
    assert_eq!(has(cx), ("雨夜p".into(), "".into(), 1, false));
    write(Entry::Scene, cx);
    cx.simulate_input(&"3".repeat(30));
    assert_eq!(has(cx).1.len(), 20);
    cx.simulate_keystrokes("escape");
    assert_eq!(has(cx), ("雨夜p".into(), "".into(), 1, false));
    // The numbers of the others follow.
    write(Entry::Number(1), cx);
    cx.simulate_input("12");
    assert_eq!(has(cx).2, 11);
    cx.simulate_keystrokes("up up down");
    assert_eq!(desk.update(cx, |d, _| d.board.number(1)), 13);
    cx.simulate_input("0");
    assert_eq!(
        desk.update(cx, |d, _| (d.board.number(0), d.board.number(1))),
        (1, 2)
    );
    cx.simulate_keystrokes("escape");
    assert_eq!(has(cx).2, 1);
    // A tap on the paper does the same.
    cx.run_until_parked();
    let paper = desk.update(cx, |d, _| d.spots.borrow()["paper"]);
    let sheet = desk.update(cx, |d, _| Sheet::new(&d.board, 0, d.store.lines));
    let to = sheet
        .spots
        .iter()
        .find(|s| s.what == Entry::Number(2))
        .unwrap()
        .at;
    let (from, k) = (paper.origin, f32::from(paper.size.width) / sheet.w);
    click(from + point(px((to.x + 9.) * k), px((to.y + 9.) * k)), cx);
    assert!(has(cx).3, "{paper:?}");
    cx.simulate_input("7");
    assert_eq!(has(cx).2, 5);
    // A press beside it ends it.
    click(from + point(px(-20.), px(-5.)), cx);
    assert_eq!((has(cx).2, has(cx).3), (5, false));
}

#[gpui::test]
fn pages_are_printed(cx: &mut TestAppContext) {
    let folder = Folder::new("print");
    let (desk, cx) = open(&folder, cx);
    draw(&desk, 0, &WAVE, NONE, cx);
    desk.update(cx, |d, _| {
        d.board.layout = Layout::Grid;
        d.printer = |_, job| {
            assert!(job.wide && job.pages == 1);
            let (w, h) = (job.page)(0).size();
            assert!(w > h);
            Ok(Some(job.pages))
        }
    });
    cx.simulate_keystrokes("ctrl-e ctrl-p");
    let wait = |cx: Cx| {
        cx.run_until_parked();
        desk.update(cx, |d, _| {
            assert!(!d.prints_now);
            d.said.to_string()
        })
    };
    assert_eq!(wait(cx), "已交给打印机，共 1 页");
    // Who does not want to any more is not told that nothing was done.
    desk.update(cx, |d, cx| {
        d.printer = |_, _| Ok(None);
        d.say("之前", cx);
    });
    cx.simulate_keystrokes("ctrl-p");
    assert_eq!(wait(cx), "之前");
    desk.update(cx, |d, _| d.printer = |_, _| Err("打印机没有收下".into()));
    cx.simulate_keystrokes("ctrl-p");
    assert_eq!(wait(cx), "打印机没有收下");
}

#[gpui::test]
fn the_example_is_a_file_only_when_somebody_changes_it(cx: &mut TestAppContext) {
    let folder = Folder::new("example");
    let (desk, cx) = open(&folder, cx);
    let boards = folder.0.join("boards");
    desk.update(cx, |d, cx| {
        assert!(d.store.is_new());
        d.show_example(cx);
        assert!(d.wall && d.example);
        assert_eq!(d.board.shots.len(), 9);
        assert!(d.keep_now(cx) && file::list(&boards).is_empty() && d.store.is_new());
    });
    cx.run_until_parked();
    // It is played from here.
    still(&desk, cx);
    cx.simulate_keystrokes("escape");
    desk.update(cx, |d, _| assert_eq!(d.changes, d.saved));

    draw(&desk, 2, &WAVE, NONE, cx);
    // Another one does not take its place, even before it was saved, and one's own begins blank.
    desk.update(cx, |d, cx| {
        assert_ne!(d.changes, d.saved);
        let name = d.path.clone();
        d.show_example(cx);
        assert!(d.example && d.path != name && !d.store.is_new());
        assert_eq!(file::list(&boards), std::slice::from_ref(&name));
        d.begin_new(cx);
        assert!(!d.example && !d.wall && d.board.shots.iter().all(|s| s.blank()));
        assert!(d.board.music.is_none() && d.board.film.is_empty());
        assert_eq!(file::list(&boards), [name]);
    });
}

#[gpui::test]
fn what_is_seen_no_more_is_let_go(cx: &mut TestAppContext) {
    let folder = Folder::new("let-go");
    let (desk, cx) = open(&folder, cx);
    for _ in 0..3 {
        draw(&desk, 0, &WAVE, NONE, cx);
        // One more frame, and all that the stroke has replaced is gone.
        desk.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        desk.update(cx, |d, _| assert_eq!(d.old.len(), 0));
    }
}

/// Each card and each page is made once in English, and what the program says meanwhile has no Chinese.
#[gpui::test]
fn in_english_every_screen_is_there_and_what_is_said_is_english(cx: &mut TestAppContext) {
    lang::with(lang::Lang::En, || {
        let folder = Folder::new("english");
        let (desk, cx) = open(&folder, cx);
        let said = |step: usize, cx: Cx| {
            cx.run_until_parked();
            desk.update(cx, |d, _| {
                let said = std::mem::take(&mut d.said).to_string();
                assert!(
                    !said.is_empty() && !lang::has_chinese(&said),
                    "{step}: {said}"
                );
                said
            })
        };
        // What there is nothing for yet.
        cx.simulate_keystrokes("ctrl-z");
        assert_eq!(said(1, cx), "Nothing to undo");
        desk.update(cx, |d, cx| d.play_or_pause(cx));
        assert!(said(2, cx).starts_with("Nothing is drawn yet."));
        desk.update(cx, |d, cx| d.ask_save_pdf(cx));
        said(3, cx);
        desk.update(cx, |d, cx| d.double_shot(cx));
        said(4, cx);

        desk.update(cx, |d, cx| d.show_example(cx));
        cx.run_until_parked();
        desk.update(cx, |d, _| {
            let file = d.path.file_name().unwrap();
            assert!(!lang::has_chinese(&file.to_string_lossy()));
            assert!(!lang::has_chinese(&d.board.film));
        });
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        let cards = [
            Card::Boards,
            Card::Ratios,
            Card::Size,
            Card::Way,
            Card::Time,
            Card::Words,
            Card::Pen,
            Card::Eye,
            Card::Out,
            Card::Shot,
            Card::Last,
            Card::Ring(point(px(400.), px(300.))),
            Card::Voice,
        ];
        for beside in [Beside::Nothing, Beside::List] {
            desk.update(cx, |d, cx| d.set_beside(beside, cx));
            for card in cards {
                for tool in [Tool::Pen, Tool::Eraser, Tool::Camera] {
                    desk.update(cx, |d, cx| {
                        d.take(tool, cx);
                        d.card = Some(card);
                        cx.notify();
                    });
                    cx.run_until_parked();
                }
            }
        }
        desk.update(cx, |d, _| d.card = None);

        desk.update(cx, |d, cx| d.double_shot(cx));
        cx.run_until_parked();
        cx.simulate_keystrokes("ctrl-delete");
        let gone = said(5, cx);
        assert!(
            gone.starts_with("Shot ") && gone.ends_with("bring it back."),
            "{gone}"
        );
        desk.update(cx, |d, cx| d.take(Tool::Pen, cx));
        cx.simulate_keystrokes("]");
        let size = said(6, cx);
        assert!(size.contains(" size: ") && size.contains(" of "), "{size}");
        desk.update(cx, |d, cx| {
            d.copy(give::Taken::Picture(Slot::default()), cx)
        });
        assert_eq!(said(7, cx), "Copied Shot 1");
        desk.update(cx, |d, cx| d.copy_prompt(0, cx));
        said(8, cx);
        for ai in [false, true] {
            desk.update(cx, |d, cx| d.hand_over(ai, cx));
            cx.run_until_parked();
            desk.update(cx, |d, _| assert!(d.give.is_some()));
            cx.simulate_keystrokes("escape");
        }
        desk.update(cx, |d, _| {
            for name in d.pads() {
                assert!(!lang::has_chinese(&name), "{name}");
            }
            assert_eq!(d.long(0).0, "4 sec");
            let line = d.called(crate::board::Place::Line(2));
            assert_eq!(line, "Dialogue for Shot 3");
        });
        assert_eq!(lanes::minutes(125.), "2 min 5 sec");
        assert_eq!(lanes::minutes(2.5), "2.5 sec");
    });
}

#[gpui::test]
fn the_empty_boxes_follow_the_language(cx: &mut TestAppContext) {
    let folder = Folder::new("spoken");
    let (desk, cx) = told(&folder, cx);
    types(&desk, What::Act, cx);
    lang::with(lang::Lang::En, || {
        desk.update(cx, |d, cx| d.spoken(cx));
        cx.run_until_parked();
    });
    // What somebody wrote is theirs.
    assert_eq!(acts(&desk, cx), ["a", "b", "c", "d"]);
}

#[gpui::test]
fn a_box_that_is_open_follows_the_language_and_keeps_what_is_in_it(cx: &mut TestAppContext) {
    let folder = Folder::new("hints");
    let (desk, cx) = told(&folder, cx);
    let hints = |cx: Cx| -> Vec<&'static str> {
        cx.run_until_parked();
        let all = desk.update(cx, |d, _| d.hints());
        all.iter().map(|h| h.1.s()).collect()
    };
    let turn = |desk: &Entity<Desk>, cx: Cx| desk.update(cx, |d, cx| d.spoken(cx));
    cx.update(|window, cx| {
        desk.update(cx, |d, cx| {
            let slot = d.slot;
            d.write_note(slot, Dot::default(), None, window, cx);
        });
    });
    cx.simulate_input("tea");
    lang::with(lang::Lang::En, || {
        turn(&desk, cx);
        assert_eq!(hints(cx)[2..], ["Write on the picture"]);
    });
    desk.update(cx, |d, cx| {
        let note = d.note.as_ref().unwrap();
        assert_eq!(note.field.read(cx).text(), "tea");
    });
    cx.simulate_keystrokes("enter ctrl-e");
    for (what, says) in [
        (Entry::Film, &["Name of the film"][..]),
        (Entry::Scene, &["Such as 3, or leave it empty"]),
        (Entry::Number(0), &[]),
    ] {
        cx.update(|window, cx| desk.update(cx, |d, cx| d.write_on_paper(what, window, cx)));
        lang::with(lang::Lang::En, || {
            turn(&desk, cx);
            assert_eq!(hints(cx)[2..], *says);
        });
    }
}

#[gpui::test]
fn what_was_said_goes_with_its_language_but_not_why_something_fails(cx: &mut TestAppContext) {
    let folder = Folder::new("notice");
    let (desk, cx) = open(&folder, cx);
    desk.update(cx, |d, cx| {
        d.say("已复制", cx);
        d.spoken(cx);
        assert!(d.said.is_empty());
        d.warn("打不开", cx);
        d.spoken(cx);
        assert_eq!(&*d.said, "打不开");
        d.say("已复制", cx);
        d.spoken(cx);
        assert!(d.said.is_empty());
    });
}

#[gpui::test]
fn a_picture_with_words_in_it_is_made_again_in_another_language(cx: &mut TestAppContext) {
    let folder = Folder::new("words");
    let (desk, cx) = open(&folder, cx);
    draw(&desk, 0, &WAVE, NONE, cx);
    let image = |kind, cx: Cx| {
        cx.run_until_parked();
        desk.update(cx, |d, cx| d.print(Slot::default(), kind, 90, cx));
        cx.run_until_parked();
        desk.update(cx, |d, _| d.printed(Slot::default(), kind).unwrap())
    };
    for (kind, again) in [(Print::Small, true), (Print::Plain, false)] {
        let chinese = image(kind, cx);
        assert!(Arc::ptr_eq(&chinese, &image(kind, cx)));
        lang::with(lang::Lang::En, || {
            let english = image(kind, cx);
            assert_eq!(!Arc::ptr_eq(&chinese, &english), again);
            assert!(Arc::ptr_eq(&english, &image(kind, cx)));
        });
    }
}

#[gpui::test]
fn what_is_done_later_is_said_in_the_language_of_then(cx: &mut TestAppContext) {
    let folder = Folder::new("later");
    let (desk, cx) = open(&folder, cx);
    draw(&desk, 0, &WAVE, NONE, cx);
    desk.update(cx, |d, cx| {
        d.copy(give::Taken::Picture(Slot::default()), cx)
    });
    lang::with(lang::Lang::En, || cx.run_until_parked());
    desk.update(cx, |d, _| assert_eq!(&*d.said, "Copied Shot 1"));
}

#[gpui::test]
fn what_is_printed_is_in_the_language_in_which_it_was_begun(cx: &mut TestAppContext) {
    static PAGE: std::sync::Mutex<Vec<u8>> = std::sync::Mutex::new(Vec::new());
    let folder = Folder::new("printed");
    let (desk, cx) = open(&folder, cx);
    draw(&desk, 0, &WAVE, NONE, cx);
    let (english, chinese) = desk.update(cx, |d, _| {
        d.printer = |_, job| {
            *PAGE.lock().unwrap() = (job.page)(0).png()?;
            Ok(Some(1))
        };
        let page = || {
            export::page(&d.board, 0, d.show, d.store.lines)
                .png()
                .unwrap()
        };
        (lang::with(lang::Lang::En, page), page())
    });
    // The printer has a thread of its own, which is in the language of the program.
    lang::with(lang::Lang::En, || cx.simulate_keystrokes("ctrl-e ctrl-p"));
    cx.run_until_parked();
    let printed = PAGE.lock().unwrap();
    assert!(*printed == english && *printed != chinese);
}
