//! What is missing for a game of another console to be played: an emulator. It is said which one is good and where it is had from,
//! and as soon as there is one the game can begin.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, PathPromptOptions, Task};
use lang::{tr, trf, Text};

use super::consoles::short;
use super::pages::title;
use super::parts::{self, icon, main, other, On};
use super::stage::{layer, round};
use super::{theme, Board, Page};
use crate::esde;
use crate::kept::CANNOT;
use crate::setup::{self, Emulator};

/// Where EmuDeck is had from.
const EMUDECK: &str = "https://www.emudeck.com/";
/// How often it is looked whether there is one now.
const AGAIN: Duration = Duration::from_secs(4);

pub struct Needs {
    game: Arc<str>,
    name: String,
    path: PathBuf,
    /// The console, by ES-DE's name, as it is called here, and as ES-DE does.
    system: String,
    called: Option<Text>,
    console: String,
    with: Option<Emulator>,
    /// There is one now.
    pub ready: bool,
    _looks: Task<()>,
    /// The person is asked where it is, and what they said is looked at. Neither is for another game.
    asks: Option<Task<()>>,
    tries: Option<Task<()>>,
}

impl Board {
    pub(super) fn open_needs(&mut self, game: Arc<str>, cx: &mut Context<Self>) {
        let found = self.games.iter().find(|g| g.id == game).map(|g| &g.found);
        let Some((found, away)) = found.and_then(|f| Some((f, f.away.as_ref()?))) else {
            return;
        };
        // Whoever went on to something else meanwhile is not taken away from it.
        if !matches!(self.page, Page::Wall | Page::Results) {
            return self.say(
                || {
                    tr!(
                        "这台电脑上还没有能玩它的模拟器",
                        "There’s no emulator for it on this PC yet"
                    )
                },
                cx,
            );
        }
        let called = setup::folders().find(|(system, _)| *system == away.system);
        let looks = cx.spawn(async move |board, cx| loop {
            cx.background_executor().timer(AGAIN).await;
            let Ok(Some(finds)) = board.update(cx, |board, cx| board.finds_emulator(cx)) else {
                return;
            };
            if finds.await {
                let _ = board.update(cx, |board, cx| board.has_emulator(cx));
                return;
            }
        });
        self.needs = Some(Needs {
            game,
            name: found.name.clone(),
            path: found.path.clone(),
            called: called.map(|(_, called)| called),
            console: short(&away.console).into(),
            with: setup::emulator_for(&away.system),
            system: away.system.clone(),
            ready: false,
            _looks: looks,
            asks: None,
            tries: None,
        });
        (self.page, self.menu, self.said) = (Page::Needs, false, None);
        self.changed(cx);
    }

    /// None when nobody waits for one any more.
    fn finds_emulator(&mut self, cx: &mut Context<Self>) -> Option<Task<bool>> {
        if self.page != Page::Needs {
            return None;
        }
        self.look_around();
        let needs = self.needs.as_ref().filter(|n| !n.ready)?;
        let (setup, system, path) = (self.setup.clone(), needs.system.clone(), needs.path.clone());
        let looks = async move { esde::can_play(&setup, &system, &path) };
        Some(cx.background_executor().spawn(looks))
    }

    fn has_emulator(&mut self, cx: &mut Context<Self>) {
        if let Some(needs) = &mut self.needs {
            needs.ready = true;
        }
        cx.notify();
    }

    fn close_needs(&mut self, cx: &mut Context<Self>) {
        self.needs = None;
        // Something may have been typed meanwhile.
        self.page = match self.text.is_empty() && self.only.is_none() {
            true => Page::Wall,
            false => Page::Results,
        };
        self.find();
        self.changed(cx);
    }

    /// What the large button is for.
    fn goes_on(&mut self, cx: &mut Context<Self>) {
        let Some(needs) = &self.needs else { return };
        if !needs.ready {
            let page = needs.with.map_or(EMUDECK, |e| e.page);
            return self.open_outside(page, cx);
        }
        let game = self.games.iter().position(|g| g.id == needs.game);
        self.close_needs(cx);
        if let Some(game) = game {
            self.hand_over(game, cx);
        }
    }

    /// The person has one, and says where it is.
    fn ask_for_emulator(&mut self, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        let asks = cx.spawn(async move |board, cx| {
            if let Ok(Ok(Some(paths))) = paths.await {
                let _ = board.update(cx, |board, cx| board.show_emulator(paths, cx));
            }
        });
        if let Some(needs) = &mut self.needs {
            needs.asks = Some(asks);
        }
    }

    pub(super) fn show_emulator(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let Some((program, needs)) = paths.into_iter().next().zip(self.needs.as_mut()) else {
            return;
        };
        let (system, path) = (needs.system.clone(), needs.path.clone());
        let setup = self.setup.clone();
        let looks = async move { esde::shown(&setup, &system, &path, &program) };
        let looks = cx.background_executor().spawn(looks);
        needs.tries = Some(cx.spawn(async move |board, cx| {
            let shown = looks.await;
            let _ = board.update(cx, |board, cx| {
                let Some(shown) = shown else {
                    let with = board.needs.as_ref().and_then(|n| n.with);
                    let words = move || match with {
                        Some(e) => trf!(
                            "它打不开这个游戏。请选 {} 自己的程序（.exe）",
                            "It can’t open this game. Choose the {} app itself (.exe)",
                            e.called
                        ),
                        None => tr!(
                            "它打不开这个游戏。请选模拟器自己的程序（.exe）",
                            "It can’t open this game. Choose the emulator app itself (.exe)"
                        )
                        .into(),
                    };
                    return board.say(words, cx);
                };
                match board.folder.add_emulator(shown) {
                    Ok(()) => board.look_around(),
                    Err(_) => return board.say(|| CANNOT.s(), cx),
                }
                board.has_emulator(cx);
            });
        }));
    }

