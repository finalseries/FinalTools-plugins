use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use gpui::{
    bounds, point, px, size, Entity, Modifiers, MouseButton, ScrollDelta, ScrollEvent,
    TestAppContext, VisualTestContext,
};

use super::card::{self, Card};
use super::pick::Pick;
use super::*;

type Said = Rc<RefCell<Vec<Option<To>>>>;

fn files(names: &[&str]) -> Vec<PathBuf> {
    names
        .iter()
        .map(|n| format!("Z:/none/{n}").into())
        .collect()
}

/// Each dot says where it is.
fn dots(wide: u32, high: u32) -> Dots {
    let rgba = (0..high).flat_map(|y| (0..wide).flat_map(move |x| [x as u8, y as u8, 9, 255]));
    Dots {
        size: (wide, high),
        rgba: rgba.collect(),
    }
}

fn card<'a>(
    ask: Ask,
    names: &[&str],
    cx: &'a mut TestAppContext,
) -> (Entity<Card>, Said, &'a mut VisualTestContext) {
    let said = Said::default();
    let to = said.clone();
    let files = files(names);
    let (card, cx) = cx.add_window_view(move |window, cx| {
        let done = Rc::new(move |what| to.borrow_mut().push(what));
        Card::new(ask, &files, done, window, cx)
    });
    cx.simulate_resize(card::size(ask));
    cx.run_until_parked();
    (card, said, cx)
}

fn press(id: &'static str, cx: &mut VisualTestContext) {
    let at = cx.debug_bounds(id).expect(id).center();
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
}

#[gpui::test]
fn the_next_key_writes_another_number_and_enter_does_it(cx: &mut TestAppContext) {
    let (_, said, cx) = card(Ask::Size, &["a.jpg"], cx);
    cx.simulate_input("35");
    cx.simulate_keystrokes("enter");
    assert_eq!(said.take(), [Some(To::Scaled(35))]);
    // What makes no sense is not done, by no way.
    cx.simulate_keystrokes("backspace backspace enter");
    press("yes", cx);
    assert_eq!(said.take(), []);
    cx.simulate_keystrokes("escape");
    press("no", cx);
    assert_eq!(said.take(), [None, None]);
}

#[gpui::test]
fn a_film_that_cannot_be_read_yet_is_not_waited_for(cx: &mut TestAppContext) {
    let (card, said, cx) = card(Ask::Size, &["a.mp4"], cx);
    press("by-sides", cx);
    cx.simulate_keystrokes("enter");
    assert_eq!(said.take(), []);
    card.update(cx, |card, cx| card.unknown(cx));
    assert_eq!(said.take(), [Some(To::Sized(1920, 1080, false))]);
    let (_, said, cx) = self::card(Ask::Bytes, &["a.mp4", "b.mov"], cx);
    cx.simulate_keystrokes("enter");
    assert_eq!(said.take(), [Some(To::Smaller(Some(20 << 10)))]);
}

#[gpui::test]
fn one_side_goes_with_the_other(cx: &mut TestAppContext) {
    let (card, said, cx) = card(Ask::Size, &["a.jpg"], cx);
    press("by-sides", cx);
    card.update(cx, |card, cx| card.seen((4000, 3000), &dots(8, 6), cx));
    cx.simulate_keystrokes("enter");
    assert_eq!(said.take(), [Some(To::Sized(1920, 1440, true))]);
    cx.simulate_input("800");
    cx.simulate_keystrokes("enter");
    assert_eq!(said.take(), [Some(To::Sized(800, 600, true))]);
    cx.simulate_keystrokes("tab");
    cx.simulate_input("300");
    cx.simulate_keystrokes("enter up enter");
    let made = [(400, 300), (401, 301)].map(|(w, h)| Some(To::Sized(w, h, true)));
    assert_eq!(said.take(), made);
}

/// A large picture takes a moment to read, and a hand may be faster.
#[gpui::test]
fn what_was_written_before_the_picture_was_read_stays(cx: &mut TestAppContext) {
    let (card, said, cx) = card(Ask::Size, &["a.jpg"], cx);
    press("by-sides", cx);
    cx.simulate_input("800");
    card.update(cx, |card, cx| card.seen((4000, 3000), &dots(8, 6), cx));
    cx.simulate_keystrokes("enter");
    assert_eq!(said.take(), [Some(To::Sized(800, 600, true))]);
}

#[gpui::test]
fn the_side_that_was_written_is_the_one_that_stays(cx: &mut TestAppContext) {
    let (card, said, cx) = card(Ask::Size, &["a.jpg"], cx);
    press("by-sides", cx);
    cx.simulate_keystrokes("tab");
    cx.simulate_input("300");
    card.update(cx, |card, cx| card.seen((4000, 3000), &dots(8, 6), cx));
    cx.simulate_keystrokes("enter");
    assert_eq!(said.take(), [Some(To::Sized(400, 300, true))]);
}

