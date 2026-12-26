//! One thing of the house: how it is, and what can be done with it.

use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    canvas, div, px, relative, Bounds, Context, Div, MouseButton, MouseDownEvent, Pixels,
    SharedString, Stateful,
};
use own_window::theme;

use super::board::{button, chip, faint, Board};
use crate::home::{short, Call, Dial, Entity, Kind, What};
use crate::icons;
use crate::link::View;

/// A slider the person holds.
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

type Act = fn(&Entity) -> Option<Call>;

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

impl Board {
    /// The pointer is there with the slider.
    pub fn pull(&mut self, x: Pixels, cx: &mut Context<Self>) {
        if let Some(drag) = &mut self.drag {
            drag.dial.value = drag.at(x);
            cx.notify();
        }
    }

    /// Only now it is set: on the way there it would be a hundred times.
    pub fn let_go(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.take() else {
            return;
        };
        if let Some(link) = &self.link {
            link.dial(&drag.entity, drag.dial.what, drag.dial.value);
        }
        cx.notify();
    }

    fn does(
        &self,
        entity: &Entity,
        name: &str,
        label: &'static str,
        act: Act,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let id = entity.id.clone();
        button(format!("{name}-{id}"), label)
            .on_click(cx.listener(move |board, _, _, cx| board.with(&id, act, cx)))
    }

