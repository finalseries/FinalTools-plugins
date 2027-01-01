//! What lies over the house: all of one thing with what can be set of it, the question before somebody is let in, and the menu.

use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    canvas, div, px, relative, AnyElement, Bounds, Context, Div, FontWeight, MouseButton,
    MouseDownEvent, Pixels, SharedString, Stateful,
};
use lang::{tr, trf, Lang};

use super::board::{Asks, Board, Sure};
use super::parts::{
    button, chip, faint, key, lit, round, shadow, strong, toggle, CLOSE, STAR, STARRED,
};
use super::theme;
use super::view::SIDE;
use crate::home::{short, Call, Dial, Entity, Kind};
use crate::icons;
use crate::link::View;

/// A slider the person holds, or sets with the keys.
pub struct Drag {
    pub entity: String,
    pub dial: Dial,
    track: Bounds<Pixels>,
}

impl Drag {
    /// What the slider says with the pointer there.
    fn at(&self, x: Pixels) -> i32 {
        let part = (x - self.track.left()) / self.track.size.width.max(px(1.));
        let (min, max) = (self.dial.min, self.dial.max);
        if x >= self.track.right() {
            return max;
        }
        let value = part.max(0.) * (max - min) as f32;
        let step = self.dial.step.max(1);
        let value = (value / step as f32).round() as i32 * step;
        (min + value).min(max)
    }
}

/// What lies there.
#[derive(Clone)]
pub enum Over {
    Menu,
    One(String),
    Sure(Asks),
}

impl Over {
    /// Whether it is still the same, however it looks by now.
    pub fn is(&self, other: &Over) -> bool {
        match (self, other) {
            (Over::Menu, Over::Menu) => true,
            (Over::One(a), Over::One(b)) => a == b,
            (Over::Sure(a), Over::Sure(b)) => a.what == b.what,
            _ => false,
        }
    }
}

/// What of a thing can be set with the keys.
#[derive(Clone, PartialEq)]
enum Line {
    Dial(Dial),
    Target,
    Modes,
}

fn lines(view: &View, entity: &Entity) -> Vec<Line> {
    let mut all: Vec<_> = view.dials(entity).into_iter().map(Line::Dial).collect();
    if entity.target().is_some() {
        all.push(Line::Target);
    }
    if entity.modes().len() > 1 {
        all.push(Line::Modes);
    }
    all
}

/// Whether there is more to it than a press.
pub fn has_more(entity: &Entity) -> bool {
    let dials = !entity.dials().is_empty();
    dials
        || entity.target().is_some()
        || matches!(entity.kind(), Kind::Cover | Kind::Automation)
        || entity.previous().is_some()
        || entity.next().is_some()
}

type Act = fn(&Entity) -> Option<Call>;

impl Board {
    pub fn over(&self) -> Option<Over> {
        let sure = self.sure.clone().map(Over::Sure);
        let menu = self.menu.then_some(Over::Menu);
        sure.or(menu).or_else(|| self.one.clone().map(Over::One))
    }

    /// The pointer is there with the slider.
    pub fn pull(&mut self, x: Pixels, cx: &mut Context<Self>) {
        if let Some(drag) = self.drag.as_mut().filter(|_| self.pulls) {
            drag.dial.value = drag.at(x);
            cx.notify();
        }
    }

    /// The dial as the person has it just now.
    fn held(&self, entity: &str, dial: &Dial) -> i32 {
        let held = self.drag.as_ref();
        let held = held.filter(|d| d.entity == entity && d.dial.what == dial.what);
        held.map_or(dial.value, |d| d.dial.value)
    }

