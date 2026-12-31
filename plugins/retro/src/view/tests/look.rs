//! Pictures of the window, for looking at it: drawn by the graphics card as they would be in the panel, and never on the screen.
//! `FT_GAMES` is a folder with games, for none are in this repository. Without it, those of an EmuDeck in
//! `FT_DECK`; without both, the page about EmuDeck.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use ft_plugin_guest::core::ui::Event;
use gpui::prelude::*;
use gpui::{AnyWindowHandle, Application, AsyncApp, Context, QuitMode, WindowHandle};
use own_window::hosted;

use super::super::{theme, Begin, Board};
use crate::kept::tests::Temporary;
use crate::view::parts::Icons;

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

/// What a FinalTools with a line of its own under the panel leaves.
const LARGE: (f32, f32) = (980., 552.);

struct Look {
    window: WindowHandle<Board>,
    folder: PathBuf,
}

impl Look {
    async fn new(kept: &Temporary, folder: PathBuf, cx: &mut AsyncApp) -> Look {
        let begin = Begin {
            folder: kept.0.clone(),
            remote: ft_plugin_guest::Host::default().remote(),
            emudeck: std::env::var_os("FT_DECK").and_then(|deck| {
                crate::find::EmuDeck::find(|name| (name == "APPDATA").then(|| (&deck).into()))
            }),
            test: true,
        };
        let window = cx.update(|cx| {
            cx.open_window(hosted::options(LARGE, cx), |window, cx| {
                let stand = hosted::stand(window, cx);
                window.resize(gpui::size(gpui::px(LARGE.0), gpui::px(LARGE.1)));
                cx.new(|cx| Board::new(begin, stand, cx))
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

    /// Until no cover has come for a while.
    async fn covers(&self, games: &Path, cx: &mut AsyncApp) {
        let (mut had, mut still) = (0, 0);
        for _ in 0..60 {
            self.wait(1000, cx).await;
            let made = std::fs::read_dir(games).map_or(0, |all| {
                all.flatten()
                    .filter(|game| game.path().join("cover.png").exists())
                    .count()
            });
            still = if made == had { still + 1 } else { 0 };
            had = made;
            if had > 0 && still == 5 {
                break;
            }
        }
        println!("covers: {had}");
    }

    fn draw(&self, into: Option<PathBuf>, cx: &mut AsyncApp) -> Duration {
        let mut took = Duration::ZERO;
        let drawn = AnyWindowHandle::from(self.window).update(cx, |_, window, cx| {
            let began = std::time::Instant::now();
            window.refresh();
            window.draw(cx).clear(cx);
            took = began.elapsed();
            if let Some(into) = into {
                window.render_to_image().unwrap().save(into).unwrap();
            }
        });
        drawn.unwrap();
        took
    }

    /// Lets what moves come to rest, a picture of the window at a time.
    async fn settle(&self, cx: &mut AsyncApp) {
        for _ in 0..70 {
            self.draw(None, cx);
            self.wait(12, cx).await;
        }
    }

    async fn shoot(&self, name: &str, cx: &mut AsyncApp) {
        self.settle(cx).await;
        for (dark, theme) in [(false, "light"), (true, "dark")] {
            theme::set_dark(dark);
            self.draw(None, cx);
            let into = self.folder.join(format!("{name}-{theme}.png"));
            self.draw(Some(into), cx);
        }
    }

    async fn shows(
        &self,
        name: &str,
        how: impl FnOnce(&mut Board, &mut Context<Board>),
        cx: &mut AsyncApp,
    ) {
        self.window
            .update(cx, |board, _, cx| how(board, cx))
            .unwrap();
        self.shoot(name, cx).await;
    }
}

async fn all(folder: PathBuf, games: PathBuf, cx: &mut AsyncApp) {
    let kept = Temporary::new();
    let look = Look::new(&kept, folder.clone(), cx).await;
    look.wait(300, cx).await;
    look.shoot("first", cx).await;
    look.window
        .update(cx, |b, _, cx| b.add(vec![games], cx))
        .unwrap();
    look.wait(100, cx).await;
    look.shoot("wall-new", cx).await;
    look.covers(&kept.0.join("games"), cx).await;
    look.shoot("wall", cx).await;
    look.shows("wall-moved", |b, cx| b.event(&key("right"), cx), cx)
        .await;
    look.shows("wall-near", |b, cx| b.zoom(1.35, cx), cx).await;
    look.shows("wall-far", |b, cx| b.zoom(0.4, cx), cx).await;
    look.shows(
        "menu",
        |b, cx| {
            b.zoom(1., cx);
            b.menu = true;
        },
        cx,
    )
    .await;
    look.shows(
        "results",
        |b, cx| {
            b.menu = false;
            b.typed("b", cx);
        },
        cx,
    )
    .await;
    look.shows("none", |b, cx| b.typed("没有的", cx), cx).await;
    look.window
        .update(cx, |b, _, cx| {
            b.typed("", cx);
            b.event(&key("enter"), cx);
        })
        .unwrap();
    for n in 0..4 {
        look.wait(90, cx).await;
        let into = look.folder.join(format!("grows-{n}.png"));
        look.draw(Some(into), cx);
    }
    // For as long as it takes to have something to go back to.
    let mut longest = Duration::ZERO;
    let mut sum = Duration::ZERO;
    for _ in 0..700 {
        let took = look.draw(None, cx);
        longest = longest.max(took);
        sum += took;
        look.wait(8, cx).await;
    }
    println!(
        "a picture of the game: {:?}, at most {longest:?}",
        sum / 700
    );
    look.shoot("play", cx).await;
    look.shows("pause", |b, cx| b.event(&key("escape"), cx), cx)
        .await;
    look.shows("pause-back", |b, cx| b.cut(3, cx), cx).await;
    look.shows(
        "spots",
        |b, cx| {
            b.keep_spot(cx);
            b.cut(7, cx);
            b.keep_spot(cx);
            b.spots = true;
        },
        cx,
    )
    .await;
    look.shows("keys", |b, cx| b.open_keys(cx), cx).await;
    look.shows("wall-played", |b, cx| b.leave(cx), cx).await;
    let mut sum = Duration::ZERO;
    for n in 0..60 {
        look.window
            .update(cx, |b, _, _| b.pull(-9., (n % 7) as f32))
            .unwrap();
        sum += look.draw(None, cx);
    }
    println!("a picture of the wall: {:?}", sum / 60);
}

/// The page about the other consoles, from nothing to all of it.
async fn ways(folder: PathBuf, cx: &mut AsyncApp) {
    let (kept, own) = (Temporary::new(), Temporary::new());
    let deck = crate::esde::tests::deck(&own);
    let look = Look::new(&kept, folder, cx).await;
    let shows = |deck: Option<crate::find::EmuDeck>| {
        move |b: &mut Board, cx: &mut Context<Board>| {
            b.emudeck = deck;
            b.open_consoles(cx);
        }
    };
    look.shoot("ways-first", cx).await;
    look.shows("ways-none", shows(None), cx).await;
    let mut other = deck.clone();
    other.own = own.0.join("without");
    look.shows("ways-no-esde", shows(Some(other)), cx).await;
    let games = own.0.join("roms");
    std::fs::rename(&games, own.0.join("aside")).unwrap();
    look.shows("ways-no-games", shows(Some(deck.clone())), cx)
        .await;
    std::fs::rename(own.0.join("aside"), &games).unwrap();
    look.shows("ways-all", shows(Some(deck)), cx).await;
}

/// With the games of other consoles: `FT_DECK` is a folder like that of `APPDATA`, with an EmuDeck in it.
async fn others(folder: PathBuf, cx: &mut AsyncApp) {
    let kept = Temporary::new();
    let look = Look::new(&kept, folder, cx).await;
    look.covers(&kept.0.join("games"), cx).await;
    look.shoot("others", cx).await;
    look.shows("others-shelves", |b, cx| b.open_consoles(cx), cx)
        .await;
    look.shows(
        "others-shelf",
        |b, cx| b.open_shelf("Sony PlayStation 2".into(), cx),
        cx,
    )
    .await;
    look.shows(
        "others-back",
        |b, cx| {
            b.only = None;
            b.close_consoles(cx);
        },
        cx,
    )
    .await;
    look.shows("others-far", |b, cx| b.zoom(0.4, cx), cx).await;
    look.shows("others-found", |b, cx| b.typed("playstation", cx), cx)
        .await;
    look.shows(
        "others-one",
        |b, cx| {
            b.typed("robot", cx);
            b.typed("", cx);
            b.zoom(1., cx);
        },
        cx,
    )
    .await;
    // Where it says that it begins.
    let begins = |b: &mut Board, cx: &mut Context<Board>| {
        let game = b.game().unwrap();
        let name = b.games[game].found.name.clone();
        b.say_for(Duration::from_secs(60), crate::view::starting(&name), cx);
    };
    look.shows("others-begins", begins, cx).await;
    // Of only a few consoles. The wall does not know of it, so this is the last one.
    let few = |b: &mut Board, cx: &mut Context<Board>| {
        b.games
            .retain(|g| ["Sony PlayStation 2", "Sony PlayStation Portable"].contains(&g.console()));
        b.only = None;
        b.page = crate::view::Page::Consoles;
        cx.notify();
    };
    look.shows("others-few", few, cx).await;
}

#[test]
#[ignore = "writes pictures to the folder in FT_LOOK"]
fn pictures() {
    let folder = PathBuf::from(std::env::var_os("FT_LOOK").expect("FT_LOOK is a folder"));
    let games = std::env::var_os("FT_GAMES").map(PathBuf::from);
    let platform = gpui_platform_windows::WindowsPlatform::new(false).unwrap();
    Application::with_platform(Rc::new(platform))
        .with_assets(Icons)
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            cx.spawn(async move |cx| {
                match games {
                    Some(games) => all(folder, games, cx).await,
                    None if std::env::var_os("FT_DECK").is_some() => others(folder, cx).await,
                    None => ways(folder, cx).await,
                }
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
}
