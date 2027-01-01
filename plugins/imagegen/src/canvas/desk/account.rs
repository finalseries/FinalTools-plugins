//! Who pays: the card where one signs in to ChatGPT and fills in keys. Where FinalTools has a page for that
//! ([`crate::canvas::page`]) it is only there for who cannot pay yet, and what is there is changed on that page.

use gpui::{div, px, AnyElement, CursorStyle, FontWeight, MouseButton, Stateful};
use lang::{tr, trf, Text};

use super::parts::{colored, panel, tip};
use super::*;
use crate::canvas::graph::SUBSCRIPTION;
use crate::canvas::icons;
use crate::canvas::page::{AT, UNKEPT};
use crate::{chatgpt, wallet};

const WIDE: f32 = 460.;
const PASTE: Text = Text::new("把密钥贴在这里", "Paste your key here");
/// So much at once is pasted, not typed.
const PASTED: usize = 20;

pub(super) struct Sheet {
    /// Whose key is typed in the field.
    typing: Option<Lane>,
    field: Entity<Field>,
    /// How long the text in it was.
    was: usize,
    wrong: Option<Text>,
    /// Taking this one away was pressed once.
    sure: Option<Lane>,
    /// What was to be drawn when it turned out that nobody pays for it, on which canvas, and who was to.
    then: Option<(PathBuf, Vec<Id>, Lane)>,
}

impl Sheet {
    /// As the language is now.
    pub(super) fn hint(&self, cx: &mut Context<Desk>) {
        self.field.update(cx, |f, _| f.hint(PASTE.s()));
    }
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
        if self.sheet.is_none() && !self.lanes().is_empty() {
            let field = cx.new(|cx| Field::new(PASTE.s(), 13., None, cx));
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
            Said::Full => {
                sheet.wrong = Some(Text::new(
                    "太长了，这不像密钥",
                    "This is too long to be an API key",
                ))
            }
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
            self.say(UNKEPT, cx);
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

    /// What there is to pay with was changed elsewhere.
    pub fn wallet_changed(&mut self, cx: &mut Context<Self>) {
        self.wallet = self.ways.safe.load();
        cx.notify();
    }

    /// Whoever comes back to the window may have signed in elsewhere: what waits for that goes on.
    pub(super) fn came_back(&mut self, cx: &mut Context<Self>) {
        self.wallet_changed(cx);
        let waits = self.sheet.as_ref().and_then(|s| s.then.as_ref());
        match waits.map(|(_, _, lane)| *lane) {
            Some(lane) if self.can_pay(lane) => self.can_pay_now(lane, cx),
            _ if self.lanes().is_empty() => self.close_sheet(cx),
            _ => {}
        }
    }

    /// A picture found the sign-in over, which the wallet may have told before. Another may have been made since.
    pub(super) fn signed_out(&mut self, cx: &mut Context<Self>) {
        if !self.can_pay(Lane::Account) {
            self.say_with(
                Text::new(
                    "ChatGPT 登录已失效",
                    "You’re no longer signed in to ChatGPT",
                ),
                Some(After::Account),
                cx,
            );
        }
    }

    /// `lane` pays from now on, unless what paid before still can.
    pub fn can_pay_now(&mut self, lane: Lane, cx: &mut Context<Self>) {
        let mut usual = self.usual();
        if !self.can_pay(usual.lane) {
            usual.pay_with(lane);
            self.remember(&usual);
        }
        if lane == Lane::Account {
            self.sign_in.stop();
        }
        cx.notify();
        let Some((path, plan, wanted)) = self.sheet.as_mut().and_then(|s| s.then.take()) else {
            if self.apart {
                // It was there for this alone.
                self.sheet = None;
            }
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
                draw.pay_with(lane);
            }
        }
        self.changed(cx);
    }

    // Signing in.

    pub(super) fn begin_sign_in(&mut self, cx: &mut Context<Self>) {
        self.numbers += 1;
        let mail = self.mail.clone();
        let tell = move |news| mail.send(news);
        self.sign_in.begin(self.numbers, &self.ways, tell);
        cx.notify();
    }

