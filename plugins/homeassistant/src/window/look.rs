//! Pictures of the window, for looking at it: drawn by the graphics card as they would be in the panel, and never on the screen.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use ft_plugin_guest::core::ui::Event;
use gpui::prelude::*;
use gpui::{AnyWindowHandle, Application, AsyncApp, QuitMode, WindowHandle};
use own_window::hosted::{self, LARGE};

use super::*;
use crate::house::{self, House};
use crate::kept::tests::Temporary;
use crate::link::tests::quick;
use crate::login::Seen;
use crate::sign_in::tests::ways;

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

struct Look {
    window: WindowHandle<Board>,
    folder: PathBuf,
}

impl Look {
    async fn new(begin: Begin, folder: PathBuf, cx: &mut AsyncApp) -> Look {
        let window = cx.update(|cx| {
            cx.open_window(hosted::options(LARGE, cx), |window, cx| {
                let stand = hosted::stand(window, cx);
                assert!(stand.is_some());
                let place = Place {
                    window: None,
                    stand,
                };
                window.resize(gpui::size(gpui::px(LARGE.0), gpui::px(LARGE.1)));
                cx.new(|cx| Board::new(begin, place, cx))
            })
        });
        let window = window.await.unwrap();
        // Without a frame it has got a little more than it was to have.
        let fits = window.update(cx, |_, window, _| {
            let (has, px) = (window.viewport_size(), gpui::px);
            window.resize(gpui::size(
                px(LARGE.0 * 2.) - has.width,
                px(LARGE.1 * 2.) - has.height,
            ));
        });
        fits.unwrap();
        Look { window, folder }
    }

    async fn wait(&self, millis: u64, cx: &mut AsyncApp) {
        let wait = Duration::from_millis(millis);
        cx.background_executor().timer(wait).await;
    }

    fn draw(&self, into: Option<PathBuf>, cx: &mut AsyncApp) {
        let drawn = AnyWindowHandle::from(self.window).update(cx, |_, window, cx| {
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
    }

    /// In both sets of colours.
    async fn shoot(&self, name: &str, cx: &mut AsyncApp) {
        for (dark, theme) in [(false, "light"), (true, "dark")] {
            theme::set_dark(dark);
            self.draw(None, cx);
            self.wait(260, cx).await;
            self.draw(Some(self.folder.join(format!("{name}-{theme}.png"))), cx);
        }
    }

    async fn shows(
        &self,
        name: &str,
        how: impl FnOnce(&mut Board, &mut gpui::Context<Board>),
        cx: &mut AsyncApp,
    ) {
        let _ = self.window.update(cx, |board, _, cx| how(board, cx));
        self.shoot(name, cx).await;
    }
}

fn begin(house: Option<&House>, folder: &Temporary, seen: Vec<Seen>) -> Begin {
    Begin {
        folder: folder.0.clone(),
        remote: ft_plugin_guest::Host::default().remote(),
        tools: Tools {
            ways: ways(seen, None).0,
            let_go: Arc::new(|| Arc::new(AtomicBool::new(true))),
            patience: quick(),
        },
        line: house.map(|h| Line::new(h.account(), quick(), Bell::default())),
    }
}

async fn all(folder: PathBuf, cx: &mut AsyncApp) {
    let (house, kept) = (house::furnished(), Temporary::new());
    let look = Look::new(begin(Some(&house), &kept, Vec::new()), folder.clone(), cx).await;
    look.wait(600, cx).await;
    look.shoot("room", cx).await;
    look.shows(
        "picked",
        |b, cx| {
            for name in ["enter", "down", "right"] {
                b.event(key(name), cx);
            }
        },
        cx,
    )
    .await;
    look.shows(
        "light",
        |b, cx| {
            b.event(key("tab"), cx);
        },
        cx,
    )
    .await;
    let open =
        |id: &'static str| move |b: &mut Board, _: &mut gpui::Context<Board>| b.open(id, false);
    look.shows("climate", open("climate.living"), cx).await;
    look.shows("cover", open("cover.curtain"), cx).await;
    look.shows("media", open("media_player.speaker"), cx).await;
    look.shows("find", |b, cx| b.typed(lang::tr!("灯", "light"), cx), cx)
        .await;
    look.shows(
        "none",
        |b, cx| b.typed(lang::tr!("把灯都关了", "turn everything off"), cx),
        cx,
    )
    .await;
    look.shows(
        "sure",
        |b, cx| {
            b.typed(lang::tr!("大门", "front door"), cx);
            b.event(key("enter"), cx);
        },
        cx,
    )
    .await;
    look.shows(
        "favorites",
        |b, cx| {
            b.typed("", cx);
            for id in ["light.main", "climate.living", "sensor.living_t"] {
                b.favor(id, cx);
            }
            b.go(board::At::Favorites, cx);
        },
        cx,
    )
    .await;
    look.shows("sensors", |b, cx| b.go(board::At::Sensors, cx), cx)
        .await;
    look.shows("started", |b, cx| b.go(board::At::Started, cx), cx)
        .await;
    look.shows("all", |b, cx| b.go(board::At::All, cx), cx)
        .await;
    look.shows("menu", |b, _| b.menu = true, cx).await;
    let seen = vec![Seen {
        name: lang::tr!("我的家", "My Home").into(),
        address: crate::address::Address::read("192.168.1.10").unwrap(),
    }];
    let look = Look::new(begin(None, &kept, seen), folder, cx).await;
    look.wait(100, cx).await;
    look.shoot("sign-in", cx).await;
    look.shows("sign-in-typed", |b, cx| b.typed("ha.example.com", cx), cx)
        .await;
    look.shows(
        "sign-in-waits",
        |b, _| b.sign_in.to(house.address.clone()),
        cx,
    )
    .await;
}

#[test]
#[ignore = "writes pictures to the folder in FT_LOOK"]
fn pictures() {
    lang::inherit();
    let folder = PathBuf::from(std::env::var_os("FT_LOOK").expect("FT_LOOK is a folder"));
    let platform = gpui_platform_windows::WindowsPlatform::new(false).unwrap();
    Application::with_platform(Rc::new(platform))
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            cx.spawn(async move |cx| {
                all(folder, cx).await;
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
}
