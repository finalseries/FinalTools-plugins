//! A song goes into one of the person's lists: which there are, and a new one for it. Only YouTube has them.

use gpui::{AnyElement, ClickEvent, FontWeight};

use super::icons::{self, icon};
use super::list::faint;
use super::over::{rule, sheet, small};
use super::parts::{button, cover, tip_of};
use super::tube::pill;
use super::*;
use crate::link::Target;
use crate::tube::{Lists, Own, Saving};

const WIDE: f32 = 336.;
const LINE: f32 = 48.;
/// The site takes no longer name.
const LONGEST: usize = 100;

impl Board {
    /// The song that was asked about here, once the lists for it are on their way.
    pub(super) fn follow_save(&mut self) {
        let saving = self.tube().and_then(|s| s.saving);
        let ask = saving.map_or(0, |s| s.ask);
        if ask == 0 {
            // Who comes back to YouTube is counted for from the start.
            self.save_seen = 0;
            if matches!(self.over, Some(Over::Save)) {
                // Nobody is signed in any more.
                self.over = None;
                self.stand();
            }
        } else if std::mem::replace(&mut self.save_seen, ask) != ask {
            // Both windows are told, and only one of them asked.
            if std::mem::take(&mut self.saves) {
                (self.over, self.naming) = (Some(Over::Save), None);
                self.stand();
            }
        }
    }

    /// Beside the heart: what plays goes into a list.
    pub(super) fn save_button(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        self.tube()?;
        self.player().live()?.playing.as_ref()?;
        let press = cx.listener(|board: &mut Board, _: &ClickEvent, _, cx| {
            board.saves = true;
            board.player().order(Order::Save);
            cx.notify();
        });
        let save = div()
            .id("save")
            .debug_selector(|| "save".into())
            .flex_none()
            .ml(px(-6.))
            .size(px(30.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(8.))
            .hover(|s| s.bg(theme::fill()))
            .active(|s| s.opacity(0.6))
            .tooltip(tip_of("save", tr!("加到歌单", "Add to Playlist")))
            .on_click(press)
            .child(icon(icons::save, 19., theme::soft()));
        Some(save)
    }

    fn saving(&self) -> Option<Saving> {
        self.tube()?.saving.map(|s| *s)
    }

    /// It goes there, and what became of it is said.
    fn save_in(&mut self, list: Target, cx: &mut Context<Self>) {
        if let Some(Saving { ask, .. }) = self.saving() {
            self.player().order(Order::SaveIn { ask, list });
        }
        (self.over, self.naming) = (None, None);
        self.stand();
        cx.notify();
    }

    /// The name of a new list is typed in FinalTools' box.
    pub(super) fn is_naming(&self) -> bool {
        matches!(self.over, Some(Over::Save)) && self.naming.is_some()
    }

    fn name_it(&mut self, cx: &mut Context<Self>) {
        // What is in the box already cannot be taken out of it, and is what is typed on.
        let there = self.panel.as_ref().map(|p| p.boxed.clone());
        self.naming = there;
        self.stand();
        cx.notify();
    }

    fn create(&mut self, cx: &mut Context<Self>) {
        let name = self.naming.clone().unwrap_or_default();
        let name: String = name.trim().chars().take(LONGEST).collect();
        if !name.is_empty() {
            self.save_in(Target::New(name), cx);
        }
    }

    /// A key while it is typed. True when it was for that.
    pub(super) fn name_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        if !self.is_naming() {
            return false;
        }
        match key {
            "enter" => self.create(cx),
            "escape" => self.naming = None,
            "backspace" if self.naming.as_ref().is_some_and(String::is_empty) => {
                self.naming = None;
            }
            _ => {}
        }
        self.stand();
        cx.notify();
        true
    }

