//! Pictures of both windows, for looking at them: drawn by the graphics card as they would be on the screen, and never on it.

use std::path::Path;
use std::time::Duration;

use gpui::{Context, Window};

use super::*;

/// As it is seen in the dark and not, each in a file.
async fn shows<V: Render>(
    window: WindowHandle<V>,
    into: &Path,
    name: &str,
    size: Size<Pixels>,
    how: impl FnOnce(&mut V, &mut Window, &mut Context<V>),
    cx: &mut AsyncApp,
) {
    window.update(cx, how).unwrap();
    // One that was never shown has not the size it was given.
    let own = window.update(cx, |_, window, _| window.resize(size));
    own.unwrap();
    for (dark, theme) in [(false, "light"), (true, "dark")] {
        theme::set_dark(dark);
        for last in [false, true] {
            let wait = Duration::from_millis(200);
            cx.background_executor().timer(wait).await;
            let into = into.join(format!("{name}-{theme}.png"));
            let draw = |_, window: &mut Window, cx: &mut App| {
                window.refresh();
                window.draw(cx).clear(cx);
                if last {
                    window.render_to_image().unwrap().save(into).unwrap();
                }
            };
            gpui::AnyWindowHandle::from(window)
                .update(cx, draw)
                .unwrap();
        }
    }
}

fn hidden(options: WindowOptions) -> WindowOptions {
    WindowOptions {
        show: false,
        focus: false,
        ..options
    }
}

async fn all(folder: &Path, cx: &mut AsyncApp) {
    let photo = lang::tr!("照片.jpg", "Photo.jpg");
    let (shown, photo) = (photo, folder.join(photo));
    let files = [photo.clone(), folder.join("b.jpg"), folder.join("c.jpg")];
    let (size, small) = convert_core::seen(&photo, Some(card::SEEN)).unwrap();
    for (ask, count, name, is_film) in [
        (Ask::Size, 1, "size", false),
        (Ask::Size, 3, "sizes", false),
        (Ask::Bytes, 1, "bytes", false),
        (Ask::Bytes, 3, "all-bytes", false),
        (Ask::Size, 1, "film", true),
        (Ask::Bytes, 3, "all-films", true),
    ] {
        // Of a film nothing else is another.
        let of = |f: &PathBuf| match is_film {
            true => f.with_extension("mp4"),
            false => f.clone(),
        };
        let files: Vec<_> = files[..count].iter().map(of).collect();
        let window = cx.update(|cx| {
            let options = hidden(beside(card::size(ask), cx));
            cx.open_window(options, move |window, cx| {
                cx.new(|cx| Card::new(ask, &files, Rc::new(|_| ()), window, cx))
            })
        });
        let window = window.await.unwrap();
        let seen = |card: &mut Card, _: &mut Window, cx: &mut Context<Card>| {
            card.seen(size, &small, cx);
        };
        let room = card::size(ask);
        shows(window, folder, name, room, seen, cx).await;
        if ask == Ask::Size {
            let sides = |card: &mut Card, window: &mut Window, cx: &mut Context<Card>| {
                card.turn(true, window, cx);
            };
            shows(window, folder, &format!("{name}-sides"), room, sides, cx).await;
        }
        let _ = window.update(cx, |_, window, _| window.remove_window());
    }
    for (file, name) in [(shown, "pick"), ("icon.png", "pick-icon")] {
        let window = cx.update(|cx| {
            let options = hidden(framed(file, cx));
            cx.open_window(options, |window, cx| {
                cx.new(|cx| Pick::new(file.into(), Rc::new(|| ()), window, cx))
            })
        });
        let window = window.await.unwrap();
        let room = gpui::size(px(pick::WIDE), px(pick::HIGH));
        if name == "pick" {
            shows(window, folder, "pick-reads", room, |_, _, _| (), cx).await;
        }
        let dots = convert_core::seen(&folder.join(file), None).unwrap().1;
        let seen = |pick: &mut Pick, _: &mut Window, cx: &mut Context<Pick>| {
            pick.seen(Ok(dots), cx);
        };
        shows(window, folder, name, room, seen, cx).await;
        shows(
            window,
            folder,
            &format!("{name}-near"),
            room,
            Pick::near,
            cx,
        )
        .await;
    }
}

#[test]
#[ignore = "writes pictures to the folder in FT_LOOK, which has 照片.jpg (or Photo.jpg with FT_PLUGIN_LANGUAGE=en), b.jpg, c.jpg and icon.png"]
fn pictures() {
    let folder = PathBuf::from(std::env::var_os("FT_LOOK").expect("FT_LOOK is a folder"));
    let platform = gpui_platform_windows::WindowsPlatform::new(false).unwrap();
    Application::with_platform(Rc::new(platform))
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            cx.spawn(async move |cx| {
                all(&folder, cx).await;
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
}
