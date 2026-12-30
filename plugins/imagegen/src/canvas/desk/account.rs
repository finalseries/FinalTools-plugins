//! Who pays: the card where one signs in to ChatGPT and fills in keys.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use gpui::{div, px, AnyElement, CursorStyle, FontWeight, MouseButton, Stateful};

use super::parts::{colored, panel, tip};
use super::*;
use crate::canvas::graph::OFFERED;
use crate::canvas::icons;
use crate::canvas::sign_in;
use crate::{chatgpt, wallet};

const WIDE: f32 = 460.;
/// So much at once is pasted, not typed.
const PASTED: usize = 20;

pub(super) struct Sheet {
    /// Whose key is typed in the field.
    typing: Option<Lane>,
    field: Entity<Field>,
    /// How long the text in it was.
    was: usize,
    wrong: Option<&'static str>,
    /// Taking this one away was pressed once.
    sure: Option<Lane>,
    /// What was to be drawn when it turned out that nobody pays for it, on which canvas, and who was to.
    then: Option<(PathBuf, Vec<Id>, Lane)>,
}

/// How far signing in to ChatGPT is.
#[derive(Default)]
pub(super) enum SignIn {
    #[default]
    Idle,
    /// The code comes, or was typed in the browser.
    Goes {
        number: u64,
        stop: Arc<AtomicBool>,
        code: Option<String>,
    },
    Failed(&'static str),
}

/// Where a key is had.
fn page(lane: Lane) -> &'static str {
    match lane {
        Lane::Gemini => "https://aistudio.google.com/apikey",
        Lane::Account | Lane::Key => "https://platform.openai.com/api-keys",
    }
}

/// The plan as people know it.
fn plan(name: &str) -> String {
    let mut all = name.chars().take(24);
    let first = all.next().map(|c| c.to_ascii_uppercase());
    first.into_iter().chain(all).collect()
}

fn button(id: &'static str, name: &'static str) -> Stateful<gpui::Div> {
    div()
        .id(id)
        .h(px(30.))
        .px(px(13.))
        .flex_none()
        .flex()
        .items_center()
        .rounded(px(15.))
        .whitespace_nowrap()
        .bg(theme::fill())
        .cursor(CursorStyle::PointingHand)
        .hover(|s| s.opacity(0.8))
        .child(name)
}

fn strong(id: &'static str, name: &'static str) -> Stateful<gpui::Div> {
    button(id, name)
        .bg(theme::accent())
        .text_color(gpui::white())
        .font_weight(FontWeight::SEMIBOLD)
}

fn small(text: impl Into<SharedString>) -> gpui::Div {
    div()
        .text_size(px(12.))
        .line_height(px(18.))
        .text_color(theme::faint())
        .child(text.into())
}

impl Desk {
    pub(super) fn open_sheet(&mut self, cx: &mut Context<Self>) {
        self.menu = None;
        if self.sheet.is_none() {
            let field = cx.new(|cx| Field::new("把密钥贴在这里", 13., None, cx));
            cx.subscribe(&field, |desk, _, said, cx| desk.key_typed(said, cx))
                .detach();
            self.moves.forget(|k| *k == Key::Sheet);
            self.sheet = Some(Sheet {
                typing: None,
                field,
                was: 0,
                wrong: None,
                sure: None,
                then: None,
            });
        }
        cx.notify();
    }

    /// Something was to be drawn with `lane`, which cannot pay yet.
    pub(super) fn open_sheet_to(&mut self, lane: Lane, cx: &mut Context<Self>) {
        self.open_sheet(cx);
        if lane != Lane::Account {
            self.type_key(Some(lane), cx);
        }
    }

    /// `lane` was to pay for the drawings `plan` and cannot.
    pub(super) fn open_sheet_for(&mut self, plan: &[Id], lane: Lane, cx: &mut Context<Self>) {
        self.open_sheet_to(lane, cx);
        let path = self.path.clone();
        if let Some(sheet) = &mut self.sheet {
            sheet.then = Some((path, plan.to_vec(), lane));
        }
    }

