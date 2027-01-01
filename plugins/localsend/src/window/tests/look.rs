//! Pictures of the panel, for looking at it: drawn by the graphics card, and never on the screen.

use std::path::PathBuf;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{AnyWindowHandle, Application, AsyncApp, QuitMode, WindowHandle};
use lang::tr;
use own_window::hosted::{self, LARGE};

use super::*;
use crate::scene::Face;
use crate::window::board::panel::Place;

async fn wait(millis: u64, cx: &mut AsyncApp) {
    let wait = Duration::from_millis(millis);
    cx.background_executor().timer(wait).await;
}

/// Made-up files: two pictures of this repository's, and one that is only a name.
/// That one is in a folder of its own, which is new and goes in the end.
fn files(own: &std::path::Path) -> Vec<Pick> {
    let samples = PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tools/shots/samples"
    ));
    std::fs::create_dir(own).unwrap();
    let trip = tr!("行程.pdf", "Itinerary.pdf");
    let paper = own.join(trip);
    std::fs::write(&paper, "").unwrap();
    let all = [
        (
            tr!("夜色.jpg", "Night Sky.jpg"),
            samples.join("cover-1.jpg"),
            4_823_000,
        ),
        (
            tr!("日落.jpg", "Sunset.jpg"),
            samples.join("cover-2.jpg"),
            176_300_000,
        ),
        (trip, paper, 936_000),
    ];
    let pick = |(id, (name, path, size)): (usize, (&str, PathBuf, u64))| Pick {
        id: id as u64,
        // The shell knows no path with a step back in it.
        path: std::path::absolute(path).unwrap(),
        name: name.into(),
        size,
        files: None,
    };
    all.into_iter().enumerate().map(pick).collect()
}

fn device(id: u64, name: &str, model: &str, look: Look, state: PeerState) -> Peer {
    Peer {
        id,
        name: name.into(),
        model: model.into(),
        look,
        secure: true,
        state,
    }
}

fn phone() -> &'static str {
    tr!("我的手机", "My Phone")
}

fn devices(state: PeerState, book: PeerState) -> Board {
    let pad = tr!("客厅平板", "Living Room");
    let pad = device(2, pad, "Pad", Look::Tablet, PeerState::Idle);
    board(vec![
        device(1, phone(), "iPhone", Look::Phone, state),
        pad,
        device(3, "MacBook", "macOS", Look::Laptop, book),
    ])
}

struct Shown {
    window: WindowHandle<BoardView>,
    folder: PathBuf,
}

impl Shown {
    async fn shoot(&self, name: &str, dark: bool, board: Board, cx: &mut AsyncApp) {
        set_dark(Some(dark), cx);
        let told = self
            .window
            .update(cx, |view, window, cx| view.told(board, window, cx));
        told.unwrap();
        self.draw(None, cx);
        // The pictures of the files come from another thread, and what changes does so softly.
        wait(900, cx).await;
        self.draw(None, cx);
        wait(400, cx).await;
        self.draw(Some(self.folder.join(format!("{name}.png"))), cx);
    }

    fn draw(&self, into: Option<PathBuf>, cx: &mut AsyncApp) {
        let drawn = AnyWindowHandle::from(self.window).update(cx, |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
            if let Some(into) = into {
                window.render_to_image().unwrap().save(into).unwrap();
            }
        });
        drawn.unwrap();
    }
}

async fn all(folder: PathBuf, cx: &mut AsyncApp) {
    let own = format!("localsend-look-{}", std::process::id());
    let own = std::env::temp_dir().join(own);
    let picks = Arc::new(files(&own));
    let first = devices(PeerState::Idle, PeerState::Idle);
    let window = cx.update(|cx| {
        cx.open_window(hosted::options(LARGE, cx), |window, cx| {
            // As it is in the panel, but for the ground.
            assert!(hosted::stand(window, cx).is_some());
            window.resize(size(px(LARGE.0), px(LARGE.1)));
            let place = Place {
                remote: ft_plugin_guest::Host::default().remote(),
                window: Some(7),
                stand: None,
            };
            let (closed, say) = (Rc::new(Cell::new(u64::MAX)), hear().1);
            cx.new(|cx| {
                let mut view = BoardView::new(first, picks, say, closed, Some(place), window, cx);
                view.begin(window, cx);
                view
            })
        })
    });
    let window = window.await.unwrap();
    // Without a frame it has got a little more than it was to have.
    let fits = window.update(cx, |_, window, _| {
        let has = window.viewport_size();
        window.resize(size(
            px(LARGE.0 * 2.) - has.width,
            px(LARGE.1 * 2.) - has.height,
        ));
    });
    fits.unwrap();
    let shown = Shown { window, folder };
    let idle = || devices(PeerState::Idle, PeerState::Idle);
    let moving = || {
        let phone = PeerState::Moving {
            id: 9,
            at: (2, 3),
            part: 0.64,
        };
        devices(phone, PeerState::Done)
    };
    let ask = || {
        let face = Face::Ask {
            names: vec![
                tr!("周末照片.zip", "Weekend Photos.zip").into(),
                tr!("清单.txt", "Packing List.txt").into(),
            ],
            count: 2,
            size: 48_200_000,
        };
        let card = Card {
            id: 5,
            who: phone().into(),
            look: Look::Phone,
            secure: true,
            face,
        };
        Board {
            cards: vec![card],
            ..idle()
        }
    };
    let lost = || PeerState::Failed {
        id: 9,
        short: tr!("没有接收 · 重试", "Declined · Retry").into(),
        why: tr!("对方没有接收", "The other device declined").into(),
        some: false,
    };
    // The first time the pictures of the files are read, which the shell may take long for.
    wait(3000, cx).await;
    shown.shoot("window", false, idle(), cx).await;
    shown.shoot("window-dark", true, idle(), cx).await;
    shown.shoot("moving", true, moving(), cx).await;
    shown.shoot("ask", false, ask(), cx).await;
    shown
        .shoot("lost", false, devices(lost(), PeerState::Done), cx)
        .await;
    let one = board(vec![device(1, phone(), "iPhone", Look::Phone, lost())]);
    shown.shoot("lost-one", false, one, cx).await;
    std::fs::remove_dir_all(own).unwrap();
}

/// `FT_LOOK=<folder> cargo test -p localsend --lib -- --ignored pictures`, and in English with `FT_PLUGIN_LANGUAGE=en`.
/// `tools/shots/hosted.py` makes the pictures of the store of them.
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