    fn slider(&mut self, entity: &Entity, dial: Dial, cx: &mut Context<Self>) -> Div {
        let held = self.drag.as_ref();
        let held = held.filter(|d| d.entity == entity.id && d.dial.what == dial.what);
        let value = held.map_or(dial.value, |d| d.dial.value);
        let part = (value - dial.min) as f32 / (dial.max - dial.min).max(1) as f32;
        let track = Rc::new(Cell::new(Bounds::default()));
        let drawn = track.clone();
        let id = entity.id.clone();
        let name = match dial.what {
            // The state above it says what it is of.
            What::Brightness | What::Position => "",
            what => what.name(),
        };
        let value = format!("{value}{}", dial.what.unit());
        let bar = div()
            .id(SharedString::from(format!("{}-{id}", dial.what.id())))
            .debug_selector(|| format!("{}-{id}", dial.what.id()))
            .relative()
            .flex_1()
            .h(px(20.))
            .flex()
            .items_center()
            .cursor_pointer()
            .child(
                canvas(move |bounds, _, _| drawn.set(bounds), |_, (), _, _| ())
                    .absolute()
                    .size_full(),
            )
            .child(
                div()
                    .w_full()
                    .h(px(6.))
                    .rounded(px(3.))
                    .bg(theme::line())
                    .child(
                        div()
                            .h_full()
                            .rounded(px(3.))
                            .bg(theme::accent())
                            .w(relative(part)),
                    ),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |board, e: &MouseDownEvent, _, cx| {
                    let (entity, dial, track) = (id.clone(), dial.clone(), track.get());
                    board.drag = Some(Drag {
                        entity,
                        dial,
                        track,
                    });
                    board.pull(e.position.x, cx);
                }),
            );
        line()
            .when(!name.is_empty(), |d| d.child(faint(name).flex_none()))
            .child(bar)
            .child(faint(value).flex_none().min_w(px(34.)).text_right())
    }

    /// `short` where the name of the area is above it.
    pub fn card(
        &mut self,
        view: &View,
        entity: &Entity,
        short_name: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let home = &view.home;
        let on = entity.is_on();
        let id = entity.id.clone();
        let area = home.area_of(entity);
        let name = home.name_in_area(entity);
        let says = match view.busy.contains(&entity.id) {
            true => "…".into(),
            false => entity.says(),
        };
        let switch = match entity.kind() {
            Kind::Light | Kind::Switch | Kind::Fan | Kind::Climate => {
                entity.press().map(|_| Entity::press as Act)
            }
            Kind::Automation => entity.enable().map(|_| Entity::enable as Act),
            _ => None,
        };
        let switch = switch.map(|act| {
            let id = id.clone();
            toggle(format!("switch-{id}"), on)
                .on_click(cx.listener(move |board, _, _, cx| board.with(&id, act, cx)))
        });
        let mut acts = Vec::new();
        match entity.kind() {
            Kind::Cover => {
                acts.extend(entity.open().map(|_| ("open", "打开", Entity::open as Act)));
                acts.extend(entity.stop().map(|_| ("stop", "停", Entity::stop as Act)));
                acts.extend(
                    entity
                        .close()
                        .map(|_| ("close", "关上", Entity::close as Act)),
                );
            }
            Kind::Media => {
                let previous = entity.previous();
                acts.extend(previous.map(|_| ("previous", "◀", Entity::previous as Act)));
                let press = entity.press();
                acts.extend(press.map(|c| ("press", c.label, Entity::press as Act)));
                acts.extend(entity.next().map(|_| ("next", "▶", Entity::next as Act)));
            }
            Kind::Lock | Kind::Scene | Kind::Script | Kind::Button | Kind::Automation => {
                let press = entity.press();
                acts.extend(press.map(|c| ("press", c.label, Entity::press as Act)));
            }
            _ => {}
        }
        let acts: Vec<_> = acts
            .into_iter()
            .map(|(name, label, act)| self.does(entity, name, label, act, cx))
            .collect();
        let warmth = entity.target().map(|target| {
            let less = self.does(entity, "colder", "−", |e| e.warmer(-1), cx);
            let more = self.does(entity, "warmer", "＋", |e| e.warmer(1), cx);
            let target = format!("{}°", short(target));
            line()
                .justify_between()
                .child(less)
                .child(div().text_size(px(19.)).child(target))
                .child(more)
        });
        let modes: Vec<_> = entity
            .modes()
            .into_iter()
            .map(|(mode, name, on)| {
                let id = id.clone();
                let own = SharedString::from(format!("{mode}-{id}"));
                chip(own, name, on).on_click(
                    cx.listener(move |board, _, _, cx| board.with(&id, |e| e.set_mode(&mode), cx)),
                )
            })
            .collect();
        let dials: Vec<_> = view
            .dials(entity)
            .into_iter()
            .map(|dial| self.slider(entity, dial, cx))
            .collect();
        let only_read = matches!(entity.kind(), Kind::Binary | Kind::Sensor | Kind::Other);
        let area = Some(area.to_owned()).filter(|a| !a.is_empty() && !short_name);
        let about: Vec<String> = area.into_iter().chain(entity.more()).collect();
        let about = about.join(" · ");
        let state = match only_read {
            true => div()
                .text_size(px(18.))
                .line_height(px(24.))
                .truncate()
                .child(says),
            // The slider has the number.
            false if on && entity.kind() == Kind::Light && !dials.is_empty() => faint("开"),
            false => faint(says).truncate(),
        };
        div()
            .id(SharedString::from(format!("card-{id}")))
            .group("row")
            .min_w_0()
            .min_h(px(if only_read { 72. } else { 92. }))
            .p(px(11.))
            .flex()
            .flex_col()
            .gap(px(7.))
            .rounded(px(10.))
            .border_1()
            .border_color(match on && !only_read {
                true => theme::accent(),
                false => theme::line(),
            })
            .bg(theme::card())
            .when(!entity.is_there(), |d| d.opacity(0.6))
            .child(
                line()
                    .child(self.picture(icons::of(entity), 20.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .line_height(px(18.))
                            .line_clamp(3)
                            .child(name.to_owned()),
                    )
                    .children(switch),
            )
            .child(
                div()
                    .min_w_0()
                    .child(
                        line()
                            .child(state.flex_1().min_w_0())
                            .child(self.star(entity, cx)),
                    )
                    .when(!about.is_empty(), |d| d.child(faint(about).truncate())),
            )
            .children(warmth)
            .when(!modes.is_empty(), |d| {
                d.child(div().flex().flex_wrap().gap(px(4.)).children(modes))
            })
            .when(!acts.is_empty(), |d| {
                d.child(div().flex().flex_wrap().gap(px(6.)).children(acts))
            })
            .children(dials)
    }
}

fn line() -> Div {
    div().flex().items_center().gap(px(8.))
}

fn toggle(id: String, on: bool) -> Stateful<Div> {
    div()
        .id(SharedString::from(id.clone()))
        .debug_selector(|| id)
        .flex_none()
        .w(px(34.))
        .h(px(20.))
        .p(px(2.))
        .flex()
        .rounded_full()
        .cursor_pointer()
        .bg(if on { theme::accent() } else { theme::line() })
        .when(on, |d| d.justify_end())
        .child(div().size(px(16.)).rounded_full().bg(gpui::white()))
}