    /// A sign-in that waits for the browser goes on.
    pub(super) fn close_sheet(&mut self, cx: &mut Context<Self>) {
        self.sheet = None;
        cx.notify();
    }

    /// What has the keys while the card is open.
    pub(super) fn sheet_focus(&self, cx: &gpui::App) -> Option<FocusHandle> {
        let sheet = self.sheet.as_ref()?;
        Some(match sheet.typing {
            Some(_) => sheet.field.focus_handle(cx),
            None => self.focus.clone(),
        })
    }

    // Keys.

    fn type_key(&mut self, lane: Option<Lane>, cx: &mut Context<Self>) {
        if let Some(sheet) = &mut self.sheet {
            (sheet.typing, sheet.was) = (lane, 0);
            (sheet.wrong, sheet.sure) = (None, None);
            sheet.field.update(cx, |f, cx| f.set("", cx));
        }
        cx.notify();
    }

    /// Escape: out of the key that is typed, or out of the card.
    pub(super) fn leave_sheet(&mut self, cx: &mut Context<Self>) {
        match &self.sheet {
            Some(sheet) if sheet.typing.is_some() => self.type_key(None, cx),
            _ => self.close_sheet(cx),
        }
    }

    fn key_typed(&mut self, said: &Said, cx: &mut Context<Self>) {
        let Some(sheet) = &mut self.sheet else { return };
        let now = sheet.field.read(cx).text().trim().to_string();
        let was = std::mem::replace(&mut sheet.was, now.len());
        sheet.wrong = None;
        cx.notify();
        let Some(lane) = sheet.typing else { return };
        match said {
            Said::Enter => self.take_key(lane, cx),
            // One that is right is not left to be seen.
            Said::Changed if was == 0 && now.len() >= PASTED => {
                if wallet::wrong_key(lane, &now).is_none() {
                    self.take_key(lane, cx);
                }
            }
            Said::Full => sheet.wrong = Some("太长了，这不像密钥"),
            Said::Changed | Said::Files(_) => {}
        }
    }

    fn take_key(&mut self, lane: Lane, cx: &mut Context<Self>) {
        let Some(sheet) = &mut self.sheet else { return };
        let key = sheet.field.read(cx).text().trim().to_string();
        if key.is_empty() {
            return self.type_key(None, cx);
        }
        sheet.wrong = wallet::wrong_key(lane, &key);
        if sheet.wrong.is_some() {
            return cx.notify();
        }
        self.type_key(None, cx);
        let set = |w: &mut Wallet| {
            if let Some(own) = w.key_mut(lane) {
                *own = key;
            }
        };
        if self.change_wallet(set, cx) {
            self.can_pay_now(lane, cx);
        }
    }

    pub(super) fn change_wallet(
        &mut self,
        how: impl FnOnce(&mut Wallet),
        cx: &mut Context<Self>,
    ) -> bool {
        let kept = self.ways.safe.change(how).is_ok();
        self.wallet = self.ways.safe.load();
        if !kept {
            self.say("没存下来：看看磁盘是不是满了", cx);
        }
        cx.notify();
        kept
    }

    /// Takes the sign-in or a key away, at the second press.
    pub(super) fn take_away(&mut self, lane: Lane, cx: &mut Context<Self>) {
        let Some(sheet) = &mut self.sheet else { return };
        if sheet.sure != Some(lane) {
            sheet.sure = Some(lane);
            return cx.notify();
        }
        sheet.sure = None;
        self.change_wallet(
            |w| match w.key_mut(lane) {
                Some(key) => key.clear(),
                None => (w.session, w.own) = (None, false),
            },
            cx,
        );
    }

