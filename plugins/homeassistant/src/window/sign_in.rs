//! The page to sign in: the Home Assistants there are, or the address in FinalTools' box, and the person's browser to do it in.

use gpui::prelude::*;
use gpui::{div, px, ClipboardItem, Context, Div, FontWeight, SharedString, Stateful};

use lang::{tr, trf};

use super::board::Board;
use super::parts::{button, faint, key, strong};
use super::theme;
use crate::sign_in::{is_secret, Waits, EXAMPLE};

impl Board {
    pub fn sign_in_page(&mut self, cx: &mut Context<Self>) -> Div {
        let (waits, wrong) = {
            let state = self.sign_in.state();
            (state.waits.clone(), state.wrong)
        };
        let inside = match waits {
            Waits::Nothing => self.around(cx),
            Waits::Answer => waiting(None, cx),
            Waits::Person(page) => waiting(Some(page), cx),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .pb(px(20.))
            .child(
                div()
                    .w(px(440.))
                    .flex()
                    .flex_col()
                    .gap(px(18.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(8.))
                            .child(self.logo(56.))
                            .child(
                                div()
                                    .pt(px(6.))
                                    .text_size(px(22.))
                                    .line_height(px(30.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(tr!("连接你的 Home Assistant", "Connect Your Home Assistant")),
                            )
                            .child(
                                faint(tr!("在它自己的网页里登录，插件看不到你的密码", "Sign in on its own page. The extension never sees your password"))
                                    .text_size(px(13.))
                                    .text_color(theme::soft()),
                            ),
                    )
                    .children(wrong.map(|w| {
                        faint(w.s())
                            .text_size(px(13.))
                            .text_center()
                            .text_color(theme::danger())
                    }))
                    .child(inside),
            )
    }

    /// Those there are, and the one that was typed.
    fn around(&mut self, cx: &mut Context<Self>) -> Div {
        let houses = self.houses();
        self.house = self.house.min(houses.len().saturating_sub(1));
        let looks = self.sign_in.state().seen.is_none();
        let typed = !self.address.is_empty();
        let own = typed.then(|| {
            // Whoever pasted a token there by mistake is not to have it on the screen twice.
            let says = match is_secret(&self.address) {
                true => tr!("输入框里的像是令牌", "This looks like a token").into(),
                false => self.address.clone(),
            };
            tile(
                "typed",
                says,
                tr!("输入框里的地址", "From the box above").into(),
                true,
            )
            .on_click(cx.listener(|board, _, _, cx| {
                board.sign_in_there();
                cx.notify();
            }))
            .into_any_element()
        });
        let rows = houses.into_iter().enumerate().map(|(at, (name, address))| {
            let on = !typed && at == self.house;
            tile(format!("house-{at}"), name, address.place(), on)
                .on_click(cx.listener(move |board, _, _, cx| {
                    board.sign_in.to(address.clone());
                    cx.notify();
                }))
                .into_any_element()
        });
        let rows: Vec<_> = own.into_iter().chain(rows).collect();
        let says = match (looks, rows.is_empty()) {
            (true, _) => tr!(
                "正在找这个网络里的 Home Assistant…",
                "Looking for Home Assistant on this network…"
            )
            .into(),
            (false, true) => {
                trf!(
                    "这个网络里没有找到。在上面的输入框打它的地址，{EXAMPLE}",
                    "Nothing found on this network. Type its address in the box above. {EXAMPLE}"
                )
            }
            (false, false) if typed => tr!(
                "按 Enter 在浏览器里登录",
                "Press Enter to sign in with your browser"
            )
            .into(),
            (false, false) => tr!(
                "不是这一台？在上面的输入框打它的地址",
                "Not this one? Type its address in the box above"
            )
            .into(),
        };
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .children(rows)
            .child(faint(says).pt(px(4.)).text_center())
            .child(
                div()
                    .pt(px(6.))
                    .flex()
                    .justify_center()
                    .gap(px(8.))
                    .child(
                        button("token", tr!("用长期访问令牌", "Use Access Token")).on_click(
                            cx.listener(|board, _, _, cx| {
                                board.paste();
                                cx.notify();
                            }),
                        ),
                    )
                    .when(!looks, |d| {
                        d.child(button("again", tr!("重新找", "Search Again")).on_click(
                            cx.listener(|board, _, _, cx| {
                                board.look();
                                cx.notify();
                            }),
                        ))
                    }),
            )
    }
}

fn waiting(page: Option<String>, cx: &mut Context<Board>) -> Div {
    let says = match page {
        None => tr!("正在连接…", "Connecting…"),
        Some(_) => tr!(
            "请在刚打开的浏览器页面里登录，登录后这里会自己继续",
            "Finish signing in with your browser. This page continues by itself"
        ),
    };
    let hint = page
        .is_some()
        .then(|| faint(tr!("挡住浏览器了？按 FinalTools 的快捷键先收起它，登录不会中断", "Is this covering your browser? Press the FinalTools shortcut to hide it. Your sign-in won’t be interrupted")).text_center());
    let copy = page.map(|page| {
        let copy = button("copy", tr!("复制网址", "Copy Address"));
        copy.on_click(cx.listener(move |_, _, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(page.clone()));
        }))
    });
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(10.))
        .child(div().text_size(px(14.)).text_center().child(says))
        .children(hint)
        .child(
            div().pt(px(8.)).flex().gap(px(8.)).children(copy).child(
                button("stop", tr!("取消", "Cancel"))
                    .child(key("Esc"))
                    .on_click(cx.listener(|board, _, _, cx| {
                        board.sign_in.give_up();
                        cx.notify();
                    })),
            ),
        )
}

/// One that can be signed in to. Enter takes the one that is `on`.
fn tile(id: impl Into<SharedString>, name: String, about: String, on: bool) -> Stateful<Div> {
    let id = id.into();
    let go = match on {
        true => strong(format!("{id}-go"), tr!("登录", "Sign In"), theme::accent())
            .child(div().text_size(px(11.)).opacity(0.75).child("Enter")),
        false => button(format!("{id}-go"), tr!("登录", "Sign In")),
    };
    div()
        .id(id.clone())
        .debug_selector(|| id.into())
        .h(px(60.))
        .pl(px(16.))
        .pr(px(14.))
        .flex()
        .items_center()
        .gap(px(10.))
        .rounded(px(14.))
        .cursor_pointer()
        .bg(if on { theme::lit() } else { theme::fill() })
        .hover(|d| {
            d.bg(if on {
                theme::lit_hover()
            } else {
                theme::fill_hover()
            })
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_size(px(14.))
                        .font_weight(FontWeight::MEDIUM)
                        .truncate()
                        .child(name),
                )
                .child(faint(about).truncate()),
        )
        .child(go)
}