    pub(super) fn key_needs(&mut self, key: &str, cx: &mut Context<Self>) {
        match key {
            "escape" | "backspace" => self.close_needs(cx),
            "enter" => self.goes_on(cx),
            _ => {}
        }
    }

    pub(super) fn needs_page(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(needs) = &self.needs else {
            return layer().into_any_element();
        };
        let name = &needs.name;
        let console = needs.called.as_ref().map_or(&*needs.console, |c| c.s());
        let (head, words, go) = match (needs.ready, needs.with) {
            (true, _) => (
                tr!("可以玩了", "Ready to play").into(),
                trf!("已经找到 {console} 的模拟器。", "An emulator for {console} was found."),
                (parts::play, tr!("打开游戏", "Open Game").to_string()),
            ),
            (false, Some(e)) => (
                trf!("还差一个 {console} 模拟器", "{console} emulator needed"),
                trf!(
                    "「{name}」可以用 {} 玩，免费。装好再回来，这里会自己认出它。",
                    "“{name}” plays in {}, which is free. Once it’s installed, it’s found automatically.",
                    e.called
                ),
                (parts::out, trf!("去 {} 官网", "Open {} Website", e.called)),
            ),
            (false, None) => (
                trf!("还差一个 {console} 模拟器", "{console} emulator needed"),
                trf!(
                    "「{name}」要用模拟器打开，这台电脑上还没有找到。",
                    "“{name}” opens in an emulator, and none was found on this PC."
                ),
                (parts::out, tr!("去 EmuDeck 官网", "Open EmuDeck Website").into()),
            ),
        };
        let bios = needs.with.filter(|e| e.bios && !needs.ready).map(|e| {
            trf!(
                "第一次打开 {} 时，它会要 {console} 自己的系统文件（BIOS），请从你自己的主机里取。",
                "The first time you open {}, it asks for the {console} system files (BIOS). Get them from your own console.",
                e.called
            )
        });
        let small = |words: String| {
            div()
                .max_w(px(660.))
                .text_center()
                .text_size(px(13.5))
                .line_height(px(20.))
                .text_color(theme::dim())
                .child(words)
        };
        let has = (!needs.ready).then(|| {
            other(
                "has",
                parts::file,
                Some(tr!("已经装了，我来选…", "Choose Installed Emulator…").into()),
                On::Library,
            )
            .on_click(cx.listener(|b, _, _, cx| b.ask_for_emulator(cx)))
        });
        let more = (!needs.ready && needs.with.is_some()).then(|| match &self.setup.deck {
            Some(_) => small(
                tr!(
                    "在 EmuDeck 的「Manage Emulators」里装也可以。",
                    "You can also install it in EmuDeck, under Manage Emulators."
                )
                .into(),
            )
            .into_any_element(),
            None => div()
                .id("emudeck")
                .px(px(12.))
                .py(px(4.))
                .rounded_full()
                .flex()
                .items_center()
                .gap(px(3.))
                .cursor_pointer()
                .text_size(px(13.5))
                .text_color(theme::dim())
                .hover(|d| d.bg(theme::well_on()))
                .active(|d| d.opacity(0.75))
                .on_click(cx.listener(|b, _, _, cx| b.open_outside(EMUDECK, cx)))
                .child(tr!(
                    "想一次装好很多主机的模拟器，也可以用 EmuDeck",
                    "To install emulators for many consoles at once, you can also use EmuDeck"
                ))
                .child(icon(parts::onward, 14., theme::dim()))
                .into_any_element(),
        });
        let badge = div()
            .size(px(96.))
            .rounded(px(24.))
            .flex()
            .items_center()
            .justify_center()
            .bg(theme::accent())
            .child(icon(parts::pad, 50., gpui::white()));
        layer()
            .bg(theme::ground())
            .rounded_b(px(round(self.size)))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .child(badge)
            .child(title(30.).mt(px(26.)).child(head))
            .child(
                div()
                    .mt(px(8.))
                    .max_w(px(660.))
                    .text_center()
                    .text_size(px(15.))
                    .line_height(px(22.))
                    .text_color(theme::dim())
                    .child(words),
            )
            .children(bios.map(|words| small(words).mt(px(6.))))
            .child(
                div()
                    .mt(px(30.))
                    .flex()
                    .gap(px(10.))
                    .child(
                        main("go", go.0, go.1, On::Library)
                            .on_click(cx.listener(|b, _, _, cx| b.goes_on(cx))),
                    )
                    .children(has)
                    .child(
                        other(
                            "not",
                            parts::close,
                            Some(tr!("先不要", "Not Now").into()),
                            On::Library,
                        )
                        .on_click(cx.listener(|b, _, _, cx| b.close_needs(cx))),
                    ),
            )
            .child(div().mt(px(26.)).h(px(28.)).children(more))
            .into_any_element()
    }
}

#[cfg(test)]
impl Board {
    /// For a picture of it.
    pub fn pretends_to_find(&mut self, cx: &mut Context<Self>) {
        self.has_emulator(cx);
    }
}