    fn stop_sign_in(&mut self, cx: &mut Context<Self>) {
        self.sign_in.stop();
        cx.notify();
    }

    pub(super) fn signed(&mut self, of: u64, done: Result<(), Text>, cx: &mut Context<Self>) {
        // Whoever pressed too late to stop it is signed in, and sees that.
        self.wallet = self.ways.safe.load();
        if !self.sign_in.over(of, done) {
            return;
        }
        match done {
            Ok(()) => {
                self.say(Text::new("已登录 ChatGPT", "Signed in to ChatGPT"), cx);
                self.can_pay_now(Lane::Account, cx);
            }
            Err(why) if self.sheet.is_none() => {
                self.say_with(why, Some(After::Account), cx);
            }
            Err(_) => {}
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
                    .child(if self.apart {
                        tr!("登录或填密钥", "Sign In or Add a Key")
                    } else {
                        tr!("登录和密钥", "Sign-In and Keys")
                    }),
            )
            .child(
                colored(
                    "sheet_close",
                    icons::CLOSE,
                    30.,
                    tr!("关上（Esc）", "Close (Esc)"),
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
            .child(
                small(tr!(
                    "有一个就能画。用哪个画，在输入框的设置里换。",
                    "Any one is enough. Choose which to use in the text box settings."
                ))
                .mb(px(8.)),
            )
            .children(self.lanes().into_iter().flat_map(|lane| {
                let row = match lane {
                    Lane::Account => self.account_row(cx),
                    Lane::Key | Lane::Gemini => self.key_row(lane, cx),
                };
                [row, split()]
            }))
            .child(
                small(tr!(
                    "加密存在这台电脑里，只发给它自己那一家。",
                    "Encrypted on this PC and sent only to the company each belongs to."
                ))
                .mt(px(12.)),
            )
            .when(self.apart, |card| {
                card.child(small(trf!(
                    "以后要更换、删掉或退出：{AT}",
                    "To change or remove these later, go to {AT}."
                )))
            });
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

    /// Whose rows the card has.
    pub(super) fn lanes(&self) -> Vec<Lane> {
        let all = [Lane::Account, Lane::Key, Lane::Gemini];
        let shown = |lane: &Lane| !self.apart || !self.can_pay(*lane);
        all.into_iter().filter(shown).collect()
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
        button(
            id,
            if sure {
                tr!("再点一次", "Click Again")
            } else {
                name
            },
        )
        .when(sure, |s| s.text_color(theme::danger()))
        .on_click(cx.listener(move |d, _, _, cx| d.take_away(lane, cx)))
        .into_any_element()
    }

    fn account_row(&self, cx: &mut Context<Self>) -> gpui::Div {
        let name = SUBSCRIPTION.s();
        let stop = button("sign_in_stop", tr!("取消", "Cancel"))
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
                    .tooltip(tip(tr!("点一下复制", "Click to copy")))
                    .on_click(cx.listener(move |d, _, _, cx| {
                        copy(&copied, cx);
                        d.say(Text::new("已复制登录码", "Sign-in code copied"), cx);
                    }))
                    .child(code.clone());
                let open = strong("code_open", tr!("复制并打开网页", "Copy and Open Website"))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        copy(&opened, cx);
                        cx.open_url(chatgpt::PAGE);
                    }));
                let line = div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        small(
                            tr!(
                                "在网页里登录，贴上这个码，这里会自动接上。\n15 分钟内有效，别给别人。",
                                "Sign in on the website and paste this code. This updates by itself.\nGood for 15 minutes. Don’t share it with anyone."
                            ),
                        )
                        .flex_1()
                        .min_w_0(),
                    )
                    .child(open);
                self.row_of(
                    name,
                    tr!(
                        "等你在浏览器里登录…",
                        "Waiting for you to sign in in your browser…"
                    ),
                    vec![stop],
                )
                .child(shown)
                .child(line)
            }
            SignIn::Goes { .. } => self.row_of(
                name,
                tr!(
                    "正在向 OpenAI 要登录码…",
                    "Getting a sign-in code from OpenAI…"
                ),
                vec![stop],
            ),
            other => {
                let row = self.row_of(name, self.account_note(), self.account_does(cx));
                match other {
                    SignIn::Failed(why) => row.child(small(why.s()).text_color(theme::danger())),
                    _ => row,
                }
            }
        }
    }

    fn account_note(&self) -> String {
        let Some(session) = self.wallet.account() else {
            return tr!(
                "用订阅额度，不另收费；在 Codex 登录过就直接用它的",
                "Uses your plan, at no extra cost. If you’re signed in to Codex, that sign-in is used."
            ).into();
        };
        let plan = session.plan_name().map(|p| format!(" · {p}"));
        let who = if self.wallet.by_codex() {
            tr!("正在用 Codex 的登录", "Using the Codex sign-in")
        } else {
            tr!("已登录", "Signed in")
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
                Some(_) => choose(
                    "use_own",
                    tr!("改用登录码登的", "Use Code Sign-In"),
                    true,
                    cx,
                ),
                None => begin(button("sign_in", tr!("换账号", "Change Account")), cx),
            }];
        }
        if wallet.session.is_none() {
            return vec![begin(strong("sign_in", tr!("登录", "Sign In")), cx)];
        }
        let out = self.away_button(Lane::Account, "sign_out", tr!("退出", "Sign Out"), cx);
        let codex = wallet.codex.is_some();
        let codex =
            codex.then(|| choose("use_codex", tr!("改用 Codex 的", "Use Codex"), false, cx));
        [out].into_iter().chain(codex).collect()
    }

    fn key_row(&self, lane: Lane, cx: &mut Context<Self>) -> gpui::Div {
        let (name, ids) = match lane {
            Lane::Gemini => (
                tr!("Gemini 密钥", "Gemini API key"),
                ["gemini", "gemini_off", "gemini_page", "gemini_take"],
            ),
            Lane::Account | Lane::Key => (
                tr!("OpenAI 密钥", "OpenAI API key"),
                ["key", "key_off", "key_page", "key_take"],
            ),
        };
        let has = self.can_pay(lane);
        let sheet = self.sheet.as_ref();
        let typing = sheet.filter(|s| s.typing == Some(lane));
        let note = if has {
            tr!("已填入 · 按张收费", "Added · Charged for each image")
        } else {
            tr!(
                "按张收费，从你的密钥扣",
                "Each image is charged to your key"
            )
        };
        let change = |lane, id, name, cx: &mut Context<Self>| {
            button(id, name)
                .on_click(cx.listener(move |d, _, _, cx| d.type_key(lane, cx)))
                .into_any_element()
        };
        let Some(sheet) = typing else {
            let mut does = Vec::new();
            if has {
                does.push(self.away_button(lane, ids[1], tr!("删掉", "Delete"), cx));
            }
            let name_ = if has {
                tr!("更换", "Change")
            } else {
                tr!("填写", "Add")
            };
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
        let take = strong(ids[3], tr!("好", "Save"))
            .h(px(34.))
            .rounded(px(17.))
            .on_click(cx.listener(move |d, _, _, cx| d.take_key(lane, cx)));
        let get = div()
            .id(ids[2])
            .text_size(px(12.))
            .text_color(theme::accent())
            .cursor(CursorStyle::PointingHand)
            .hover(|s| s.opacity(0.8))
            .on_click(cx.listener(move |_, _, _, cx| cx.open_url(lane.keys())))
            .child(tr!("去建立一个密钥", "Get a key"));
        let wrong = sheet
            .wrong
            .map(|why| small(why.s()).text_color(theme::danger()));
        self.row_of(
            name,
            note,
            vec![change(None, ids[0], tr!("取消", "Cancel"), cx)],
        )
        .child(div().flex().gap(px(8.)).child(field).child(take))
        .children(wrong)
        .child(div().flex().child(get))
    }
}
