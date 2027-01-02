//! Pictures of the window, for looking at it: drawn by the graphics card as they would be in the panel, and never on the screen.
//! `FT_GAMES` is a folder with games, for none are in this repository. Without it, those of an EmuDeck in
//! `FT_DECK`; without both, the page about EmuDeck. With `FT_STORE` too, those of the store: `tools/shots/retro.py`.
//! `FT_PLUGIN_LANGUAGE=en` has all of them in English.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use ft_plugin_guest::core::ui::Event;
use gpui::prelude::*;
use gpui::{AnyWindowHandle, Application, AsyncApp, Context, QuitMode, WindowHandle};
use own_window::hosted;

use super::super::{theme, Begin, Board, From};
use crate::hands::Held;
use crate::kept::tests::Temporary;
use crate::kept::Case;
use crate::setup::Setup;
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
            setup: Setup {
                deck: std::env::var_os("FT_DECK").and_then(|deck| {
                    crate::find::EmuDeck::find(|name| (name == "APPDATA").then(|| (&deck).into()))
                }),
                made: Some(kept.0.join(format!(
                    "Documents/{}",
                    lang::tr!("复古游戏", "Retro Games")
                ))),
                ..Setup::default()
            },
            friends: std::env::var("FT_STORE").is_ok_and(|only| only == "friends"),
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

    /// Holds these on the handheld of the game that is played.
    fn hold(&self, buttons: u16, cx: &mut AsyncApp) {
        let held = Held {
            buttons,
            ..Held::default()
        };
        self.window
            .update(cx, |b, _, _| crate::view::lock(&b.reach).test = Some(held))
            .unwrap();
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
    look.shows(
        "none",
        |b, cx| b.typed(lang::tr!("没有的", "Nothing like it"), cx),
        cx,
    )
    .await;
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

/// Says that there is no emulator for a console. Whichever game is there has to do for it.
fn needs(system: &'static str) -> impl FnOnce(&mut Board, &mut Context<Board>) {
    move |b, cx| {
        b.page = crate::view::Page::Wall;
        let id = b.games[0].id.clone();
        b.games[0].found.name = "Tower & Sea".into();
        b.games[0].found.away = Some(crate::esde::Away {
            system: system.into(),
            console: "Sharp X68000".into(),
            art: None,
        });
        b.open_needs(id, cx);
    }
}

/// The page about the other consoles, from nothing to all of it.
async fn ways(folder: PathBuf, cx: &mut AsyncApp) {
    let (kept, own) = (Temporary::new(), Temporary::new());
    let deck = crate::esde::tests::deck(&own);
    let look = Look::new(&kept, folder, cx).await;
    let shows = |deck: Option<crate::find::EmuDeck>| {
        move |b: &mut Board, cx: &mut Context<Board>| {
            b.setup.deck = deck;
            b.open_consoles(cx);
        }
    };
    look.shoot("ways-first", cx).await;
    look.shows("ways-none", shows(None), cx).await;
    let mut other = deck.clone();
    other.own = own.0.join("without");
    look.shows("ways-no-esde", shows(Some(other)), cx).await;
    // What it asks when games of other consoles are given.
    let mine = own.0.join("mine");
    std::fs::create_dir_all(&mine).unwrap();
    for (name, long) in [
        ("Tower & Sea.cso", 1_400 << 20),
        ("Which one.iso", 700 << 20),
    ] {
        let file = std::fs::File::create(mine.join(name)).unwrap();
        file.set_len(long).unwrap();
    }
    let bare = crate::esde::tests::bare_deck(&own);
    let gives = move |b: &mut Board, cx: &mut Context<Board>| {
        b.setup.deck = Some(bare);
        let given = ["Tower & Sea.cso", "Which one.iso"];
        b.add(given.map(|n| mine.join(n)).to_vec(), cx);
    };
    look.shows("sort-known", gives, cx).await;
    look.shows("sort-moves", |b, _| b.pretends_to_move(), cx)
        .await;
    look.shows("sort-which", |b, cx| b.stops_pretending(cx), cx)
        .await;
    look.shows("sort-after", |b, cx| b.next_batch(cx), cx).await;
    let games = own.0.join("roms");
    std::fs::rename(&games, own.0.join("aside")).unwrap();
    look.shows("ways-no-games", shows(Some(deck.clone())), cx)
        .await;
    std::fs::rename(own.0.join("aside"), &games).unwrap();
    look.shows("ways-all", shows(Some(deck)), cx).await;
    // A game that nothing here plays, then one whose emulator asks for more, and one that was found.
    look.shows("needs-deck", needs("psp"), cx).await;
    let alone = move |b: &mut Board, cx: &mut Context<Board>| {
        b.setup.deck = None;
        needs("psp")(b, cx);
    };
    look.shows("needs", alone, cx).await;
    look.shows("needs-more", needs("ps2"), cx).await;
    look.shows("needs-other", needs("x68000"), cx).await;
    look.shows("needs-found", |b, cx| b.pretends_to_find(cx), cx)
        .await;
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
        b.say_for(
            Duration::from_secs(60),
            move || crate::view::starting(&name, true),
            cx,
        );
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

/// Plays a game until it is where its picture is to be taken, and leaves it there as a person would.
/// Of `script` each word is for how many pictures nothing is pressed, or `a` or `s` (start) before a colon.
fn play_to(board: &mut Board, name: &str, script: &str, ago: u64, seconds: u64) {
    use mgba_core::button;
    let game = board.games.iter().find(|g| g.found.name == name).unwrap();
    let id = game.id.to_string();
    let rom = crate::find::read(&game.found.path).unwrap().unwrap();
    let mut game = mgba_core::Game::open(rom, &[]).unwrap();
    for word in script.split_whitespace() {
        let (down, long) = match word.split_once(':') {
            Some(("a", long)) => (button::A, long),
            Some((_, long)) => (button::START, long),
            None => (0, word),
        };
        for _ in 0..long.parse().unwrap() {
            game.frame(down);
        }
    }
    let picture = crate::picture::Picture::of(&game);
    let moment = game.moment().unwrap();
    board.folder.put_left(&id, &moment, &picture).unwrap();
    let kept = board.kept.game(&id);
    kept.played = crate::when::now() - ago;
    kept.seconds = seconds;
}

/// The pages for two, and the game while they play, which is the one in `FT_TWO`.
async fn two(folder: PathBuf, game: PathBuf, cx: &mut AsyncApp) {
    use crate::edition::{tests::make, Lack};
    use crate::link::{End, Phase};
    let kept = Temporary::new();
    let place = kept.0.join("games");
    std::fs::create_dir_all(&place).unwrap();
    std::fs::copy(game, place.join("Two.gba")).unwrap();
    let look = Look::new(&kept, folder, cx).await;
    let given = vec![place.clone()];
    look.window.update(cx, |b, _, cx| b.add(given, cx)).unwrap();
    look.covers(&place, cx).await;
    look.shows(
        "two-menu",
        |b, cx| {
            b.menu = true;
            cx.notify();
        },
        cx,
    )
    .await;
    look.shows("two-first", |b, cx| b.open_link(cx), cx).await;
    look.shows("two-which", |b, cx| b.pretends_to_differ(cx), cx)
        .await;
    look.window
        .update(cx, |b, _, cx| b.event(&key("escape"), cx))
        .unwrap();
    let waits = |near| Phase::Waits {
        code: "gbalink-".into(),
        near,
    };
    let (us, eu) = (make("SKYLAND", "ASKE", 0), make("SKYLAND", "ASKP", 1));
    let lack = |game, near| Lack { game, near };
    for (name, guest, phase) in [
        ("two-room", false, waits(false)),
        ("two-near", false, waits(true)),
        ("two-answer", true, waits(false)),
        ("two-swaps", true, Phase::Swaps(40)),
        (
            "two-lacks",
            true,
            Phase::Ends(End::Lacks(lack(us, None), [0; 12])),
        ),
        (
            "two-lacked",
            false,
            Phase::Ends(End::Lacked(lack(us, None))),
        ),
        (
            "two-edition",
            true,
            Phase::Ends(End::Lacks(lack(us, Some(eu)), [0; 12])),
        ),
        (
            "two-changed",
            true,
            Phase::Ends(End::Lacks(lack(us, Some(us)), [0; 12])),
        ),
    ] {
        look.shows(name, |b, cx| b.pretends_to_wait(guest, phase, cx), cx)
            .await;
    }
    let link = look.window.update(cx, |b, _, cx| {
        b.close_link(cx);
        b.open_link(cx);
        b.open_room(cx);
    });
    link.unwrap();
    look.settle(cx).await;
    let began = std::time::Instant::now();
    let code = loop {
        let failed = look.window.update(cx, |b, _, _| b.has_failed()).unwrap();
        assert!(!failed && began.elapsed() < Duration::from_secs(20));
        look.wait(20, cx).await;
        if let Some(code) = look.window.update(cx, |b, _, _| b.code()).unwrap() {
            break code;
        }
    };
    let code = crate::link::code::Code::find(&code).unwrap();
    let link = crate::link::Link::join(super::friends_offer(&kept), &code);
    let link = link.unwrap().unwrap();
    super::ready(&link);
    let other = super::friend(&kept, link);
    for _ in 0..120 {
        look.draw(None, cx);
        look.wait(16, cx).await;
    }
    other.stand();
    look.wait(400, cx).await;
    look.shoot("two-stands", cx).await;
    other.go(0);
    look.shows("two-pause", |b, cx| b.event(&key("escape"), cx), cx)
        .await;
    look.wait(600, cx).await;
    look.shoot("two-pause", cx).await;
    other.end();
    look.wait(600, cx).await;
    look.shoot("two-apart", cx).await;
}

/// The pictures of the store. In `FT_DECK` are games that anyone may show, and covers of games that do not exist.
async fn store(folder: PathBuf, cx: &mut AsyncApp) {
    let kept = Temporary::new();
    let look = Look::new(&kept, folder, cx).await;
    look.covers(&kept.0.join("games"), cx).await;
    let (sky, tobu) = ("Skyland", "Tobu Tobu Girl Deluxe");
    let played = look.window.update(cx, |b, _, _| {
        let begins = format!("1100 {}120", "a:6 74 ".repeat(17));
        play_to(b, sky, &begins, 1500, 9 * 3600);
        if !b.friends {
            play_to(b, tobu, "1650 s:6 200 a:6 240", 26 * 3600, 2 * 3600);
        }
        b.look_for_games();
    });
    played.unwrap();
    look.wait(2000, cx).await;
    // One of them alone, so that they can be drawn at the same time: `wall` (with the two after it), or one of the others.
    // Those that are not for the store are only drawn alone.
    let only = std::env::var("FT_STORE").unwrap_or_default();
    let own = [
        "wide", "stands", "bare", "grows", "photo", "photo-gb", "cases", "cases-gb", "friends",
    ];
    let wants = |shot: &str| only == shot || only == "1" && !own.contains(&shot);
    if wants("wall") {
        look.shoot("wall", cx).await;
        look.shows("far", |b, cx| b.zoom(0.45, cx), cx).await;
        look.shows("consoles", |b, cx| b.open_consoles(cx), cx)
            .await;
    }
    if wants("friends") {
        look.shoot("friends", cx).await;
        look.shows("friends-down", |b, cx| b.key_friends("down", cx), cx)
            .await;
        look.shows("friends-none", |b, cx| b.typed("tetris", cx), cx)
            .await;
    }
    for (name, shot, seconds) in [
        (tobu, "play", 4),
        (sky, "pause", 14),
        (sky, "wide", 3),
        (tobu, "stands", 3),
        (tobu, "bare", 3),
        (sky, "photo", 3),
        (tobu, "photo-gb", 3),
        (sky, "cases", 3),
        (tobu, "cases-gb", 3),
        (tobu, "grows", 0),
    ] {
        if !wants(shot) {
            continue;
        }
        let begins = |b: &mut Board, cx: &mut Context<Board>| {
            b.zoom(1., cx);
            b.page = crate::view::Page::Wall;
            if shot == "pause" {
                // By its window, where birds come by.
                play_to(b, sky, "1000", 0, 9 * 3600);
            }
            let game = b.games.iter().position(|g| g.found.name == name);
            b.kept.case = Some(match shot {
                "bare" => Case::Bare,
                "photo" | "photo-gb" => Case::Photo,
                _ => Case::Drawn,
            });
            b.begin(game.unwrap(), From::Left, cx);
        };
        look.window
            .update(cx, |board, _, cx| begins(board, cx))
            .unwrap();
        for _ in 0..seconds * 60 {
            look.draw(None, cx);
            look.wait(8, cx).await;
        }
        match shot {
            "pause" | "stands" => {
                look.window
                    .update(cx, |b, _, cx| b.event(&key("escape"), cx))
                    .unwrap();
                look.settle(cx).await;
                // Some seconds back.
                let back = |b: &mut Board, cx: &mut Context<Board>| {
                    let all = b.session.as_ref().map_or(0, |s| s.past.len());
                    b.cut(all.saturating_sub(7), cx);
                };
                look.shows(shot, back, cx).await;
            }
            "cases" | "cases-gb" => {
                look.window
                    .update(cx, |b, _, cx| b.event(&key("escape"), cx))
                    .unwrap();
                look.settle(cx).await;
                look.window.update(cx, |b, _, cx| b.open_cases(cx)).unwrap();
                while !look
                    .window
                    .update(cx, |b, _, _| b.photos.are_read())
                    .unwrap()
                {
                    look.wait(50, cx).await;
                }
                look.shoot(shot, cx).await;
            }
            "grows" => {
                while look.window.update(cx, |b, _, _| b.grown < 0.2).unwrap() {
                    look.draw(None, cx);
                    look.wait(8, cx).await;
                }
                look.draw(Some(look.folder.join("grows-light.png")), cx);
            }
            _ => {
                // Keys light up.
                use mgba_core::button::{A, L, UP};
                look.hold(
                    if ["wide", "photo"].contains(&shot) {
                        A | L | UP
                    } else {
                        A
                    },
                    cx,
                );
                look.shoot(shot, cx).await;
                look.hold(0, cx);
            }
        }
        look.window.update(cx, |b, _, cx| b.leave(cx)).unwrap();
    }
}

/// ES-DE in the window for a while, for another program to show the window and look at it: what the graphics card draws of two
/// programs is only one on the screen. `FT_ES_DE` is an `ES-DE.exe` with nothing of anybody's beside it.
#[test]
#[ignore = "starts the ES-DE in FT_ES_DE"]
fn es_de() {
    lang::inherit();
    let program = PathBuf::from(std::env::var_os("FT_ES_DE").expect("FT_ES_DE is a program"));
    let platform = gpui_platform_windows::WindowsPlatform::new(false).unwrap();
    Application::with_platform(Rc::new(platform))
        .with_assets(Icons)
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            cx.spawn(async move |cx| {
                let window = cx.update(|cx| {
                    cx.open_window(hosted::options(LARGE, cx), |window, cx| {
                        let stand = hosted::stand(window, cx);
                        let remote = ft_plugin_guest::Host::default().remote();
                        cx.new(|cx| super::super::front::Desk::new(remote, stand, program, cx))
                    })
                });
                let window = window.await.unwrap();
                let shown = Duration::from_secs(14);
                cx.background_executor().timer(shown).await;
                let done = window.update(cx, |desk, window, _| {
                    desk.close();
                    window.remove_window();
                });
                done.unwrap();
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
}

#[test]
#[ignore = "writes pictures to the folder in FT_LOOK"]
fn pictures() {
    lang::inherit();
    let folder = PathBuf::from(std::env::var_os("FT_LOOK").expect("FT_LOOK is a folder"));
    let games = std::env::var_os("FT_GAMES").map(PathBuf::from);
    let game = std::env::var_os("FT_TWO").map(PathBuf::from);
    let platform = gpui_platform_windows::WindowsPlatform::new(false).unwrap();
    Application::with_platform(Rc::new(platform))
        .with_assets(Icons)
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            cx.spawn(async move |cx| {
                if let Some(game) = game {
                    two(folder, game, cx).await;
                    return cx.update(|cx| cx.quit());
                }
                match games {
                    Some(games) => all(folder, games, cx).await,
                    None if std::env::var_os("FT_STORE").is_some() => store(folder, cx).await,
                    None if std::env::var_os("FT_DECK").is_some() => others(folder, cx).await,
                    None => ways(folder, cx).await,
                }
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
}