    pub(super) fn save_sheet(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(saving) = self.saving() else {
            return div().into_any_element();
        };
        let room = window.viewport_size();
        let wide = WIDE.min(f32::from(room.width) - 16.);
        let high = f32::from(room.height);
        let naming = self.naming.clone().filter(|_| self.panel.is_some());
        let title = div()
            .px(px(8.))
            .pt(px(4.))
            .pb(px(2.))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr!("加到歌单", "Add to Playlist")),
            )
            .child(small(&saving.title));
        let body = match naming {
            Some(name) => self.name_field(&name, cx),
            None => self.own_lists(&saving, high, cx),
        };
        // It is about what is in the middle, not about a button that it could be beside.
        sheet()
            .id("save-sheet")
            .debug_selector(|| "save-sheet".into())
            .left((room.width - px(wide)) / 2.)
            .top(px((high * 0.16).max(8.)))
            .w(px(wide))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(title)
            .child(rule())
            .child(body)
            .into_any_element()
    }

    fn own_lists(&mut self, saving: &Saving, high: f32, cx: &mut Context<Self>) -> AnyElement {
        let says = |words: &'static str| {
            let says = div().debug_selector(|| "save-says".into());
            says.px(px(8.)).py(px(14.)).child(faint(words))
        };
        let new = cx.listener(|board, _: &ClickEvent, _, cx| board.name_it(cx));
        // There is nothing to type it in in the small window.
        let new = self.panel.is_some().then(|| {
            div()
                .id("save-new")
                .debug_selector(|| "save-new".into())
                .h(px(LINE))
                .px(px(8.))
                .flex()
                .items_center()
                .gap(px(12.))
                .rounded(px(8.))
                .hover(|s| s.bg(theme::fill()))
                .on_click(new)
                .child(
                    div()
                        .size(px(36.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(5.))
                        .bg(theme::fill())
                        .child(icon(icons::plus, 18., theme::soft())),
                )
                .child(tr!("新建歌单", "New Playlist"))
        });
        let small_window = self.panel.is_none();
        let lists = match &saving.lists {
            Lists::Asked => {
                says(tr!("正在取你的歌单…", "Loading your playlists…")).into_any_element()
            }
            Lists::Failed => says(tr!(
                "没能取到你的歌单，请关掉再试一次",
                "Couldn’t load your playlists. Close this and try again."
            ))
            .into_any_element(),
            Lists::There(lists) if lists.is_empty() => match small_window {
                true => says(tr!(
                    "你还没有歌单，打开面板可以新建",
                    "No playlists yet. Create one in the panel."
                ))
                .into_any_element(),
                false => says(tr!(
                    "你还没有歌单，新建一个吧",
                    "No playlists yet. Create your first one."
                ))
                .into_any_element(),
            },
            Lists::There(lists) => {
                let lines: Vec<_> = lists
                    .iter()
                    .enumerate()
                    .map(|(n, own)| self.own_list(n, own, cx).into_any_element())
                    .collect();
                let list = div().id("save-lists").flex().flex_col();
                let list = list.max_h(px((high * 0.5).max(LINE * 2.)));
                let list = list.overflow_y_scroll().children(lines);
                list.into_any_element()
            }
        };
        div().children(new).child(lists).into_any_element()
    }

    fn own_list(&mut self, n: usize, own: &Own, cx: &mut Context<Self>) -> impl IntoElement {
        let picture = self.small(own.image.as_ref());
        let (id, name) = (own.id.clone(), own.title.clone());
        let press = cx.listener(move |board: &mut Board, _: &ClickEvent, _, cx| {
            board.save_in(Target::List(id.clone(), name.clone()), cx);
        });
        let color = self.tint().color;
        let line = div()
            .id(("save-in", n))
            .debug_selector(move || format!("save-in-{n}"))
            .h(px(LINE))
            .flex_none()
            .px(px(8.))
            .flex()
            .items_center()
            .gap(px(12.))
            .rounded(px(8.))
            .child(cover(picture, 36., 5.))
            .child(div().flex_1().min_w_0().truncate().child(own.title.clone()));
        match own.has {
            // It is there, and once is enough.
            true => line
                .text_color(theme::soft())
                .child(faint(tr!("已在里面", "Added")))
                .child(icon(icons::tick, 16., color)),
            false => line.hover(|s| s.bg(theme::fill())).on_click(press),
        }
    }

    fn name_field(&self, name: &str, cx: &mut Context<Self>) -> AnyElement {
        let tint = self.tint();
        let some = !name.trim().is_empty();
        let back = cx.listener(|board, _: &ClickEvent, _, cx| {
            board.naming = None;
            board.stand();
            cx.notify();
        });
        let make = cx.listener(|board, _: &ClickEvent, _, cx| board.create(cx));
        let field = div()
            .debug_selector(|| "save-name".into())
            .flex_1()
            .min_w_0()
            .h(px(34.))
            .px(px(10.))
            .flex()
            .items_center()
            .rounded(px(8.))
            .bg(theme::fill())
            .border_1()
            .border_color(tint.color.opacity(0.7))
            .child(match some {
                true => div().truncate().child(name.to_string()),
                false => div()
                    .text_color(theme::soft())
                    .child(tr!("新歌单的名字", "Playlist name")),
            });
        let line = div().flex().items_center().gap(px(6.)).pr(px(6.));
        div()
            .child(
                line.child(button(
                    "save-back",
                    icons::back,
                    (28., 16.),
                    tr!("返回", "Back"),
                    Some(back),
                ))
                .child(field)
                .child(
                    pill("save-make", tr!("新建并加入", "Create and Add"))
                        .bg(tint.color.opacity(0.17))
                        .text_color(tint.color)
                        .when(!some, |d| d.opacity(0.4))
                        .on_click(make),
                ),
            )
            .child(
                div()
                    .pl(px(36.))
                    .pt(px(8.))
                    .pb(px(6.))
                    .child(small(tr!(
                        "在 FinalTools 的输入框里打名字，按回车",
                        "Type a name in the FinalTools input box and press Enter."
                    )))
                    .child(small(tr!(
                        "新歌单只有你自己看得到",
                        "Only you can see the new playlist."
                    ))),
            )
            .into_any_element()
    }
}