    /// A key while all of one is seen.
    pub fn key_on_one(&mut self, id: &str, key: &str, held: bool, cx: &mut Context<Self>) {
        let Some(link) = self.link.clone() else {
            return;
        };
        let lines = {
            let view = link.view();
            let entity = view.home.get(id);
            entity.map_or(Vec::new(), |e| lines(&view, e))
        };
        let by = match key {
            "enter" | "space" => return self.with(id, Entity::press, cx),
            "tab" => {
                self.settle();
                let next = self.line.map_or(0, |at| at + 1);
                self.line = Some(next % lines.len().max(1));
                return;
            }
            "up" | "right" => 1,
            "down" | "left" => -1,
            "pageup" => 5,
            "pagedown" => -5,
            _ => return,
        };
        // The pointer has the slider, until it lets go.
        if self.pulls {
            return;
        }
        let line = *self.line.get_or_insert(0);
        match lines.get(line) {
            Some(Line::Dial(dial)) => {
                let step = dial.step.max((dial.max - dial.min) / 20).max(1);
                let value = self.held(id, dial) + by * step;
                let value = value.clamp(dial.min, dial.max);
                let entity = id.to_owned();
                self.drag = Some(Drag {
                    entity,
                    dial: Dial {
                        value,
                        ..dial.clone()
                    },
                    track: Bounds::default(),
                });
                self.settle_soon(cx);
            }
            Some(Line::Target) if !held => self.with(id, |e| e.warmer(by.signum()), cx),
            Some(Line::Modes) if !held => {
                let next = |e: &Entity| {
                    let modes = e.modes();
                    let on = modes.iter().position(|m| m.2);
                    // Up is the one before, as they are read.
                    let next = on.map_or(0, |on| on as i32 - by.signum());
                    e.set_mode(&modes[next.rem_euclid(modes.len() as i32) as usize].0)
                };
                self.with(id, next, cx);
            }
            _ => {}
        }
    }

    /// `part` of the way there, or back.
    pub fn over_all(
        &mut self,
        view: Option<&View>,
        over: &Over,
        part: f32,
        goes: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let card = match over {
            Over::Menu => {
                let menu = self.menu_card(cx).children(goes.then(still));
                let menu = menu.opacity(part).bottom(px(46. + 6. * part));
                return Some(
                    self.behind("menu-behind", goes, cx)
                        .child(menu)
                        .into_any_element(),
                );
            }
            Over::One(id) => {
                let view = view?;
                self.one_card(view, view.home.get(id)?, cx)
            }
            Over::Sure(asks) => self.sure_card(view, asks, cx),
        };
        let all = self
            .behind("behind", goes, cx)
            .flex()
            .items_center()
            .justify_center()
            .child(
                card.children(goes.then(still))
                    .id("card")
                    .occlude()
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .relative()
                    .top(px(10. * (1. - part)))
                    .opacity(part),
            );
        Some(all.into_any_element())
    }

    /// Lies between what is over and what is under it: a press there is to go back, and none gets through. One that goes is
    /// not to be pressed any more.
    fn behind(&self, id: &'static str, goes: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let all = div().id(id).absolute().inset_0();
        all.when(!goes, |d| {
            d.occlude()
                .on_click(cx.listener(|board, _, _, cx| board.back(cx)))
        })
    }

    fn menu_card(&self, cx: &mut Context<Self>) -> Div {
        let row = |id: &'static str, label: &'static str| {
            div()
                .id(id)
                .debug_selector(|| id.into())
                .h(px(32.))
                .px(px(10.))
                .flex()
                .items_center()
                .justify_between()
                .rounded(px(7.))
                .cursor_pointer()
                .hover(|d| d.bg(theme::chosen()))
                .child(label)
        };
        div()
            .absolute()
            .left(px(14.))
            .w(px(SIDE + 20.))
            .p(px(5.))
            .rounded(px(12.))
            .bg(theme::raised())
            .border_1()
            .border_color(theme::line())
            .shadow(shadow(8., 28.))
            .child(
                row("browser", tr!("在浏览器打开", "Open in Browser"))
                    .child(key("Ctrl+B"))
                    .on_click(cx.listener(|board, _, _, cx| {
                        cx.stop_propagation();
                        board.browse(cx);
                        cx.notify();
                    })),
            )
            .map(|card| match self.apart {
                true => card.child(
                    faint(tr!(
                        "退出登录：管理中心 › 我的扩展 › Home Assistant",
                        "To sign out: Management Center › My Extensions › Home Assistant"
                    ))
                    .px(px(10.))
                    .py(px(6.)),
                ),
                false => card.child(row("sign-out", tr!("退出登录…", "Sign Out…")).on_click(
                    cx.listener(|board, _, _, cx| {
                        cx.stop_propagation();
                        board.ask(Sure::SignOut);
                        cx.notify();
                    }),
                )),
            })
    }

