//! The page to sign in: the Home Assistants there are, and the person's browser to do it in.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use gpui::prelude::*;
use gpui::{div, px, ClipboardItem, Context, Div, Entity, FontWeight, SharedString, Task, Window};
use line_field::{Field, Said};
use own_window::theme;

use super::board::{boxed, button, faint, Board};
use crate::address::Address;
use crate::kept::{Account, Key};
use crate::link;
use crate::login::{Failed, Login, Seen, PATIENCE};
use crate::net::Trouble;

const HINT: &str = "例如 192.168.1.10:8123 或 https://ha.example.com";

/// What it waits for.
pub enum Waits {
    /// Home Assistant's answer.
    Answer,
    /// The person, who is in the browser with this page. It ends when it is dropped.
    Person { page: String, _stop: Stop },
}

pub struct Stop(Arc<AtomicBool>);

impl Drop for Stop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

pub struct SignIn {
    /// None while it looks for them.
    pub seen: Option<Vec<Seen>>,
    pub address: Entity<Field>,
    pub waits: Option<Waits>,
    pub wrong: Option<SharedString>,
    /// Dropped with what it was about.
    at_it: Task<()>,
}

impl SignIn {
    pub fn new(cx: &mut Context<Board>) -> SignIn {
        SignIn {
            seen: None,
            address: cx.new(|cx| Field::new("", HINT, 13., theme::field, cx)),
            waits: None,
            wrong: None,
            at_it: Task::ready(()),
        }
    }
}