    /// `lane` pays from now on, unless what paid before still can.
    fn can_pay_now(&mut self, lane: Lane, cx: &mut Context<Self>) {
        let other = |draw: &mut Draw| {
            let model = OFFERED.iter().find(|o| o.0 == lane).map_or("", |o| o.1);
            draw.take_model(lane, model);
        };
        let mut usual = self.usual();
        if !self.can_pay(usual.lane) {
            other(&mut usual);
            self.remember(&usual);
        }
        cx.notify();
        let Some((path, plan, wanted)) = self.sheet.as_mut().and_then(|s| s.then.take()) else {
            return;
        };
        self.sheet = None;
        if path != self.path {
            return;
        }
        if lane == wanted {
            return self.start(&plan, cx);
        }
        // It may cost something now, which is seen before it is drawn.
        self.keep(cx);
        for id in plan {
            let pays = self
                .board
                .graph
                .draw(id)
                .is_some_and(|d| self.can_pay(d.lane));
            if let Some(draw) = self.board.graph.draw_mut(id).filter(|_| !pays) {
                other(draw);
            }
        }
        self.changed(cx);
    }

    // Signing in.

    pub(super) fn begin_sign_in(&mut self, cx: &mut Context<Self>) {
        self.stop_sign_in(cx);
        self.numbers += 1;
        let (number, stop) = (self.numbers, Arc::new(AtomicBool::new(false)));
        self.sign_in = SignIn::Goes {
            number,
            stop: stop.clone(),
            code: None,
        };
        let (ways, mail) = (self.ways.clone(), self.mail.clone());
        std::thread::spawn(move || {
            let code = |code| mail.send(News::Code(number, code));
            let done = sign_in::run(&ways, &stop, code).and_then(|session| {
                // Where there is Codex's as well, this one was made to be used instead.
                let own = ways.safe.load().codex.is_some();
                let kept = ways
                    .safe
                    .change(|w| (w.session, w.own) = (Some(session), own));
                kept.map_err(|_| "登录了，但没存下来：看看磁盘是不是满了")
            });
            mail.send(News::Signed(number, done));
        });
        cx.notify();
    }

    fn stop_sign_in(&mut self, cx: &mut Context<Self>) {
        if let SignIn::Goes { stop, .. } = std::mem::take(&mut self.sign_in) {
            stop.store(true, Ordering::Relaxed);
        }
        cx.notify();
    }

    pub(super) fn code_came(&mut self, of: u64, came: String) {
        match &mut self.sign_in {
            SignIn::Goes { number, code, .. } if *number == of => *code = Some(came),
            _ => {}
        }
    }

    pub(super) fn signed(
        &mut self,
        of: u64,
        done: Result<(), &'static str>,
        cx: &mut Context<Self>,
    ) {
        // Whoever pressed too late to stop it is signed in, and sees that.
        self.wallet = self.ways.safe.load();
        if !matches!(&self.sign_in, SignIn::Goes { number, .. } if *number == of) {
            return;
        }
        self.sign_in = SignIn::Idle;
        match done {
            Ok(()) => {
                self.say("已登录 ChatGPT", cx);
                self.can_pay_now(Lane::Account, cx);
            }
            Err(why) => {
                self.sign_in = SignIn::Failed(why);
                if self.sheet.is_none() {
                    self.say_with(why, Some(After::Account), cx);
                }
            }
        }
    }

    // What is seen.