/// Whether it is to be larger is not known before.
#[gpui::test]
fn an_enter_before_the_picture_was_read_is_done_after_it(cx: &mut TestAppContext) {
    let (card, said, cx) = card(Ask::Size, &["a.jpg"], cx);
    press("by-sides", cx);
    cx.simulate_input("1600");
    cx.simulate_keystrokes("enter");
    assert_eq!(said.take(), []);
    card.update(cx, |card, cx| card.seen((800, 600), &dots(8, 6), cx));
    assert_eq!(said.take(), [Some(To::Sized(1600, 1200, true))]);
}

#[gpui::test]
fn a_picture_that_cannot_be_read_has_no_sides(cx: &mut TestAppContext) {
    let (card, said, cx) = card(Ask::Size, &["a.jpg"], cx);
    press("by-sides", cx);
    cx.simulate_keystrokes("enter");
    card.update(cx, |card, cx| {
        card.unseen(Spoken::of(|| "读不了".into()), cx)
    });
    cx.simulate_keystrokes("enter");
    assert_eq!(said.take(), []);
}

#[gpui::test]
fn several_fit_into_a_size_and_have_no_shape_in_common(cx: &mut TestAppContext) {
    let (card, said, cx) = card(Ask::Size, &["a.jpg", "b.png"], cx);
    press("by-sides", cx);
    card.update(cx, |card, cx| card.seen((4000, 3000), &dots(8, 6), cx));
    cx.simulate_input("1000");
    cx.simulate_keystrokes("enter");
    assert_eq!(said.take(), [Some(To::Sized(1000, 1080, false))]);
}

#[gpui::test]
fn the_line_is_pulled_from_one_to_a_hundred(cx: &mut TestAppContext) {
    let (_, said, cx) = card(Ask::Size, &["a.jpg"], cx);
    let track = cx.debug_bounds("percent").unwrap();
    let (none, button) = (Modifiers::default(), MouseButton::Left);
    let at = |part: f32| point(track.left() + track.size.width * part, track.center().y);
    for (part, percent) in [(0.5, 51), (0.001, 1)] {
        cx.simulate_mouse_down(at(0.9), button, none);
        cx.simulate_mouse_move(at(part), button, none);
        cx.simulate_mouse_up(at(part), button, none);
        cx.simulate_keystrokes("enter");
        assert_eq!(said.take(), [Some(To::Scaled(percent))]);
    }
}

/// Regression: the fields were called what they were as the card was made.
#[gpui::test]
fn in_another_language_the_number_stays_chosen(cx: &mut TestAppContext) {
    let (card, said, cx) = card(Ask::Size, &["a.jpg"], cx);
    cx.simulate_input("45");
    card.update(cx, |card, cx| {
        lang::with(lang::Lang::En, || card.reword(cx))
    });
    cx.simulate_keystrokes("enter");
    assert_eq!(said.take(), [Some(To::Scaled(45))]);
    cx.simulate_keystrokes("ctrl-a");
    card.update(cx, |card, cx| card.reword(cx));
    cx.simulate_input("7");
    cx.simulate_keystrokes("enter");
    assert_eq!(said.take(), [Some(To::Scaled(7))]);
}

#[gpui::test]
fn a_limit_may_be_a_part_of_a_megabyte(cx: &mut TestAppContext) {
    let (_, said, cx) = card(Ask::Bytes, &["a.jpg"], cx);
    cx.simulate_keystrokes("enter");
    cx.simulate_input("1.5");
    cx.simulate_keystrokes("enter");
    let made = [2048, 1536].map(|most| Some(To::Smaller(Some(most))));
    assert_eq!(said.take(), made);
}

fn pick(seen: Dots, cx: &mut TestAppContext) -> (Entity<Pick>, &mut VisualTestContext) {
    let (pick, cx) =
        cx.add_window_view(|window, cx| Pick::new("a.png".into(), Rc::new(|| ()), window, cx));
    cx.simulate_resize(size(px(pick::WIDE), px(pick::HIGH)));
    pick.update(cx, |pick, cx| pick.seen(Ok(seen), cx));
    cx.run_until_parked();
    (pick, cx)
}

fn copied(cx: &mut VisualTestContext) -> String {
    let held = cx.read_from_clipboard().and_then(|held| held.text());
    held.unwrap_or_default()
}

