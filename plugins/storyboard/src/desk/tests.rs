//! A person at a window that is not on the screen.

use std::fs;

use gpui::{Entity, Image, ImageFormat, Modifiers, MouseButton, TestAppContext, VisualTestContext};
use serde_json::json;

use super::*;
use crate::file::tests::{png, Folder};
use crate::ink::Layers;
use crate::pen::Touch;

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

/// Where something in the n-th cell of the page is in the window: parts of its size from its corner.
fn spot(desk: &Entity<Desk>, n: usize, (x, y): (f32, f32), cx: Cx) -> Point<Pixels> {
    desk.update(cx, |d, _| {
        let cell = Sheet::new(&d.board, d.page).cells[n];
        let (v, o) = (d.view, d.bounds.origin);
        point(
            o.x + px(v.x + (cell.x + cell.w * x) * v.k),
            o.y + px(v.y + (cell.y + cell.h * y) * v.k),
        )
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
    draw(&desk, 1, &WAVE, Modifiers::none(), cx);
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
    draw(&desk, 1, &WAVE, Modifiers::none(), cx);
    cx.simulate_keystrokes("2 e");
    draw(&desk, 1, &[(0.2, 0.5), (0.8, 0.5)], Modifiers::none(), cx);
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
    for key in ["a", "s", "r"] {
        cx.simulate_keystrokes(key);
        draw(&desk, 0, &WAVE, Modifiers::none(), cx);
        draw(
            &desk,
            0,
            &[(0.5, 0.5), (0.501, 0.501)],
            Modifiers::none(),
            cx,
        );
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
    let outside = desk.update(cx, |d, _| d.bounds.origin + point(px(2.), px(2.)));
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
                let rest = line[1..].iter().zip([0.3, 0.6, 0.9, 0.2]);
                let rest: Vec<_> = rest.map(|(at, p)| Pen::Move(touch(*at, p))).collect();
                d.pen(&rest, window, cx);
                d.pen(&[Pen::Up], window, cx);
                assert!(d.heard && d.live.is_none());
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
    assert_eq!(pressures, [0.1, 0.3, 0.6, 0.9, 0.2]);
    assert!(!ink.erase && erased.erase);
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
        cx.simulate_mouse_move(*at, None, Modifiers::none());
        cx.simulate_mouse_up(*at, MouseButton::Left, Modifiers::none());
    }
    assert!(marks(&desk, 0, cx).is_empty(), "it still touches");
    cx.update(|window, cx| desk.update(cx, |d, cx| d.pen(&[Pen::Up], window, cx)));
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
    draw(&desk, 0, &WAVE, Modifiers::none(), cx);
    cx.executor().advance_clock(SAVE);
    cx.run_until_parked();
    let files = file::list(&boards);
    assert_eq!(files.len(), 1);
    assert_eq!(file::open(&files[0]).unwrap().used(), 1);
    draw(&desk, 2, &WAVE, Modifiers::none(), cx);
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
    draw(&desk, 0, &WAVE, Modifiers::none(), cx);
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
    draw(&desk, 0, &WAVE, Modifiers::none(), cx);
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

#[gpui::test]
fn copies_are_pictures_of_the_page_and_of_the_cell(cx: &mut TestAppContext) {
    let folder = Folder::new("copy");
    let (desk, cx) = open(&folder, cx);
    draw(&desk, 0, &WAVE, Modifiers::none(), cx);
    let mut size = |keys: &str| {
        cx.simulate_keystrokes(keys);
        cx.run_until_parked();
        let item = cx.read_from_clipboard().expect("a copy");
        let Some(ClipboardEntry::Image(image)) = item.entries().first() else {
            panic!("no picture");
        };
        image::load_from_memory(&image.bytes)
            .unwrap()
            .into_rgb8()
            .dimensions()
    };
    assert_eq!(size("ctrl-shift-c"), (1920, 1080));
    let sheet = Sheet::new(&Board::default(), 0);
    let page = ((sheet.w * 2.).round() as u32, (sheet.h * 2.).round() as u32);
    assert_eq!(size("ctrl-c"), page);
}

#[gpui::test]
fn a_picture_is_put_under_the_drawing(cx: &mut TestAppContext) {
    let folder = Folder::new("reference");
    let (desk, cx) = open(&folder, cx);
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
        assert!(d.board.shot(1).blank());
    });
    let file = folder.0.join("a.png");
    fs::write(&file, png(20, 20)).unwrap();
    let at = spot(&desk, 3, (0.5, 0.5), cx);
    let paths = ExternalPaths([file].into_iter().collect());
    desk.update(cx, |d, cx| d.dropped(&paths, at, cx));
    cx.run_until_parked();
    desk.update(cx, |d, _| {
        assert!(d.board.shot(3).first.reference.is_some());
        assert_eq!(d.slot.shot, 3);
    });
}

#[gpui::test]
fn keys_go_from_cell_to_cell_and_near_and_far(cx: &mut TestAppContext) {
    let folder = Folder::new("keys");
    let (desk, cx) = open(&folder, cx);
    let where_ = |cx: Cx| desk.update(cx, |d, _| (d.slot.shot, d.page, d.alone));
    cx.simulate_keystrokes("tab tab shift-tab f");
    cx.run_until_parked();
    assert_eq!(where_(cx), (1, 0, true));
    let near = desk.update(cx, |d, _| d.view.k);
    // The next page is there once this one is used.
    cx.simulate_keystrokes("0 pagedown");
    assert_eq!(where_(cx), (1, 0, false));
    cx.run_until_parked();
    assert!(desk.update(cx, |d, _| d.view.k) < near);
    draw(&desk, 4, &WAVE, Modifiers::none(), cx);
    cx.simulate_keystrokes("tab");
    assert_eq!(where_(cx), (5, 1, false));
    cx.simulate_keystrokes("pagedown");
    assert_eq!(where_(cx), (5, 1, false));
    cx.simulate_keystrokes("pageup shift-tab");
    assert_eq!(where_(cx), (0, 0, false));
    // What a step takes back is seen.
    cx.simulate_keystrokes("pagedown ctrl-z");
    assert_eq!(where_(cx), (4, 0, false));
}

#[gpui::test]
fn another_layout_shows_the_same_shots(cx: &mut TestAppContext) {
    let folder = Folder::new("layouts");
    let (desk, cx) = open(&folder, cx);
    draw(&desk, 3, &WAVE, Modifiers::none(), cx);
    for (layout, ..) in [
        Layout::ALL[3],
        Layout::ALL[2],
        Layout::ALL[1],
        Layout::ALL[0],
    ] {
        desk.update(cx, |d, cx| d.set_layout(layout, cx));
        cx.run_until_parked();
        desk.update(cx, |d, _| {
            assert_eq!(
                d.slot,
                Slot {
                    shot: 3,
                    last: false
                }
            );
            assert!(d.area(d.slot).is_some(), "{layout:?}");
        });
        assert_shown(
            &desk,
            Slot {
                shot: 3,
                last: false,
            },
            cx,
        );
    }
    desk.update(cx, |d, cx| d.set_layout(Layout::Pairs, cx));
    cx.simulate_keystrokes("tab");
    cx.run_until_parked();
    assert_eq!(desk.update(cx, |d, _| d.title()), "镜头 4 尾帧");
    draw(&desk, 3, &WAVE, Modifiers::none(), cx);
    desk.update(cx, |d, cx| {
        assert_eq!(d.board.shot(3).last.marks.len(), 1);
        d.set_ratio(1, cx);
    });
    cx.run_until_parked();
    assert_shown(
        &desk,
        Slot {
            shot: 3,
            last: true,
        },
        cx,
    );
}

#[gpui::test]
fn the_page_is_held_with_the_space_bar_and_grows_at_the_mouse(cx: &mut TestAppContext) {
    let folder = Folder::new("view");
    let (desk, cx) = open(&folder, cx);
    let view = |cx: Cx| desk.update(cx, |d, _| d.view);
    let before = view(cx);
    let at = spot(&desk, 0, (0.5, 0.5), cx);
    cx.update(|window, cx| {
        desk.update(cx, |d, cx| {
            let on = d.on_page(at);
            d.zoom(at, 1.5, cx);
            let now = d.on_page(at);
            assert!((on.0 - now.0).abs() < 0.1 && (on.1 - now.1).abs() < 0.1);
            d.space = true;
            window.refresh();
        });
    });
    cx.run_until_parked();
    let zoomed = view(cx);
    assert!((zoomed.k / before.k - 1.5).abs() < 0.001);
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(
        at + point(px(30.), px(-9.)),
        MouseButton::Left,
        Modifiers::none(),
    );
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    let held = view(cx);
    assert_eq!((held.x - zoomed.x, held.y - zoomed.y), (30., -9.));
    assert!(marks(&desk, 0, cx).is_empty());
}