impl Board {
    /// Looks around in the local network.
    pub fn look(&mut self, cx: &mut Context<Self>) {
        self.sign_in.seen = None;
        let find = self.tools.find.clone();
        let seen = cx.background_executor().spawn(async move { find() });
        cx.spawn(async move |board, cx| {
            let seen = seen.await;
            let _ = board.update(cx, |board, cx| {
                board.sign_in.seen = Some(seen);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn address_said(
        &mut self,
        _: &Entity<Field>,
        said: &Said,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match said {
            Said::Enter if self.sign_in.waits.is_none() => self.sign_in_there(window, cx),
            Said::Escape => self.give_up(cx),
            _ => {}
        }
    }

    fn typed_address(&mut self, cx: &mut Context<Self>) -> Option<Address> {
        let address = Address::read(self.sign_in.address.read(cx).text());
        if address.is_none() {
            self.sign_in.wrong = Some(format!("看不懂这个地址，{HINT}").into());
            cx.notify();
        }
        address
    }

    fn sign_in_there(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(address) = self.typed_address(cx) {
            self.sign_in_to(address, window, cx);
        }
    }

    pub fn give_up(&mut self, cx: &mut Context<Self>) {
        self.sign_in.waits = None;
        self.sign_in.at_it = Task::ready(());
        cx.notify();
    }

    /// Has the person sign in there with their browser.
    pub fn sign_in_to(&mut self, address: Address, window: &mut Window, cx: &mut Context<Self>) {
        self.sign_in.wrong = None;
        self.sign_in.waits = Some(Waits::Answer);
        let background = cx.background_executor().clone();
        self.sign_in.at_it = cx.spawn_in(window, async move |board, cx| {
            let login = background.spawn(async move { Login::new(address) }).await;
            let login = match login {
                Ok(login) => login,
                Err(failed) => {
                    let _ = board.update(cx, |b, cx| b.failed(failed.says(), cx));
                    return;
                }
            };
            let over = Arc::new(AtomicBool::new(false));
            let _stop = Stop(over.clone());
            let page = login.page.clone();
            let shown = board.update(cx, |board, cx| {
                if !(board.tools.browse)(&page) {
                    board.sign_in.wrong = Some("没能打开浏览器，请复制网址自己打开".into());
                }
                board.sign_in.waits = Some(Waits::Person { page, _stop });
                cx.notify();
            });
            if shown.is_err() {
                return;
            }
            let stop = move || over.load(Ordering::Relaxed);
            let came = background.spawn(async move { login.finish(PATIENCE, stop) });
            let came = came.await;
            let _ = board.update_in(cx, |board, window, cx| match came {
                Ok(account) => board.signed_in(account, window, cx),
                Err(Failed::Stopped) => {}
                Err(failed) => board.failed(failed.says(), cx),
            });
        });
        cx.notify();
    }

    fn failed(&mut self, why: &'static str, cx: &mut Context<Self>) {
        self.sign_in.waits = None;
        self.sign_in.wrong = Some(why.into());
        cx.notify();
    }

    fn signed_in(&mut self, account: Account, window: &mut Window, cx: &mut Context<Self>) {
        self.sign_in.waits = None;
        self.sign_in.wrong = None;
        if !self.folder.keep_account(&account) {
            self.say("没能保存登录信息，下次要再登录一次", true, cx);
        }
        self.enter(account, window, cx);
        window.activate_window();
    }

    /// Signs in with a token the person made and copied. It is not shown.
    pub fn with_token(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(address) = self.typed_address(cx) else {
            return;
        };
        let copied = cx.read_from_clipboard().and_then(|c| c.text());
        let token = copied.unwrap_or_default().trim().to_owned();
        if token.len() < 20 || token.contains(char::is_whitespace) {
            self.sign_in.wrong = Some("剪贴板里没有令牌，请先复制它".into());
            cx.notify();
            return;
        }
        self.sign_in.wrong = None;
        self.sign_in.waits = Some(Waits::Answer);
        let key = Key::Made(token);
        let account = Account { address, key };
        let own = account.clone();
        let good = cx.background_executor();
        let good = good.spawn(async move { link::check(&own) });
        self.sign_in.at_it = cx.spawn_in(window, async move |board, cx| {
            let good = good.await;
            let _ = board.update_in(cx, |board, window, cx| match good {
                Ok(()) => board.signed_in(account, window, cx),
                Err(Trouble::SignedOut) => {
                    board.failed("Home Assistant 没有接受剪贴板里的令牌", cx);
                }
                Err(trouble) => board.failed(trouble.says(), cx),
            });
        });
        cx.notify();
    }

    pub fn sign_in_page(&mut self, cx: &mut Context<Self>) -> Div {
        let inside = match &self.sign_in.waits {
            Some(waits) => self.waiting(waits, cx),
            None => self.houses(cx),
        };
        let wrong = self.sign_in.wrong.clone();
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w(px(460.))
                    .p(px(26.))
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .rounded(px(14.))
                    .border_1()
                    .border_color(theme::line())
                    .bg(theme::card())
                    .child(
                        div()
                            .text_size(px(19.))
                            .line_height(px(26.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("连接你的 Home Assistant"),
                    )
                    .when_some(wrong, |d, w| d.child(faint(w).text_color(theme::danger())))
                    .child(inside),
            )
    }

    fn waiting(&self, waits: &Waits, cx: &mut Context<Self>) -> Div {
        let (says, page) = match waits {
            Waits::Answer => ("正在连接…", None),
            Waits::Person { page, .. } => (
                "请在刚打开的浏览器页面里登录。登录后这里会自己继续。",
                Some(page.clone()),
            ),
        };
        let copy = page.map(|page| {
            button("copy", "复制网址").on_click(cx.listener(move |_, _, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(page.clone()));
            }))
        });
        column().child(says).child(
            div()
                .flex()
                .gap(px(8.))
                .children(copy)
                .child(button("stop", "取消").on_click(cx.listener(|b, _, _, cx| b.give_up(cx)))),
        )
    }

    fn houses(&self, cx: &mut Context<Self>) -> Div {
        let seen = self.sign_in.seen.as_deref();
        let says = match seen {
            None => "正在找这个网络里的 Home Assistant…",
            Some([]) => "这个网络里没有找到，请填它的地址",
            Some(_) => "点它，然后在浏览器里登录",
        };
        let houses = seen.unwrap_or_default().iter().enumerate().map(|(at, s)| {
            let address = s.address.clone();
            div()
                .id(("house", at))
                .px(px(14.))
                .py(px(10.))
                .flex()
                .items_center()
                .gap(px(10.))
                .rounded(px(9.))
                .border_1()
                .border_color(theme::accent())
                .cursor_pointer()
                .hover(|d| d.bg(theme::chosen()))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().text_size(px(15.)).truncate().child(s.name.clone()))
                        .child(faint(s.address.place()).truncate()),
                )
                .child(div().text_color(theme::accent()).child("登录"))
                .on_click(cx.listener(move |board, _, window, cx| {
                    board.sign_in_to(address.clone(), window, cx);
                }))
        });
        let houses: Vec<_> = houses.collect();
        let again = seen.is_some().then(|| {
            button("again", "重新找").on_click(cx.listener(|board, _, _, cx| board.look(cx)))
        });
        column()
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(faint(says).flex_1())
                    .children(again),
            )
            .children(houses)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(boxed(self.sign_in.address.clone()).flex_1())
                    .child(
                        button("typed", "登录")
                            .h(px(32.))
                            .on_click(cx.listener(|b, _, window, cx| b.sign_in_there(window, cx))),
                    ),
            )
            .child(faint(
                "密码只在你自己的 Home Assistant 页面里输入，这个插件看不到。登录信息加密后只存在这台电脑上。",
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(faint("浏览器登录不了？填好地址，复制一个长期访问令牌再点").flex_1())
                    .child(
                        button("token", "用复制的令牌")
                            .on_click(cx.listener(|b, _, window, cx| b.with_token(window, cx))),
                    ),
            )
    }
}

fn column() -> Div {
    div().flex().flex_col().gap(px(12.))
}