    pub(super) fn show_sheet(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.sheet.as_ref()?;
        let comes = self.moves.from(Key::Sheet, 0., 1.);
        let split = || div().h(px(1.)).bg(theme::edge());
        let head = div()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_size(px(17.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("登录和密钥"),
            )
            .child(
                colored(
                    "sheet_close",
                    icons::CLOSE,
                    30.,
                    "关上（Esc）",
                    theme::faint(),
                )
                .mr(px(-6.))
                .on_click(cx.listener(|d, _, _, cx| d.close_sheet(cx))),
            );
        let card = panel(22.)
            .id("sheet")
            .w(px(WIDE))
            .max_h(px(self.room.1 - 40.))
            .overflow_y_scroll()
            .px(px(22.))
            .pt(px(16.))
            .pb(px(18.))
            .mt(px(14. * (1. - comes)))
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(head)
            .child(small("有一个就能画。用哪个画，在输入框的设置里换。").mb(px(8.)))
            .child(self.account_row(cx))
            .child(split())
            .child(self.key_row(Lane::Key, cx))
            .child(split())
            .child(self.key_row(Lane::Gemini, cx))
            .child(split())
            .child(small("加密存在这台电脑里，只发给它自己那一家。").mt(px(12.)));
        let all = div()
            .id("sheet_behind")
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(gpui::black().opacity(0.3))
            .opacity(comes.clamp(0., 1.))
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|d, _, _, cx| {
                    cx.stop_propagation();
                    d.close_sheet(cx);
                }),
            )
            .child(card);
        Some(all.into_any_element())
    }

    /// One who can pay: what it is, and beside it what can be done.
    fn row_of(
        &self,
        name: &'static str,
        note: impl Into<SharedString>,
        does: Vec<AnyElement>,
    ) -> gpui::Div {
        div().py(px(12.)).flex().flex_col().gap(px(10.)).child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(px(14.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(name),
                        )
                        .child(small(note)),
                )
                .children(does),
        )
    }

    fn away_button(
        &self,
        lane: Lane,
        id: &'static str,
        name: &'static str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let sure = self.sheet.as_ref().is_some_and(|s| s.sure == Some(lane));
        button(id, if sure { "再点一次" } else { name })
            .when(sure, |s| s.text_color(theme::danger()))
            .on_click(cx.listener(move |d, _, _, cx| d.take_away(lane, cx)))
            .into_any_element()
    }

    fn account_row(&self, cx: &mut Context<Self>) -> gpui::Div {
        const NAME: &str = "ChatGPT 订阅";
        let stop = button("sign_in_stop", "取消")
            .on_click(cx.listener(|d, _, _, cx| d.stop_sign_in(cx)))
            .into_any_element();
        match &self.sign_in {
            SignIn::Goes {
                code: Some(code), ..
            } => {
                let (copied, opened) = (code.clone(), code.clone());
                let copy = move |code: &str, cx: &mut Context<Self>| {
                    cx.write_to_clipboard(ClipboardItem::new_string(code.into()));
                };
                let shown = div()
                    .id("code")
                    .h(px(56.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(14.))
                    .bg(theme::fill())
                    .text_size(px(26.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .cursor(CursorStyle::PointingHand)
                    .tooltip(tip("点一下复制"))
                    .on_click(cx.listener(move |d, _, _, cx| {
                        copy(&copied, cx);
                        d.say("已复制登录码", cx);
                    }))
                    .child(code.clone());
                let open = strong("code_open", "复制并打开网页").on_click(cx.listener(
                    move |_, _, _, cx| {
                        copy(&opened, cx);
                        cx.open_url(chatgpt::PAGE);
                    },
                ));
                let line = div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        small(
                            "在网页里登录，贴上这个码，这里会自动接上。\n15 分钟内有效，别给别人。",
                        )
                        .flex_1()
                        .min_w_0(),
                    )
                    .child(open);
                self.row_of(NAME, "等你在浏览器里登录…", vec![stop])
                    .child(shown)
                    .child(line)
            }
            SignIn::Goes { .. } => self.row_of(NAME, "正在向 OpenAI 要登录码…", vec![stop]),
            other => {
                let row = self.row_of(NAME, self.account_note(), self.account_does(cx));
                match other {
                    SignIn::Failed(why) => row.child(small(*why).text_color(theme::danger())),
                    _ => row,
                }
            }
        }
    }

    fn account_note(&self) -> String {
        let Some(session) = self.wallet.account() else {
            return "用订阅额度，不另收费；在 Codex 登录过就直接用它的".into();
        };
        let plan = session.plan.as_deref().map(|p| format!(" · {}", plan(p)));
        let who = if self.wallet.by_codex() {
            "正在用 Codex 的登录"
        } else {
            "已登录"
        };
        format!("{who}{}", plan.unwrap_or_default())
    }

    fn account_does(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let wallet = &self.wallet;
        let choose = |id, name, own: bool, cx: &mut Context<Self>| {
            button(id, name)
                .on_click(cx.listener(move |d, _, _, cx| {
                    d.change_wallet(|w| w.own = own, cx);
                }))
                .into_any_element()
        };
        let begin = |button: Stateful<gpui::Div>, cx: &mut Context<Self>| {
            button
                .on_click(cx.listener(|d, _, _, cx| d.begin_sign_in(cx)))
                .into_any_element()
        };
        if wallet.by_codex() {
            // One made here before is there to be chosen, and only then to be taken away.
            return vec![match wallet.session {
                Some(_) => choose("use_own", "改用登录码登的", true, cx),
                None => begin(button("sign_in", "换账号"), cx),
            }];
        }
        if wallet.session.is_none() {
            return vec![begin(strong("sign_in", "登录"), cx)];
        }
        let out = self.away_button(Lane::Account, "sign_out", "退出", cx);
        let codex = wallet.codex.is_some();
        let codex = codex.then(|| choose("use_codex", "改用 Codex 的", false, cx));
        [out].into_iter().chain(codex).collect()
    }

    fn key_row(&self, lane: Lane, cx: &mut Context<Self>) -> gpui::Div {
        let (name, ids) = match lane {
            Lane::Gemini => (
                "Gemini 密钥",
                ["gemini", "gemini_off", "gemini_page", "gemini_take"],
            ),
            Lane::Account | Lane::Key => {
                ("OpenAI 密钥", ["key", "key_off", "key_page", "key_take"])
            }
        };
        let has = self.can_pay(lane);
        let sheet = self.sheet.as_ref();
        let typing = sheet.filter(|s| s.typing == Some(lane));
        let note = if has {
            "已填入 · 按张收费"
        } else {
            "按张收费，从你的密钥扣"
        };
        let change = |lane, id, name, cx: &mut Context<Self>| {
            button(id, name)
                .on_click(cx.listener(move |d, _, _, cx| d.type_key(lane, cx)))
                .into_any_element()
        };
        let Some(sheet) = typing else {
            let mut does = Vec::new();
            if has {
                does.push(self.away_button(lane, ids[1], "删掉", cx));
            }
            let name_ = if has { "更换" } else { "填写" };
            does.push(change(Some(lane), ids[0], name_, cx));
            return self.row_of(name, note, does);
        };
        let field = div()
            .h(px(34.))
            .flex_1()
            .min_w_0()
            .px(px(11.))
            .rounded(px(10.))
            .bg(theme::fill())
            .child(sheet.field.clone());
        let take = strong(ids[3], "好")
            .h(px(34.))
            .rounded(px(17.))
            .on_click(cx.listener(move |d, _, _, cx| d.take_key(lane, cx)));
        let get = div()
            .id(ids[2])
            .text_size(px(12.))
            .text_color(theme::accent())
            .cursor(CursorStyle::PointingHand)
            .hover(|s| s.opacity(0.8))
            .on_click(cx.listener(move |_, _, _, cx| cx.open_url(page(lane))))
            .child("去建立一个密钥");
        let wrong = sheet
            .wrong
            .map(|why| small(why).text_color(theme::danger()));
        self.row_of(name, note, vec![change(None, ids[0], "取消", cx)])
            .child(div().flex().gap(px(8.)).child(field).child(take))
            .children(wrong)
            .child(div().flex().child(get))
    }
}
