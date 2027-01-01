//! Where YouTube is heard: on this computer, or on one of the TVs that were linked, and the way to link one with the code it
//! shows.

use gpui::{AnyElement, ClickEvent, FontWeight};
use lang::Text;

use super::icons::{self, icon};
use super::list::faint;
use super::over::{rule, sheet, small};
use super::panel::{card, head, loud};
use super::parts::{button, Line};
use super::*;
use crate::here::Standing as Where;
use crate::tube::tv::{Unlinked, DIGITS};
use crate::tube::{Linking, Standing, HERE};
use crate::zones::Zone;

/// The steps to the code, as the TV's own menus are called.
const STEPS: [Text; 3] = [
    Text::new("在电视上打开 YouTube", "Open YouTube on your TV"),
    Text::new(
        "进入「设置」，选「通过电视代码关联」",
        "Go to Settings and choose “Link with TV code”",
    ),
    Text::new(
        "在这里输入电视上的 12 位数字",
        "Type the 12-digit code from the TV here",
    ),
];

impl Board {
    /// Over the button for it, with these in it.
    pub(super) fn places_sheet(&self, window: &Window, cx: &gpui::App) -> gpui::Div {
        let sheet = sheet()
            .debug_selector(|| "sheet".into())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        if self.panel.is_none() {
            return sheet.left(px(12.)).bottom(px(56.)).w(px(296.));
        }
        // It is at the other end of a row beside a wide picture.
        let (_, shape) = self.shape(window, cx);
        let left = match self.tube() {
            None => 36.,
            Some(_) => shape.left - super::source::EDGE - 336.,
        };
        sheet.left(px(left)).bottom(px(68.)).w(px(336.))
    }

    /// Whether this computer is one of Roon's speakers, and what is still to be done for that in Roon.
    pub(super) fn here_line(&self, cx: &mut Context<Self>) -> AnyElement {
        let standing = self.player().here();
        let on = standing.is_some();
        let turn = cx.listener(move |board: &mut Board, _: &ClickEvent, _, cx| {
            board.player().speak_here(!on);
            cx.notify();
        });
        let (words, does): (_, String) = match standing {
            None => (
                tr!("让这台电脑也能播放", "Use this PC as a speaker, too"),
                tr!(
                    "不用打开 Roon，也不用另外安装",
                    "No need to open Roon or install anything else."
                )
                .into(),
            ),
            Some(Where::Asks) => (HERE.s(), tr!("正在连接", "Connecting…").into()),
            Some(Where::Silent) => (
                HERE.s(),
                tr!(
                    "先在 Roon 的「设置 → Setup」里打开「Enable Squeezebox Support」",
                    "First, turn on “Enable Squeezebox Support” in Roon under Settings → Setup."
                )
                .into(),
            ),
            Some(Where::Known) => {
                let name = crate::here::name();
                (
                    HERE.s(),
                    trf!(
                        "在 Roon 的「设置 → 音频」里启用「{name}」就能播放",
                        "Enable “{name}” in Roon under Settings → Audio to play here."
                    ),
                )
            }
            Some(Where::On) => (
                HERE.s(),
                tr!(
                    "已经是 Roon 的音箱，在清单里选它",
                    "This PC is a Roon speaker. Choose it in the list."
                )
                .into(),
            ),
        };
        let of = if on { icons::speaker } else { icons::plus };
        let color = match standing {
            Some(Where::On) => self.tint().color,
            _ => theme::soft(),
        };
        let does = div()
            .text_size(px(11.))
            .line_height(px(16.))
            .text_color(theme::soft())
            .child(does);
        let line = div().id("here").debug_selector(|| "here".into());
        let line = line.flex().items_center().gap(px(8.));
        let line = line.px(px(8.)).py(px(6.)).rounded(px(9.));
        let line = line.child(icon(of, 18., color)).child(
            div()
                .flex_1()
                .min_w_0()
                .child(div().truncate().child(words))
                .child(does),
        );
        if !on {
            let line = line.cursor_pointer().hover(|s| s.bg(theme::fill()));
            return line.on_click(turn).into_any_element();
        }
        let away = button(
            "here-off",
            icons::close,
            (26., 14.),
            tr!(
                "这台电脑不再是 Roon 的音箱",
                "Stop using this PC as a Roon speaker"
            ),
            Some(turn),
        );
        line.child(away).into_any_element()
    }

