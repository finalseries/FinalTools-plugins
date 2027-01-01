//! Pictures of the window, for looking at it: drawn by the graphics card as they would be on the screen, and never on it.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, SystemTime};

use gpui::{AnyWindowHandle, Application, AsyncApp, QuitMode, WindowHandle};
use lang::tr;

use super::*;
use crate::canvas::book::tests::made;
use crate::canvas::work::tests::ways;
use crate::wallet::tests::Folder;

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
    let text = tr!(
        "白瓷材质的小摆件，柔和棚拍光，浅灰背景，圆润倒角",
        "White porcelain ornament, soft studio light, pale gray background"
    )
    .into();
    let words = g.add(-8., 52., Kind::Words { text });
    let (file, size) = keep("given.png");
    let given = g.add(
        14.,
        210.,
        Kind::Picture(Given {
            file: Some(file),
            name: tr!("显示器.jpg", "Display.jpg").into(),
            size,
            path: None,
        }),
    );
    let first = g.add(
        330.,
        90.,
        draw(tr!(
            "音量旋钮，一道橙色刻度",
            "Volume knob with an orange mark"
        )),
    );
    let second = g.add(
        690.,
        -60.,
        draw(tr!(
            "做成唱片从粉色封套里露出来，材质不变",
            "A record sliding out of a pink sleeve, in the same material"
        )),
    );
    let third = g.add(
        690.,
        250.,
        draw(tr!(
            "换成四角星，紫色渐变底",
            "Turn it into a star on purple"
        )),
    );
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

/// What the library shows, from the folder `from`.
fn filled(ways: &Ways, from: &Path) {
    let folder = ways.downloads.as_ref().unwrap();
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    let now = now.unwrap().as_secs();
    for (n, file) in std::fs::read_dir(from).unwrap().flatten().enumerate() {
        let picture = image::open(file.path()).unwrap();
        let mut bytes = std::io::Cursor::new(Vec::new());
        picture
            .write_to(&mut bytes, image::ImageFormat::Png)
            .unwrap();
        let origin = crate::picture::Origin {
            prompt: tr!("白瓷材质的小摆件", "White porcelain ornament").into(),
            model: "gpt-image-2".into(),
            size: "auto".into(),
            quality: "high".into(),
            created: Some(now - n as u64 * 20_000),
        };
        let bytes = crate::picture::with_origin(bytes.into_inner(), &origin);
        std::fs::write(folder.join(format!("{n}.png")), bytes).unwrap();
    }
}

