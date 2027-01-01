//! A person at cards that are not on the screen.

use std::cell::RefCell;

use gpui::{Modifiers, TestAppContext, VisualTestContext};

use super::*;
use crate::day::{Day, Moment};
use crate::scene::{Card, Of};

const AT: Moment = Moment {
    day: Day(20_000),
    minute: 900,
};

fn of(id: &str) -> Of {
    Of {
        id: id.into(),
        at: AT,
    }
}

fn card(id: &str) -> Card {
    Card {
        of: of(id),
        title: format!("第 {id} 件事，名字长一点，看看会不会换行，再长一点"),
        due: "今天 15:00".into(),
        tomorrow: "明天 15:00".into(),
    }
}

fn scene(ids: &[&str], more: usize) -> Scene {
    Scene {
        cards: ids.iter().map(|id| card(id)).collect(),
        more,
        last: Some(AT),
        ..Scene::default()
    }
}

fn press(cx: &mut VisualTestContext, card: &'static str, from_right: f32, from_bottom: f32) {
    let at = cx.debug_bounds(card).expect("the card");
    let corner = at.bottom_right();
    let to = gpui::point(corner.x - px(from_right), corner.y - px(from_bottom));
    cx.simulate_click(to, Modifiers::none());
    cx.run_until_parked();
}

#[gpui::test]
fn each_button_says_what_it_is_about(cx: &mut TestAppContext) {
    let heard = Rc::new(RefCell::new(Vec::new()));
    let to = heard.clone();
    let say: Say = Rc::new(move |act| to.borrow_mut().push(act));
    let (cards, cx) = cx.add_window_view(|_, _| Cards::new(scene(&["a", "b"], 0), say));
    cx.simulate_resize(size(px(card::WIDE), px(600.)));
    // They come in from the side.
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    let said = || std::mem::take(&mut *heard.borrow_mut());
    // From the right: done, tomorrow, later, over the edge and the padding.
    press(cx, "card-a", 60., 36.);
    assert_eq!(said(), [Act::Done(of("a"))]);
    press(cx, "card-b", 174., 36.);
    assert_eq!(said(), [Act::Tomorrow(of("b"))]);
    press(cx, "card-b", 290., 36.);
    assert_eq!(said(), [Act::Later(of("b"))]);
    let a = cx.debug_bounds("card-a").unwrap();
    press(cx, "card-a", 25., f32::from(a.size.height) - 27.);
    assert_eq!(said(), [Act::Close(of("a"))]);
    // One is seen to, and the other stays where it can be pressed.
    cards.update(cx, |c, cx| c.told(scene(&["b"], 3), cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("card-a").is_none());
    let b = cx.debug_bounds("card-b").unwrap().bottom_right();
    let all = gpui::point(b.x - px(50.), b.y + px(10. + 24.));
    cx.simulate_click(all, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(said(), [Act::CloseAll(AT)]);
}

/// `FT_LOOK=<folder> cargo test -p todo --lib -- --ignored pictures`: drawn by the graphics card, and never on the screen.
#[test]
#[ignore = "writes pictures to the folder in FT_LOOK"]
fn pictures() {
    let folder =
        std::path::PathBuf::from(std::env::var_os("FT_LOOK").expect("FT_LOOK is a folder"));
    let card = |id: &str, title: &str, due: &str| Card {
        of: of(id),
        title: title.into(),
        due: due.into(),
        tomorrow: "明天 15:00".into(),
    };
    let one = vec![card("a", "项目周会", "今天 15:00")];
    let long =
        "把合同寄给上海的客户，顺便问一下上次那批货什么时候到，再确认发票抬头写的是哪一家公司";
    let many = vec![one[0].clone(), card("b", long, "昨天 18:00")];
    let platform = gpui_platform_windows::WindowsPlatform::new(false).unwrap();
    Application::with_platform(Rc::new(platform))
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            cx.spawn(async move |cx| {
                for (name, dark, cards, more, high) in [
                    ("one", false, one.clone(), 0, 190.),
                    ("one-dark", true, one, 0, 190.),
                    ("many", false, many.clone(), 3, 440.),
                    ("many-dark", true, many, 3, 440.),
                ] {
                    theme::set_dark(dark);
                    let scene = Scene {
                        cards,
                        more,
                        dark,
                        ..Scene::default()
                    };
                    let options = WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(Bounds {
                            origin: gpui::point(px(0.), px(0.)),
                            size: size(px(card::WIDE), px(high)),
                        })),
                        titlebar: None,
                        focus: false,
                        show: false,
                        kind: WindowKind::PopUp,
                        window_background: WindowBackgroundAppearance::Transparent,
                        ..Default::default()
                    };
                    let window = cx.update(|cx| {
                        cx.open_window(options, |_, cx| {
                            cx.new(|_| Cards::new(scene, Rc::new(|_| {})))
                        })
                    });
                    let window = gpui::AnyWindowHandle::from(window.await.unwrap());
                    // They come in from the side.
                    for (wait, last) in [(10, false), (900, false), (200, true)] {
                        let wait = std::time::Duration::from_millis(wait);
                        cx.background_executor().timer(wait).await;
                        let drawn = window.update(cx, |_, window, cx| {
                            window.refresh();
                            window.draw(cx).clear(cx);
                            if last {
                                let to = folder.join(format!("{name}.png"));
                                window.render_to_image().unwrap().save(to).unwrap();
                                window.remove_window();
                            }
                        });
                        drawn.unwrap();
                    }
                }
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
}