    /// What it is heard on.
    pub(super) fn place_icon(&self) -> &'static str {
        match self.tube() {
            Some(Standing { tv: Some(_), .. }) => icons::tv,
            _ => icons::speaker,
        }
    }

    /// This computer, and the TVs.
    pub(super) fn tube_places(
        &mut self,
        standing: Standing,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let zone = self.player().shown().cloned();
        let here = [(None, HERE.to_string())].into_iter();
        let tvs = standing
            .tvs
            .iter()
            .map(|(id, name)| (Some(*id), name.clone()));
        let mut lines: Vec<AnyElement> = Vec::new();
        for (n, (tv, name)) in here.chain(tvs).enumerate() {
            let on = standing.tv == tv;
            let line = self.one_place(n, (tv, &name), on.then_some(zone.as_ref()), cx);
            lines.push(line);
        }
        let more = cx.listener(|board, _: &ClickEvent, _, cx| {
            board.code.clear();
            board.player().link(None);
            board.over = Some(Over::Code);
            cx.notify();
        });
        // There is no typing of a code into the small window.
        let more = self.panel.is_some().then(|| {
            let line = div().id("link").debug_selector(|| "link".into());
            let line = line.h(px(38.)).px(px(8.)).rounded(px(9.));
            let line = line.flex().items_center().gap(px(8.));
            let line = line.hover(|s| s.bg(theme::fill())).on_click(more);
            let line = line.child(icon(icons::plus, 18., theme::soft()));
            div()
                .child(rule())
                .child(line.child(tr!("连接电视", "Connect TV")))
        });
        let high = window.viewport_size().height - px(150.);
        self.places_sheet(window, cx)
            .child(
                div()
                    .px(px(10.))
                    .py(px(4.))
                    .child(faint(tr!("在哪里播放", "Play on")).text_size(px(11.5))),
            )
            .child(rule().mt(px(2.)))
            .child(
                div()
                    .id("places")
                    .max_h(high)
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .children(lines),
            )
            .children(more)
            .into_any_element()
    }

    /// `on` where it is heard now, with what is known of that.
    fn one_place(
        &self,
        n: usize,
        (tv, name): (Option<u64>, &str),
        on: Option<Option<&Zone>>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tint = self.tint();
        let (color, does) = match on {
            Some(_) => (tint.color, tr!("正在这里播放", "Playing here")),
            None => (theme::soft(), tr!("转到这里播放", "Play here")),
        };
        let of = match tv {
            Some(_) => icons::tv,
            None => icons::speaker,
        };
        let group = format!("place-{n}");
        let away = tv.map(|tv| {
            let away = cx.listener(move |board: &mut Board, _: &ClickEvent, _, cx| {
                cx.stop_propagation();
                board.player().order(Order::Unlink(tv));
                cx.notify();
            });
            let away = button(
                "unlink",
                icons::close,
                (26., 14.),
                tr!("移除这台电视", "Remove This TV"),
                Some(away),
            );
            div()
                .id(("away", n))
                .invisible()
                .group_hover(group.clone(), |s| s.visible())
                .child(away)
        });
        let output = on.flatten().and_then(|z| z.outputs.first());
        // How loud a TV is comes from it, and is not known before.
        let volume = output.filter(|o| o.volume.is_some()).map(|output| {
            let look = Line::of(tint.color);
            loud(
                output,
                self.volume("volume-0", None, output, look, true, cx),
            )
        });
        let choose = cx.listener(move |board: &mut Board, _: &ClickEvent, _, cx| {
            board.over = None;
            board.player().order(Order::Place(tv));
            cx.notify();
        });
        card(head(of, name, does, color).children(away))
            .id(("place", n))
            .debug_selector(|| format!("place-{n}"))
            .group(group)
            .map(|d| match on {
                Some(_) => d.bg(tint.color.opacity(0.1)),
                None => d
                    .cursor_pointer()
                    .hover(|s| s.bg(theme::fill()))
                    .on_click(choose),
            })
            .children(volume)
            .into_any_element()
    }

    /// How to come to the code, and a place for it.
    pub(super) fn code_sheet(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let linking = self.tube().unwrap_or_default().linking;
        let tint = self.tint();
        let back = cx.listener(|board, _: &ClickEvent, _, cx| {
            board.leave_code(Some(Over::Devices));
            cx.notify();
        });
        let title = div()
            .flex()
            .items_center()
            .gap(px(4.))
            .child(button(
                "back-to-places",
                icons::back,
                (28., 16.),
                tr!("返回", "Back"),
                Some(back),
            ))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr!("连接电视", "Connect TV")),
            );
        let steps = STEPS.iter().enumerate().map(|(n, words)| {
            let round = div().size(px(18.)).flex_none().rounded_full();
            let round = round.flex().items_center().justify_center();
            let round = round.bg(tint.color.opacity(0.16)).text_color(tint.color);
            let round = round.text_size(px(11.)).font_weight(FontWeight::SEMIBOLD);
            let line = div().flex().items_center().gap(px(10.));
            line.child(round.child((n + 1).to_string()))
                .child(words.s())
        });
        let wrong = match linking {
            Linking::Wrong(why) => Some(match why {
                Unlinked::Code => tr!(
                    "没有找到这台电视，请核对电视上现在的数字",
                    "This TV wasn’t found. Check the code it shows now."
                ),
                Unlinked::Silent => tr!(
                    "YouTube 没有回应，请按回车再试一次",
                    "YouTube didn’t respond. Press Enter to try again."
                ),
            }),
            _ => None,
        };
        let asks = linking == Linking::Asks;
        let digits: Vec<char> = self.code.chars().collect();
        let digit = |n: usize| {
            let next = n == digits.len() && !asks;
            div()
                .flex_1()
                .h(px(34.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(7.))
                .bg(theme::fill())
                .border_1()
                .border_color(match (wrong, next) {
                    (Some(_), _) => theme::live().opacity(0.7),
                    (None, true) => tint.color,
                    (None, false) => theme::fill().opacity(0.),
                })
                .text_size(px(16.))
                .font_weight(FontWeight::SEMIBOLD)
                .when(asks, |d| d.opacity(0.5))
                .children(digits.get(n).map(char::to_string))
        };
        let threes = (0..DIGITS / 3).map(|group| {
            let three = div().flex_1().flex().gap(px(3.));
            three.children((0..3).map(|n| digit(group * 3 + n)))
        });
        let (words, color) = match (wrong, asks) {
            (Some(wrong), _) => (wrong, theme::live()),
            (None, true) => (tr!("正在连接…", "Connecting…"), theme::soft()),
            (None, false) => (
                tr!(
                    "只要连接一次，以后直接选这台电视",
                    "You only need to do this once. After that, choose the TV directly."
                ),
                theme::soft(),
            ),
        };
        self.places_sheet(window, cx)
            .child(title)
            .child(
                div()
                    .px(px(8.))
                    .pt(px(8.))
                    .pb(px(12.))
                    .flex()
                    .flex_col()
                    .gap(px(9.))
                    .children(steps),
            )
            .child(
                div()
                    .id("code")
                    .debug_selector(|| "code".into())
                    .px(px(8.))
                    .flex()
                    .gap(px(10.))
                    .children(threes),
            )
            .child(
                div()
                    .px(px(8.))
                    .pt(px(8.))
                    .pb(px(6.))
                    .child(small(words).text_color(color)),
            )
            .into_any_element()
    }

    /// More of the code was typed or pasted, which may be written with spaces.
    pub(super) fn code_typed(&mut self, text: &str, cx: &mut Context<Self>) {
        let standing = self.tube().unwrap_or_default();
        let digits: Vec<char> = text.chars().filter(char::is_ascii_digit).collect();
        if standing.linking == Linking::Asks || digits.is_empty() {
            return;
        }
        // After one that was wrong it is another.
        if self.code.len() >= DIGITS {
            self.code.clear();
        }
        self.code.extend(digits);
        self.code.truncate(DIGITS);
        if self.code.len() == DIGITS {
            self.send_code();
        } else {
            self.forget_wrong(&standing);
        }
        cx.notify();
    }

    fn send_code(&mut self) {
        let code = self.code.clone();
        self.player().link(Some(code));
    }

    fn forget_wrong(&mut self, standing: &Standing) {
        if standing.linking != Linking::No {
            self.player().link(None);
        }
    }

    /// A key while the code is asked for.
    pub(super) fn code_key(&mut self, key: &str, ctrl: bool, cx: &mut Context<Self>) {
        let standing = self.tube().unwrap_or_default();
        let asks = standing.linking == Linking::Asks;
        match (ctrl, key) {
            (_, "escape") => self.leave_code(Some(Over::Devices)),
            (true, "v") => {
                let text = cx.read_from_clipboard().and_then(|c| c.text());
                self.code_typed(&text.unwrap_or_default(), cx);
            }
            (false, "backspace") if !asks => {
                self.code.pop();
                self.forget_wrong(&standing);
            }
            (false, "enter") if !asks && self.code.len() == DIGITS => self.send_code(),
            (false, digit) if digit.len() == 1 => self.code_typed(digit, cx),
            _ => {}
        }
        cx.notify();
    }

    /// Something else is on top from here on. A TV that is still looked for is not wanted any more.
    pub(super) fn leave_code(&mut self, to: Option<Over>) {
        let before = std::mem::replace(&mut self.over, to);
        if matches!(before, Some(Over::Code)) {
            self.player().link(None);
        }
    }

    /// The TV was found, and is what it is heard on: there is nothing more to type.
    pub(super) fn code_done(&mut self) {
        let linked = self.tube().is_none_or(|s| s.linking == Linking::Linked);
        if linked && matches!(self.over, Some(Over::Code)) {
            self.over = None;
            self.code.clear();
        }
    }
}
