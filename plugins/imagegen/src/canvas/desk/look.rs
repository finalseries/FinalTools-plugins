//! Pictures of the window, for looking at it: drawn by the graphics card as they would be on the screen, and never on it.

use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use gpui::{AnyWindowHandle, Application, AsyncApp, QuitMode, WindowHandle};

use super::*;
use crate::canvas::book::tests::made;
use crate::canvas::work::tests::ways;
use crate::shared::tests::Folder;

struct Look {
    window: WindowHandle<Desk>,
    folder: PathBuf,
}

impl Look {
    async fn wait(&self, millis: u64, cx: &mut AsyncApp) {
        let wait = Duration::from_millis(millis);
        cx.background_executor().timer(wait).await;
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

    async fn shows(
        &self,
        name: &str,
        how: impl FnOnce(&mut Desk, &mut Window, &mut Context<Desk>),
        cx: &mut AsyncApp,
    ) {
        self.window.update(cx, how).unwrap();
        for (dark, theme) in [(false, "light"), (true, "dark")] {
            theme::set_dark(dark);
            self.draw(None, cx);
            self.wait(250, cx).await;
            self.draw(Some(self.folder.join(format!("{name}-{theme}.png"))), cx);
        }
    }
}

/// Words, a picture of the person's and three drawings, with the pictures in the folder `from` in their places.
fn furnished(book: &Book, from: &Path) -> Board {
    let keep = |name: &str| {
        let bytes = std::fs::read(from.join(name)).unwrap();
        (book.put(&bytes).unwrap(), book::usable(&bytes).unwrap())
    };
    let mut g = Graph::default();
    let draw = |text: &str| {
        Kind::Draw(Draw {
            text: text.into(),
            ..Draw::default()
        })
    };
    let text = "白瓷材质的小摆件，柔和棚拍光，浅灰背景，圆润倒角".into();
    let words = g.add(
        0.,
        0.,
        Kind::Words {
            text,
            w: 260.,
            h: 150.,
        },
    );
    let (file, size) = keep("given.png");
    let given = g.add(
        20.,
        210.,
        Kind::Picture(Given {
            file: Some(file),
            name: "显示器.jpg".into(),
            size,
        }),
    );
    let first = g.add(350., 0., draw("音量旋钮，一道橙色刻度"));
    let second = g.add(790., -190., draw("做成唱片从粉色封套里露出来，材质不变"));
    let third = g.add(790., 420., draw("换成四角星，紫色渐变底"));
    for (from, to) in [
        (words, first),
        (given, first),
        (first, second),
        (first, third),
        (given, third),
    ] {
        g.link(from, to).unwrap();
    }
    let mut board = Board::new(g);
    for (id, name) in [
        (first, "one.png"),
        (first, "two.png"),
        (second, "three.png"),
        (third, "one.png"),
    ] {
        let (file, size) = keep(name);
        let recipe = board.recipe(id);
        let made = book::Made {
            size,
            ..made(&file, &recipe)
        };
        board.results.entry(id).or_default().add(made, true);
    }
    // Those go on from what the first one shows now.
    for id in [second, third] {
        let recipe = board.recipe(id);
        board.results.get_mut(&id).unwrap().all[0].recipe = recipe;
    }
    board
}

async fn all(folder: PathBuf, cx: &mut AsyncApp) {
    let kept = Folder::new();
    let ways = ways(&kept, |_, _, _| {
        std::thread::sleep(Duration::from_secs(600));
        Err(crate::canvas::net::Lost::Silent)
    });
    let book = ways.book.clone();
    let place = app::place(&kept.0);
    let window = cx.update(|cx| {
        let mut options = app::options(cx);
        (options.show, options.focus) = (false, false);
        cx.open_window(options, |window, cx| {
            window.resize(gpui::size(gpui::px(1320.), gpui::px(825.)));
            cx.new(|cx| Desk::new(ways, place, PathBuf::new(), window, cx))
        })
    });
    let window = window.await.unwrap();
    let look = Look { window, folder };
    look.wait(200, cx).await;
    look.shows("example", |_, _, _| (), cx).await;
    let board = furnished(&book, &look.folder);
    look.shows(
        "canvas",
        |d, _, _| {
            let path = d.book().fresh();
            d.put(path, board);
        },
        cx,
    )
    .await;
    let middle = gpui::point(gpui::px(500.), gpui::px(250.));
    look.shows(
        "near",
        |d, _, cx| {
            d.pick(3);
            d.fit = false;
            d.view = View {
                x: 180.,
                y: -40.,
                k: 1.6,
            };
            cx.notify();
        },
        cx,
    )
    .await;
    look.shows(
        "box",
        |d, _, _| {
            d.view = View::fit(&d.board, None, d.room);
            d.card = Some((Card::Box(3), middle));
        },
        cx,
    )
    .await;
    look.shows(
        "model",
        |d, _, _| d.card = Some((Card::Model(5), middle)),
        cx,
    )
    .await;
    look.shows(
        "add",
        |d, _, _| {
            d.card = Some((
                Card::Add {
                    at: (0., 0.),
                    with: None,
                },
                middle,
            ))
        },
        cx,
    )
    .await;
    look.shows(
        "boards",
        |d, _, cx| {
            d.card = None;
            d.changed(cx);
            d.save(cx);
            let all = d.book().list();
            d.card = Some((
                Card::Boards { all, sure: true },
                gpui::point(gpui::px(16.), gpui::px(62.)),
            ));
        },
        cx,
    )
    .await;
    look.shows(
        "wire",
        |d, _, _| {
            d.card = None;
            let from = d.board.graph.node(1).unwrap();
            let from = layout::socket(&d.board, from, Socket::Out).unwrap();
            d.hold = Some(Hold::Wire(Wire {
                id: 1,
                socket: Socket::Out,
                from,
                at: (770., 520.),
                loose: None,
            }));
        },
        cx,
    )
    .await;
    look.shows(
        "large",
        |d, _, cx| {
            d.hold = None;
            d.enlarge(3, cx);
        },
        cx,
    )
    .await;
    look.shows(
        "draws",
        |d, window, cx| {
            d.large = None;
            d.board
                .graph
                .draw_mut(5)
                .unwrap()
                .take_model(Lane::Account, "gpt-image-2");
            d.draw(5, window, cx);
            d.draw(4, window, cx);
            d.failed.insert(
                (d.path.clone(), 3),
                "OpenAI 说这段提示词不合规，改一改再试".into(),
            );
        },
        cx,
    )
    .await;
    look.shows(
        "asks",
        |d, _, cx| {
            assert!(!d.may_close(cx));
        },
        cx,
    )
    .await;
    look.shows(
        "empty",
        |d, _, cx| {
            d.asks = false;
            d.new_board(cx);
        },
        cx,
    )
    .await;
}

#[test]
#[ignore = "writes pictures to the folder in FT_LOOK, which has given, one, two and three.png"]
fn pictures() {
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
