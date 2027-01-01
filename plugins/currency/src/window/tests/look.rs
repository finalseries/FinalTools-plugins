//! Pictures of the window, to be looked at: drawn by the graphics card as they would be in the panel, and never on the screen.

use std::rc::Rc;
use std::time::Duration;

use ft_plugin_guest::sent;
use gpui::prelude::*;
use gpui::{AnyWindowHandle, Application, Context, QuitMode};
use own_window::hosted;

use super::*;
use crate::window::theme;

/// Days that go up and down, with a line for each of the usual ones.
fn lively(url: &str) -> Vec<u8> {
    let now = [
        ("CNY", 6.6973),
        ("EUR", 0.8512),
        ("JPY", 161.82),
        ("HKD", 7.7812),
        ("GBP", 0.7421),
        ("TWD", 31.52),
        ("THB", 32.6),
        ("CAD", 1.3684),
        ("AUD", 1.5021),
    ];
    if url.contains("coingecko") {
        let (btc, eth, sol) = (("BTC", 87_412.0), ("ETH", 2_931.5), ("SOL", 122.4));
        let all = coins(&[btc, eth, sol, ("BNB", 842.1), ("XRP", 1.862)]);
        let mut all: Vec<serde_json::Value> = serde_json::from_slice(&all).unwrap();
        // The week ends at the price there is now.
        for coin in &mut all {
            for price in coin["sparkline_in_7d"]["price"].as_array_mut().unwrap() {
                *price = (price.as_f64().unwrap() / 0.93).into();
            }
        }
        return serde_json::Value::from(all).to_string().into_bytes();
    }
    if !url.contains("from=") {
        return rates(&now, "2026-12-24");
    }
    let days = (0..30).flat_map(|day| {
        let (month, date) = if day < 6 {
            (11, day + 25)
        } else {
            (12, day - 5)
        };
        now.iter().enumerate().map(move |(i, (code, rate))| {
            let t = f64::from(day) / 4.0 + i as f64 * 1.7;
            let away = 0.006 * (t.sin() + 0.5 * (t * 2.7).sin()) + 0.0004 * f64::from(29 - day);
            serde_json::json!({
                "date": format!("2026-{month}-{date:02}"), "base": "USD", "quote": code,
                "rate": rate * (1.0 + away),
            })
        })
    });
    serde_json::Value::from(days.collect::<Vec<_>>())
        .to_string()
        .into_bytes()
}

/// `CURRENCY_LOOK=<folder> cargo test -p currency --lib -- --ignored look`
/// In English, with `FT_PLUGIN_LANGUAGE=en`, it is the computer of somebody in the United Kingdom.
#[test]
#[ignore = "draws with the graphics card"]
fn look() {
    lang::inherit();
    let folder = std::path::PathBuf::from(std::env::var("CURRENCY_LOOK").expect("a folder"));
    let platform = gpui_platform_windows::WindowsPlatform::new(false).expect("a screen");
    let app = Application::with_platform(Rc::new(platform)).with_quit_mode(QuitMode::Explicit);
    app.run(move |cx| {
        cx.spawn(async move |cx| {
            let (mut fake, own) = (Fake::new(), Temporary::new());
            if lang::current() == lang::Lang::En {
                fake.region = Some("GBP");
            }
            let begin = fake.begin(&own, None);
            let window = cx.update(|cx| {
                cx.open_window(hosted::options(hosted::LARGE, cx), |window, cx| {
                    // As it is in the panel, but for the ground.
                    assert!(hosted::stand(window, cx).is_some());
                    let (wide, high) = hosted::LARGE;
                    window.resize(gpui::size(gpui::px(wide), gpui::px(high)));
                    cx.new(|cx| Board::new(begin, None, cx))
                })
            });
            let window = window.await.unwrap();
            // Without a frame it has got a little more than it was to have.
            let fits = window.update(cx, |_, window, _| {
                let (has, px, (wide, high)) = (window.viewport_size(), gpui::px, hosted::LARGE);
                window.resize(gpui::size(
                    px(wide * 2.) - has.width,
                    px(high * 2.) - has.height,
                ));
            });
            fits.unwrap();
            loop {
                let asked: Vec<_> = sent().into_iter().filter_map(|(m, _)| wants(m)).collect();
                if asked.is_empty() {
                    break;
                }
                for (request, url) in asked {
                    let answer = |board: &mut Board, cx: &mut Context<Board>| {
                        board.answered(request, &ok(), &lively(&url), cx);
                    };
                    window.update(cx, |b, _, cx| answer(b, cx)).unwrap();
                }
            }
            type Do = fn(&mut Board, &mut Context<Board>);
            let scenes: [(&str, bool, Do); 8] = [
                ("first", false, |_, _| ()),
                ("first-dark", true, |_, _| ()),
                ("amount", false, |b, cx| b.typed("100 usd", cx)),
                ("trend", false, |b, cx| {
                    b.typed("500 eur", cx);
                    b.pinned = Some(17);
                }),
                ("word", false, |b, cx| {
                    b.typed(lang::tr!("12800.5 澳", "12800.5 aus"), cx)
                }),
                ("coin", true, |b, cx| {
                    b.typed("0.5 btc", cx);
                    b.pinned = Some(120);
                }),
                ("unclear", false, |b, cx| {
                    b.typed(lang::tr!("香蕉", "banana"), cx)
                }),
                ("edit", false, |b, cx| {
                    b.typed("", cx);
                    let key = "e".into();
                    let (alt, shift, win, held) = Default::default();
                    let event = Event::Key {
                        key,
                        ctrl: true,
                        alt,
                        shift,
                        win,
                        held,
                    };
                    b.event(&event, cx);
                }),
            ];
            let draw = |into: Option<std::path::PathBuf>, cx: &mut gpui::AsyncApp| {
                let drawn = AnyWindowHandle::from(window).update(cx, |_, window, cx| {
                    // Not under the mouse, wherever that is by now.
                    let away = gpui::MouseMoveEvent {
                        position: gpui::point(gpui::px(-50.), gpui::px(-50.)),
                        pressed_button: None,
                        modifiers: Default::default(),
                    };
                    window.dispatch_event(gpui::PlatformInput::MouseMove(away), cx);
                    window.refresh();
                    window.draw(cx).clear(cx);
                    if let Some(into) = into {
                        window.render_to_image().unwrap().save(into).unwrap();
                    }
                });
                drawn.unwrap();
            };
            for (name, dark, how) in scenes {
                theme::set_dark(dark);
                window.update(cx, |b, _, cx| how(b, cx)).unwrap();
                draw(None, cx);
                cx.background_executor()
                    .timer(Duration::from_millis(500))
                    .await;
                draw(Some(folder.join(format!("look-{name}.png"))), cx);
            }
            let _ = window.update(cx, |_, window, _| window.remove_window());
            cx.background_executor()
                .timer(Duration::from_millis(400))
                .await;
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
}