    fn sure_card(&mut self, view: Option<&View>, asks: &Asks, cx: &mut Context<Self>) -> Div {
        let entity = match &asks.what {
            Sure::Call(call) => view.and_then(|v| v.home.get(&call.entity)),
            Sure::SignOut => None,
        };
        let (title, hint, yes) = match &asks.what {
            Sure::Call(call) => {
                let name = entity.map_or(&*call.entity, |e| e.name());
                (
                    trf!("要{}「{name}」吗？", "{} “{name}”?", call.label),
                    tr!(
                        "会让人进得来，所以再按一次才执行",
                        "This could let someone in. Press again to confirm"
                    ),
                    trf!("确认{}", "{}", call.label),
                )
            }
            Sure::SignOut => (
                tr!("要退出登录吗？", "Sign out of Home Assistant?").into(),
                crate::page::GOES.s(),
                tr!("退出登录", "Sign Out").into(),
            ),
        };
        let picture = entity.map(|e| (theme::tone(e), icons::of(e)));
        let picture = picture.map(|(tone, name)| {
            circle(52.)
                .bg(tone.opacity(0.16))
                .child(self.picture(name, 28.))
        });
        let wide = |b: Stateful<Div>| b.flex_1().h(px(36.)).rounded(px(10.)).text_size(px(13.));
        let not =
            wide(button("not", tr!("不要", "Cancel"))).on_click(cx.listener(|board, _, _, cx| {
                cx.stop_propagation();
                board.back(cx);
            }));
        let sure = wide(strong("sure", yes, theme::danger()));
        let sure = sure.on_click(cx.listener(|board, _, _, cx| {
            cx.stop_propagation();
            board.confirm(cx);
        }));
        card(340.)
            .items_center()
            .gap(px(8.))
            .children(picture.map(|p| p.mb(px(6.))))
            .child(
                div()
                    .text_center()
                    .text_size(px(17.))
                    .line_height(px(24.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .child(faint(hint).text_center().text_color(theme::soft()))
            .child(
                div()
                    .w_full()
                    .pt(px(12.))
                    .flex()
                    .gap(px(10.))
                    .child(not)
                    .child(sure),
            )
            .child(
                div()
                    .pt(px(4.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(key("Enter"))
                    .child(faint(tr!("确认", "Confirm")).mr(px(8.)))
                    .child(key("Esc"))
                    .child(faint(tr!("不要", "Cancel"))),
            )
    }

    /// All of one thing.
    fn one_card(&mut self, view: &View, entity: &Entity, cx: &mut Context<Self>) -> Div {
        let id = entity.id.clone();
        let on = entity.is_on();
        let tone = theme::tone(entity);
        let part = self.flip(&id, on);
        let area = view.home.area_of(entity).to_owned();
        let says = match view.busy.contains(&id) {
            true => "…".into(),
            false => entity.says(),
        };
        let kind = area.is_empty().then(|| entity.kind().name().to_owned());
        // English is longer, and the name above often begins with the area.
        let told = lang::current() == Lang::En && view.home.name_in_area(entity) != entity.name();
        let area = if told { String::new() } else { area };
        let about = kind.into_iter().chain([area, says]).chain(entity.more());
        let about: Vec<String> = about.filter(|a| !a.is_empty()).collect();
        let switches = matches!(
            entity.kind(),
            Kind::Light | Kind::Switch | Kind::Fan | Kind::Climate
        );
        let switch = entity.press().filter(|_| switches).map(|_| {
            let id = id.clone();
            toggle(format!("switch-{id}"), on, part)
                .on_click(cx.listener(move |board, _, _, cx| board.with(&id, Entity::press, cx)))
        });
        let head = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(
                circle(44.)
                    .bg(theme::mix(theme::fill(), tone.opacity(0.18), lit(on, part)))
                    .child(self.picture(icons::of(entity), 24.)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(16.))
                            .line_height(px(22.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .line_clamp(2)
                            .child(entity.name().to_owned()),
                    )
                    .child(
                        faint(about.join(" · "))
                            .text_color(theme::soft())
                            .line_clamp(2),
                    ),
            )
            .child(self.star(&id, 28., cx))
            .children(switch)
            .child(
                round("close", CLOSE, 28.)
                    .text_size(px(11.))
                    .on_click(cx.listener(|board, _, _, cx| {
                        cx.stop_propagation();
                        board.back(cx);
                    })),
            );
        let lines = lines(view, entity);
        let keys = self.line.filter(|_| !lines.is_empty());
        let settable = !lines.is_empty();
        let mut rows: Vec<Div> = Vec::new();
        for (at, line) in lines.into_iter().enumerate() {
            let ring = match keys == Some(at) {
                true => theme::accent(),
                false => gpui::transparent_black(),
            };
            let row = match line {
                Line::Dial(dial) => self.slider(entity, dial, tone, cx),
                Line::Target => self.target(entity, cx),
                Line::Modes => modes(entity, cx),
            };
            // The ring is around what is there, and moves nothing.
            rows.push(
                div()
                    .m(px(-4.))
                    .p(px(2.))
                    .rounded(px(15.))
                    .border_2()
                    .border_color(ring)
                    .child(row),
            );
        }
        let acts = self.acts(entity, cx);
        let runs = entity.enable().map(|_| {
            let id = id.clone();
            let switch = toggle(format!("enable-{id}"), on, part)
                .on_click(cx.listener(move |board, _, _, cx| board.with(&id, Entity::enable, cx)));
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(tr!("自动运行", "Run automatically"))
                .child(switch)
        });
        let hints = [
            settable.then_some(("↑ ↓", tr!("调整", "Adjust"))),
            (settable && rows.len() > 1).then_some(("Tab", tr!("下一项", "Next item"))),
            entity.press().map(|c| ("Enter", c.label.s())),
            Some(("Esc", tr!("返回", "Back"))),
        ];
        let hints = hints.into_iter().flatten().map(|(name, does)| {
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(key(name))
                .child(faint(does))
        });
        card(420.)
            .gap(px(14.))
            .child(head)
            .children(rows)
            .children(runs)
            .when(!acts.is_empty(), |d| {
                d.child(div().flex().gap(px(8.)).children(acts))
            })
            .child(
                div()
                    .pt(px(2.))
                    .flex()
                    .justify_center()
                    .gap(px(16.))
                    .children(hints),
            )
    }

    /// The star that makes one a favourite.
    pub fn star(&self, id: &str, size: f32, cx: &mut Context<Self>) -> Stateful<Div> {
        let on = self.chosen.favorites.iter().any(|f| f == id);
        let of = if on { STARRED } else { STAR };
        let own = id.to_owned();
        round(format!("star-{id}"), of, size)
            .when(on, |d| d.text_color(gpui::rgb(0xe8950c)))
            .on_click(cx.listener(move |board, _, _, cx| {
                cx.stop_propagation();
                board.favor(&own, cx);
            }))
    }

    /// The buttons of what has more than on and off.
    fn acts(&self, entity: &Entity, cx: &mut Context<Self>) -> Vec<Stateful<Div>> {
        let mut acts: Vec<(&str, Act)> = Vec::new();
        match entity.kind() {
            Kind::Cover => {
                acts.push(("open", Entity::open));
                acts.push(("stop", Entity::stop));
                acts.push(("close-it", Entity::close));
            }
            Kind::Media => {
                acts.push(("previous", Entity::previous));
                acts.push(("press", Entity::press));
                acts.push(("next", Entity::next));
            }
            Kind::Lock | Kind::Scene | Kind::Script | Kind::Button | Kind::Automation => {
                acts.push(("press", Entity::press));
            }
            _ => {}
        }
        let acts = acts.into_iter().filter_map(|(name, act)| {
            let id = entity.id.clone();
            let button = button(format!("{name}-{id}"), act(entity)?.label.s())
                .flex_1()
                .h(px(36.))
                .rounded(px(10.))
                .text_size(px(13.));
            Some(button.on_click(cx.listener(move |board, _, _, cx| board.with(&id, act, cx))))
        });
        acts.collect()
    }

    /// One thick bar, with its name and its value in it.
    fn slider(&self, entity: &Entity, dial: Dial, tone: gpui::Hsla, cx: &mut Context<Self>) -> Div {
        let value = self.held(&entity.id, &dial);
        let part = (value - dial.min) as f32 / (dial.max - dial.min).max(1) as f32;
        let track = Rc::new(Cell::new(Bounds::default()));
        let drawn = track.clone();
        let id = entity.id.clone();
        let says = format!("{value}{}", dial.what.unit());
        let much = if theme::dark() { 0.5 } else { 0.42 };
        let bar = div()
            .id(SharedString::from(format!("{}-{id}", dial.what.id())))
            .debug_selector(|| format!("{}-{id}", dial.what.id()))
            .relative()
            .w_full()
            .h(px(40.))
            .rounded(px(11.))
            .overflow_hidden()
            .bg(theme::track())
            .cursor_pointer()
            .child(
                canvas(move |bounds, _, _| drawn.set(bounds), |_, (), _, _| ())
                    .absolute()
                    .size_full(),
            )
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .h_full()
                    .w(relative(part))
                    // Nothing is cut off round.
                    .rounded_l(px(11.))
                    .when(part > 0.97, |d| d.rounded_r(px(11.)))
                    .bg(tone.opacity(much)),
            )
            .child(
                div()
                    .relative()
                    .size_full()
                    .px(px(14.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(dial.what.name())
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(says)),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |board, e: &MouseDownEvent, _, cx| {
                    board.settle();
                    let (entity, dial, track) = (id.clone(), dial.clone(), track.get());
                    board.drag = Some(Drag {
                        entity,
                        dial,
                        track,
                    });
                    board.pulls = true;
                    board.pull(e.position.x, cx);
                }),
            );
        div().child(bar)
    }

    fn target(&self, entity: &Entity, cx: &mut Context<Self>) -> Div {
        let target = entity.target().map(|t| format!("{}°", short(t)));
        let step = |name: &str, label: &'static str, act: Act| {
            let id = entity.id.clone();
            button(format!("{name}-{id}"), label)
                .size(px(40.))
                .rounded_full()
                .text_size(px(18.))
                .on_click(cx.listener(move |board, _, _, cx| board.with(&id, act, cx)))
        };
        div()
            .flex()
            .items_center()
            .justify_between()
            .child(step("colder", "−", |e| e.warmer(-1)))
            .child(
                div()
                    .text_size(px(32.))
                    .line_height(px(40.))
                    .font_weight(FontWeight::LIGHT)
                    .children(target),
            )
            .child(step("warmer", tr!("＋", "+"), |e| e.warmer(1)))
    }
}

fn modes(entity: &Entity, cx: &mut Context<Board>) -> Div {
    let modes = entity.modes().into_iter().map(|(mode, name, on)| {
        let id = entity.id.clone();
        let own = SharedString::from(format!("{mode}-{id}"));
        chip(own, name, on).on_click(
            cx.listener(move |board, _, _, cx| board.with(&id, |e| e.set_mode(&mode), cx)),
        )
    });
    let modes: Vec<_> = modes.collect();
    div()
        .flex()
        .flex_wrap()
        .justify_center()
        .gap(px(6.))
        .children(modes)
}

/// Lies over a card that goes, so that nothing of it can be pressed any more.
fn still() -> Div {
    div().absolute().inset_0().occlude()
}

pub fn circle(size: f32) -> Div {
    div()
        .flex_none()
        .size(px(size))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
}

fn card(wide: f32) -> Div {
    div()
        .w(px(wide))
        .max_w(relative(0.9))
        .p(px(22.))
        .flex()
        .flex_col()
        .rounded(px(20.))
        .bg(theme::raised())
        .border_1()
        .border_color(theme::line())
        .shadow(shadow(14., 44.))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::home::What;

    #[test]
    fn the_last_fan_step_reaches_full_speed() {
        let drag = Drag {
            entity: "fan.bedroom".into(),
            dial: Dial {
                what: What::Speed,
                value: 0,
                min: 0,
                max: 100,
                step: 33,
            },
            track: Bounds::new(gpui::point(px(10.), px(0.)), gpui::size(px(100.), px(10.))),
        };
        assert_eq!(drag.at(px(10.)), 0);
        assert_eq!(drag.at(px(76.)), 66);
        assert_eq!(drag.at(px(110.)), 100);
    }
}