async fn all(folder: PathBuf, cx: &mut AsyncApp) {
    let kept = Folder::new();
    let ways = ways(&kept, |_, _, _| {
        std::thread::sleep(Duration::from_secs(600));
        Err(crate::canvas::net::Lost::Silent)
    });
    filled(&ways, &folder.join("lib"));
    let book = ways.book.clone();
    let window = cx.update(|cx| {
        cx.set_reduce_motion(true);
        let mut options = app::options(cx);
        (options.show, options.focus) = (false, false);
        cx.open_window(options, |window, cx| {
            window.resize(gpui::size(gpui::px(1240.), gpui::px(775.)));
            cx.new(|cx| Desk::new(ways, false, window, cx))
        })
    });
    let window = window.await.unwrap();
    let look = Look { window, folder };
    look.wait(400, cx).await;
    let set = |d: &mut Desk, _: &mut Window, cx: &mut Context<Desk>| {
        d.open_sheet(cx);
    };
    look.shows("account", set, cx).await;
    let codex = |d: &mut Desk, _: &mut Window, _: &mut Context<Desk>| {
        let session = crate::wallet::tests::session(1);
        let plan = Some("plus".into());
        d.wallet.codex = Some(crate::chatgpt::Session { plan, ..session });
    };
    look.shows("codex", codex, cx).await;
    look.shows("own", |d, _, _| d.wallet.own = true, cx).await;
    let alone = |d: &mut Desk, _: &mut Window, _: &mut Context<Desk>| {
        (d.wallet.own, d.wallet.session) = (false, None);
    };
    look.shows("codex-alone", alone, cx).await;
    let before = |d: &mut Desk, _: &mut Window, cx: &mut Context<Desk>| {
        d.close_sheet(cx);
    };
    look.shows("codex-empty", before, cx).await;
    let back = |d: &mut Desk, _: &mut Window, _: &mut Context<Desk>| {
        d.wallet = d.ways.safe.load();
    };
    look.shows("empty", back, cx).await;
    look.shows("key", |d, _, cx| d.open_sheet_to(Lane::Gemini, cx), cx)
        .await;
    let code = |d: &mut Desk, _: &mut Window, cx: &mut Context<Desk>| {
        d.wallet = Wallet::default();
        d.sign_in = SignIn::Goes {
            number: 0,
            stop: Default::default(),
            code: Some("ABCD-12345".into()),
        };
        d.leave_sheet(cx);
    };
    look.shows("code", code, cx).await;
    look.shows("unpaid", |d, _, cx| d.leave_sheet(cx), cx).await;
    let back = |d: &mut Desk, _: &mut Window, _: &mut Context<Desk>| {
        (d.wallet, d.sign_in) = (d.ways.safe.load(), SignIn::Idle);
    };
    look.shows("empty", back, cx).await;
    let board = furnished(&book, &look.folder);
    let own = |d: &mut Desk| {
        (d.menu, d.large, d.hold) = (None, None, None);
        d.pick_none();
        d.said = Spoken::default();
    };
    look.shows(
        "canvas",
        |d, _, _| {
            let path = d.book().fresh();
            d.put(path, board);
        },
        cx,
    )
    .await;
    look.shows("picked", |d, _, _| d.pick(3), cx).await;
    look.shows("set", |d, _, _| d.menu = Some(Menu::Set), cx)
        .await;
    look.shows("model", |d, _, _| d.menu = Some(Menu::Model), cx)
        .await;
    // One that is paid for each picture.
    let before = Rc::new(RefCell::new(Draw::default()));
    let kept = before.clone();
    let paid = move |d: &mut Desk, _: &mut Window, _: &mut Context<Desk>| {
        d.menu = None;
        let draw = d.board.graph.draw_mut(3).unwrap();
        *kept.borrow_mut() = draw.clone();
        draw.take_model(Lane::Gemini, crate::api::GEMINI_MODELS[1].0);
        draw.shape = "16:9".into();
        draw.count = 4;
    };
    look.shows("price", paid, cx).await;
    look.shows("price-set", |d, _, _| d.menu = Some(Menu::Set), cx)
        .await;
    let more = move |d: &mut Desk, _: &mut Window, _: &mut Context<Desk>| {
        *d.board.graph.draw_mut(3).unwrap() = before.take();
        d.menu = Some(Menu::More);
    };
    look.shows("more", more, cx).await;
    let better = |d: &mut Desk, _: &mut Window, _: &mut Context<Desk>| {
        let results = d.board.results.get_mut(&3).unwrap();
        let said = tr!("一只白瓷材质的音量旋钮，正面居中，表面有一道橙色刻度线；柔和的棚拍光从左上方照下，浅灰色无缝背景，边缘圆润，产品摄影。", "A volume knob in white porcelain, centered and seen from the front, with a single orange mark on its face. Soft studio light falls from the upper left onto a seamless pale gray background. Rounded edges, product photography.");
        results.all[results.at].said = Some(said.into());
        d.menu = Some(Menu::Better);
    };
    look.shows("better", better, cx).await;
    look.shows(
        "picture",
        |d, _, _| {
            own(d);
            d.pick(2);
        },
        cx,
    )
    .await;
    look.shows("words", |d, _, _| d.pick(1), cx).await;
    let priced = |d: &mut Desk, _: &mut Window, _: &mut Context<Desk>| {
        let mut draw = d.usual();
        draw.take_model(Lane::Gemini, crate::api::GEMINI_MODELS[0].0);
        draw.shape = "16:9".into();
        d.kept.draw = Some(draw);
    };
    look.shows("words-price", priced, cx).await;
    look.shows(
        "chooses",
        |d, _, cx| {
            d.kept.draw = None;
            own(d);
            d.open_shelf(true, true, cx);
        },
        cx,
    )
    .await;
    look.shows("chooses-more", |d, _, _| d.pick(3), cx).await;
    look.shows(
        "shelf",
        |d, _, cx| {
            own(d);
            d.open_shelf(true, false, cx);
            let first = d.shelf.all[1].path.clone();
            d.like(&[first], cx);
        },
        cx,
    )
    .await;
    look.shows(
        "drag",
        |d, _, _| {
            let at = gpui::point(gpui::px(700.), gpui::px(520.));
            d.hold = Some(Hold::Shelf {
                files: d.shelf.all.iter().take(2).map(|i| i.path.clone()).collect(),
                from: at,
                at,
                moved: true,
                more: false,
            });
        },
        cx,
    )
    .await;
    look.shows(
        "picks",
        |d, _, cx| {
            own(d);
            d.shelf.picking = true;
            let picks = d.shelf.all.iter().take(3).map(|i| i.path.clone());
            d.shelf.picks = picks.collect();
            let said = lang::Text::new("2 张已移到回收站", "2 images moved to the Recycle Bin");
            d.say_with(said, Some(After::Undo), cx);
        },
        cx,
    )
    .await;
    look.shows(
        "boards",
        |d, _, cx| {
            d.open_shelf(false, false, cx);
            d.changed(cx);
            d.save(cx);
            let all = d.book().list();
            d.menu = Some(Menu::Boards { all, sure: true });
        },
        cx,
    )
    .await;
    look.shows(
        "wire",
        |d, _, _| {
            own(d);
            d.pick(1);
            d.hold = Some(Hold::Wire(Wire {
                id: 1,
                from: (200., 80.),
                at: (640., 400.),
            }));
        },
        cx,
    )
    .await;
    look.shows(
        "large",
        |d, _, cx| {
            own(d);
            d.enlarge(3, cx);
        },
        cx,
    )
    .await;
    look.shows(
        "paint",
        |d, _, cx| {
            d.begin_paint(cx);
            d.painted_for_look(cx);
        },
        cx,
    )
    .await;
    look.shows(
        "draws",
        |d, _, cx| {
            own(d);
            d.board.graph.text_mut(5).unwrap().push_str(tr!("，", ","));
            d.draw(5, cx);
            d.draw(4, cx);
            let why = lang::Text::new(
                "OpenAI 说这段提示词不合规，改一改再试",
                "OpenAI says this prompt isn’t allowed. Change it, then try again.",
            );
            d.failed.insert((d.path.clone(), 3), why.into());
        },
        cx,
    )
    .await;
    look.shows("busy", |d, _, _| d.pick(5), cx).await;
    look.shows(
        "asks",
        |d, _, cx| {
            assert!(!d.may_close(cx));
        },
        cx,
    )
    .await;
}

#[test]
#[ignore = "writes pictures to the folder in FT_LOOK, which has given, one, two and three.png, and lib"]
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