#[gpui::test]
fn a_press_copies_the_dot_it_is_on(cx: &mut TestAppContext) {
    let (_, cx) = pick(dots(20, 10), cx);
    let middle = cx.debug_bounds("picture").unwrap().center();
    // The tenth dot and the fifth begin in the middle, and each is as large as all of them fit.
    cx.simulate_click(middle + point(px(1.), px(1.)), Modifiers::default());
    assert_eq!(copied(cx), "#0A0509");
    cx.simulate_click(middle - point(px(1.), px(1.)), Modifiers::default());
    assert_eq!(copied(cx), "#090409");
    press("rgb", cx);
    assert_eq!(copied(cx), "9, 4, 9");
    cx.simulate_keystrokes("right down right enter");
    assert_eq!(copied(cx), "#0B0509");
    cx.simulate_keystrokes("shift-right shift-down shift-right enter");
    assert_eq!(copied(cx), "#130909", "not beside the picture");
}

#[gpui::test]
fn the_picture_is_larger_around_the_pointer_and_can_be_pulled(cx: &mut TestAppContext) {
    let (_, cx) = pick(dots(200, 200), cx);
    let none = Modifiers::default();
    let room = cx.debug_bounds("picture").unwrap();
    let at = room.center() + point(px(41.), px(-29.));
    let roll = |by: f32, cx: &mut VisualTestContext| {
        cx.simulate_event(ScrollEvent {
            position: at,
            delta: ScrollDelta::Lines(point(0., by)),
            ..Default::default()
        });
    };
    // As long as there is room beside the picture, that stays in the middle.
    for _ in 0..5 {
        roll(3., cx);
    }
    cx.simulate_click(at, none);
    let was = copied(cx);
    for _ in 0..3 {
        roll(3., cx);
    }
    cx.simulate_click(at, none);
    assert_eq!(copied(cx), was);
    // Pulled, it goes along, and nothing is taken.
    cx.write_to_clipboard(gpui::ClipboardItem::new_string("none".into()));
    let to = at + point(px(120.), px(60.));
    cx.simulate_mouse_down(at, MouseButton::Left, none);
    cx.simulate_mouse_move(to, MouseButton::Left, none);
    cx.simulate_mouse_up(to, MouseButton::Left, none);
    assert_eq!(copied(cx), "none");
    cx.simulate_click(to, none);
    assert_eq!(copied(cx), was);
}

#[gpui::test]
fn beside_the_picture_nothing_is_taken(cx: &mut TestAppContext) {
    let (_, cx) = pick(dots(20, 10), cx);
    cx.write_to_clipboard(gpui::ClipboardItem::new_string("none".into()));
    let room = cx.debug_bounds("picture").unwrap();
    let above = point(room.center().x, room.top() + px(3.));
    cx.simulate_click(above, Modifiers::default());
    assert_eq!(copied(cx), "none");
}

/// Regression: the title stayed in the language the window was opened in.
#[gpui::test]
fn the_title_is_in_another_language_too(cx: &mut TestAppContext) {
    let (pick, cx) = pick(dots(4, 4), cx);
    for (lang, title) in [
        (lang::Lang::En, "a.png - Color Picker"),
        (lang::Lang::Zh, "a.png - 取色器"),
    ] {
        pick.update_in(cx, |pick, window, cx| {
            lang::with(lang, || pick.reword(window, cx));
        });
        assert_eq!(cx.window_title().as_deref(), Some(title));
    }
}

#[gpui::test]
fn what_cannot_be_seen_is_not_taken(cx: &mut TestAppContext) {
    let clear = Dots {
        size: (1, 1),
        rgba: vec![1, 2, 3, 0],
    };
    let (pick, cx) = pick(clear, cx);
    cx.write_to_clipboard(gpui::ClipboardItem::new_string("none".into()));
    press("picture", cx);
    press("hsl", cx);
    assert_eq!(copied(cx), "none");
    pick.update(cx, |pick, cx| {
        pick.seen(Err(Spoken::of(|| "读不了".into())), cx)
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    assert_eq!(copied(cx), "none");
}

#[test]
fn the_card_is_on_the_screen_wherever_the_pointer_is() {
    let room = bounds(point(px(-1920.), px(0.)), size(px(1920.), px(1040.)));
    let own = size(px(372.), px(319.));
    let around = px(36.);
    let at = |x: f32, y: f32| {
        let at = placed(point(px(x), px(y)), own, room, around);
        (f32::from(at.x), f32::from(at.y))
    };
    assert_eq!(at(-1000., 500.), (-1028., 472.));
    assert_eq!(at(-1920., 0.), (-1948., -28.));
    // Its edge, and not that of its shadow, is beside that of the screen.
    assert_eq!(at(-1., 1039.), (-344., 749.));
}

#[test]
fn a_number_in_the_menu_is_one_question_or_none() {
    for ask in [Ask::Size, Ask::Bytes, Ask::Colour] {
        assert_eq!(Ask::numbered(ask.number()), Some(ask));
        assert_eq!(crate::work::numbered(ask.number()), None);
    }
    assert_eq!(Ask::numbered(0), None);
}
